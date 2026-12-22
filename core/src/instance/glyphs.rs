//! Moves outline points, component offsets, and side bearings to the chosen point.

use std::ops::Range;

use write_fonts::read::tables::glyf::{Anchor, CurvePoint};
use write_fonts::read::tables::gvar::Gvar;
use write_fonts::read::{FontRef, ReadError, TableProvider};
use write_fonts::tables::glyf::Glyph;
use write_fonts::types::{F2Dot14, GlyphId};

use super::Axis;
use super::deltas::Strength;
use crate::error::{Result, optional, ot_round};
use crate::glyphs::{Placed, Point, Tables, assemble, load};

/// The TrueType specification's range for coordinates. The glyph writer also overflows on steps longer than twice this.
const REACH: Range<f64> = -16384.0..16384.0;

pub fn instantiate(font: &FontRef, axes: &[Axis]) -> Result<Tables> {
    let gvar = optional(font.gvar())?;
    let mut placed = load(font)?;
    for (id, entry) in (0..).map(GlyphId::new).zip(&mut placed) {
        move_glyph(gvar.as_ref(), id, entry, axes)?;
    }
    assemble(placed, optional(font.vmtx())?.is_some())
}

fn move_glyph(gvar: Option<&Gvar>, id: GlyphId, entry: &mut Placed, axes: &[Axis]) -> Result<()> {
    let mut points: Vec<Point> = Vec::new();
    let mut contours: Vec<Range<usize>> = Vec::new();
    match &entry.glyph {
        Glyph::Simple(glyph) => {
            for contour in &glyph.contours {
                let start = points.len();
                points.extend(contour.iter().map(|point| (f64::from(point.x), f64::from(point.y))));
                contours.push(start..points.len());
            }
        }
        Glyph::Composite(glyph) => {
            points.extend(glyph.components().iter().map(|component| match component.anchor {
                Anchor::Offset { x, y } => (f64::from(x), f64::from(y)),
                Anchor::Point { .. } => (0.0, 0.0),
            }));
        }
        Glyph::Empty => {}
    }
    let drawn = points.len();
    let edges = entry.edges;
    points.extend([(edges[0], 0.0), (edges[1], 0.0), (0.0, edges[2]), (0.0, edges[3])]);
    if let Some(gvar) = gvar {
        let changes = changes(gvar, id, &points, &contours, axes)?;
        for (point, change) in points.iter_mut().zip(changes) {
            point.0 += change.0;
            point.1 += change.1;
        }
    }

    match &mut entry.glyph {
        Glyph::Simple(glyph) => {
            for (contour, range) in glyph.contours.iter_mut().zip(contours) {
                let mut curve: Vec<CurvePoint> = contour.iter().copied().collect();
                for (target, point) in curve.iter_mut().zip(&points[range]) {
                    (target.x, target.y) = rounded(*point)?;
                }
                *contour = curve.into();
            }
            // Some Apple renderers cut holes where contours overlap unless this is set.
            glyph.overlaps = true;
        }
        Glyph::Composite(glyph) => {
            for (index, component) in glyph.components_mut().iter_mut().enumerate() {
                if let Anchor::Offset { x, y } = &mut component.anchor {
                    (*x, *y) = rounded(points[index])?;
                }
                component.flags.overlap_compound |= index == 0;
            }
        }
        Glyph::Empty => {}
    }
    entry.edges = [points[drawn].0, points[drawn + 1].0, points[drawn + 2].1, points[drawn + 3].1];
    Ok(())
}

fn rounded(point: Point) -> Result<(i16, i16)> {
    let (x, y) = (ot_round(point.0), ot_round(point.1));
    if REACH.contains(&x) && REACH.contains(&y) {
        Ok((x as i16, y as i16))
    } else {
        Err(ReadError::MalformedData("a point is outside the range TrueType allows").into())
    }
}

fn changes(gvar: &Gvar, id: GlyphId, points: &[Point], contours: &[Range<usize>], axes: &[Axis]) -> Result<Vec<Point>> {
    let mut total = vec![(0.0, 0.0); points.len()];
    let Some(variations) = gvar.glyph_variation_data(id)? else {
        return Ok(total);
    };
    for tuple in variations.tuples() {
        let (peak, start, end) = (tuple.peak(), tuple.intermediate_start(), tuple.intermediate_end());
        let value = |at: Option<F2Dot14>| at.map_or(0.0, |at| f64::from(at.to_f32()));
        let strength = Strength::new(axes, |index| {
            let peak = value(peak.get(index));
            match (&start, &end) {
                (Some(start), Some(end)) => (value(start.get(index)), peak, value(end.get(index))),
                _ => (peak.min(0.0), peak, peak.max(0.0)),
            }
        });
        if !strength.applies() {
            continue;
        }
        let mut known: Vec<Option<Point>> = vec![None; points.len()];
        for delta in tuple.deltas() {
            if let Some(slot) = known.get_mut(usize::from(delta.position)) {
                *slot = Some((strength.scale(f64::from(delta.x_delta)), strength.scale(f64::from(delta.y_delta))));
            }
        }
        for contour in contours {
            infer(&mut known[contour.clone()], &points[contour.clone()]);
        }
        for (sum, change) in total.iter_mut().zip(known) {
            let (x, y) = change.unwrap_or_default();
            sum.0 += x;
            sum.1 += y;
        }
    }
    Ok(total)
}

/// Fills in the points a font leaves out to save space, from the nearest listed points on the same contour.
fn infer(changes: &mut [Option<Point>], points: &[Point]) {
    let listed: Vec<usize> = (0..changes.len()).filter(|&index| changes[index].is_some()).collect();
    let (Some(&first), Some(&last)) = (listed.first(), listed.last()) else {
        return;
    };
    for index in 0..changes.len() {
        if changes[index].is_some() {
            continue;
        }
        let next = listed.partition_point(|&at| at < index);
        let after = listed.get(next).copied().unwrap_or(first);
        let before = next.checked_sub(1).map_or(last, |at| listed[at]);
        // Only listed entries are read here, and inferred ones are never listed.
        let (Some(low), Some(high)) = (changes[before], changes[after]) else {
            continue;
        };
        let (from, to, at) = (points[before], points[after], points[index]);
        changes[index] =
            Some((between(at.0, (from.0, low.0), (to.0, high.0)), between(at.1, (from.1, low.1), (to.1, high.1))));
    }
}

fn between(at: f64, (from, low): Point, (to, high): Point) -> f64 {
    if from == to {
        return if low == high { low } else { 0.0 };
    }
    let ((from, low), (to, high)) = if from > to { ((to, high), (from, low)) } else { ((from, low), (to, high)) };
    if at <= from {
        low
    } else if at >= to {
        high
    } else {
        low + (at - from) * ((high - low) / (to - from))
    }
}
