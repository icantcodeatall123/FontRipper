//! Reads and writes the outlines and spacing of a font as one unit, because the format repeats facts about each in the
//! other's tables.

use kurbo::{Affine, Point as KurboPoint};
use write_fonts::dump_table;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::read::tables::glyf::{Anchor, CurvePoint, Glyph as Source};
use write_fonts::read::{FontRef, ReadError, TableProvider};
use write_fonts::tables::glyf::{Bbox, Component, CompositeGlyph, Contour, GlyfLocaBuilder, Glyph, SimpleGlyph};
use write_fonts::tables::loca::LocaFormat;
use write_fonts::types::GlyphId;

use crate::error::{Result, optional, ot_round};

/// Points past this depth can only come from a font whose components contain themselves.
const MAX_NESTING: usize = 64;

pub type Point = (f64, f64);

pub struct Placed {
    pub glyph: Glyph,
    /// The left, right, top, and bottom edges of the glyph's advance box.
    pub edges: [f64; 4],
}

/// Finished tables, and the totals that the header tables repeat.
pub struct Tables {
    pub glyf: Vec<u8>,
    pub loca: Vec<u8>,
    pub long_loca: bool,
    pub bounds: Bbox,
    pub limits: Limits,
    pub horizontal: Metrics,
    pub vertical: Option<Metrics>,
}

/// A finished `hmtx` or `vmtx` table and the totals its header table repeats.
pub struct Metrics {
    pub table: Vec<u8>,
    pub long_count: u16,
    pub widest_advance: u16,
    pub least_leading: i16,
    pub least_trailing: i16,
    pub furthest: i16,
    pub average_advance: i16,
    pub bearings_match_bounds: bool,
}

/// The largest counts in any glyph, which renderers use to reserve memory.
#[derive(Clone, Copy, Default)]
pub struct Limits {
    pub points: u16,
    pub contours: u16,
    pub composite_points: u16,
    pub composite_contours: u16,
    pub components: u16,
    pub depth: u16,
}

/// Instructions are left out, because they refer to outlines as the base font's designers drew them.
pub fn load(font: &FontRef) -> Result<Vec<Placed>> {
    let (glyf, loca) = (font.glyf()?, font.loca(None)?);
    let (hmtx, vmtx) = (font.hmtx()?, optional(font.vmtx())?);
    let count = font.maxp()?.num_glyphs();

    let mut placed = Vec::with_capacity(count.into());
    for id in (0..count).map(GlyphId::from) {
        let source = loca.get_glyf(id, &glyf)?;
        let (left, top) = source.as_ref().map_or((0, 0), |glyph| (glyph.x_min(), glyph.y_max()));
        let advance = hmtx.advance(id).ok_or(ReadError::OutOfBounds)?;
        let start = f64::from(left) - f64::from(hmtx.side_bearing(id).unwrap_or(0));
        let mut edges = [start, start + f64::from(advance), 0.0, 0.0];
        if let Some(vmtx) = &vmtx {
            edges[2] = f64::from(top) + f64::from(vmtx.side_bearing(id).unwrap_or(0));
            edges[3] = edges[2] - f64::from(vmtx.advance(id).unwrap_or(0));
        }
        placed.push(Placed { glyph: source.map_or(Ok(Glyph::Empty), |glyph| read(&glyph))?, edges });
    }
    Ok(placed)
}

fn read(source: &Source) -> Result<Glyph> {
    match source {
        Source::Simple(source) => {
            let points: Vec<CurvePoint> = source.points().collect();
            let mut contours: Vec<Contour> = Vec::new();
            let mut start = 0;
            for end in source.end_pts_of_contours() {
                let end = usize::from(end.get()) + 1;
                if end <= start {
                    return Err(ReadError::MalformedData("a contour ends before it starts").into());
                }
                let contour = points.get(start..end).ok_or(ReadError::OutOfBounds)?;
                contours.push(contour.to_vec().into());
                start = end;
            }
            if start != points.len() {
                return Err(ReadError::MalformedData("contours do not cover the glyph's points").into());
            }
            if contours.is_empty() {
                return Ok(Glyph::Empty);
            }
            let overlaps = source.has_overlapping_contours();
            Ok(Glyph::Simple(SimpleGlyph { contours, overlaps, ..Default::default() }))
        }
        Source::Composite(source) => {
            let mut glyph: CompositeGlyph = source.to_owned_table();
            glyph.set_instructions(&[]);
            Ok(Glyph::Composite(glyph))
        }
    }
}

pub fn assemble(mut placed: Vec<Placed>, vertical: bool) -> Result<Tables> {
    let mut flattened = vec![None; placed.len()];
    for index in 0..placed.len() {
        flatten(&placed, index, &mut flattened, 0)?;
    }
    let boxes: Vec<Bbox> = flattened.iter().flatten().map(|points| bounds(points)).collect();
    let limits = limits(&placed);

    let mut builder = GlyfLocaBuilder::new();
    let mut drawn = Vec::new();
    for (entry, &bbox) in placed.iter_mut().zip(&boxes) {
        match &mut entry.glyph {
            Glyph::Simple(glyph) => glyph.bbox = bbox,
            Glyph::Composite(glyph) => glyph.bbox = bbox,
            Glyph::Empty => {}
        }
        drawn.push(!matches!(entry.glyph, Glyph::Empty));
        builder.add_glyph(&entry.glyph)?;
    }
    let (glyf, loca, format) = builder.build();

    let across = placed.iter().zip(&boxes).map(|(entry, bbox)| Bearing {
        advance: entry.edges[1] - entry.edges[0],
        leading: f64::from(bbox.x_min) - entry.edges[0],
        extent: i32::from(bbox.x_max) - i32::from(bbox.x_min),
        start: bbox.x_min,
    });
    let down = placed.iter().zip(&boxes).map(|(entry, bbox)| Bearing {
        advance: entry.edges[2] - entry.edges[3],
        leading: entry.edges[2] - f64::from(bbox.y_max),
        extent: i32::from(bbox.y_max) - i32::from(bbox.y_min),
        start: bbox.y_max,
    });
    Ok(Tables {
        glyf: dump_table(&glyf)?,
        loca: dump_table(&loca)?,
        long_loca: format == LocaFormat::Long,
        bounds: union(boxes.iter().zip(&drawn).filter(|(_, drawn)| **drawn).map(|(bbox, _)| *bbox)),
        limits,
        horizontal: metrics(across, &drawn),
        vertical: vertical.then(|| metrics(down, &drawn)),
    })
}

#[derive(Clone, Copy, Default)]
pub struct Size {
    points: usize,
    contours: usize,
    /// How many levels of glyphs made from other glyphs there are.
    pub depth: usize,
}

/// Call after `flatten`, which rejects glyphs that contain themselves.
pub fn sizes(placed: &[Placed]) -> Vec<Size> {
    fn size(placed: &[Placed], index: usize, known: &mut [Option<Size>]) -> Size {
        if let Some(size) = known[index] {
            return size;
        }
        let mut total = Size::default();
        match &placed[index].glyph {
            Glyph::Empty => {}
            Glyph::Simple(glyph) => {
                total.points = glyph.contours.iter().map(|contour| contour.len()).sum();
                total.contours = glyph.contours.len();
            }
            Glyph::Composite(glyph) => {
                for part in glyph.components() {
                    let part = size(placed, part.glyph.to_u32() as usize, known);
                    total.points += part.points;
                    total.contours += part.contours;
                    total.depth = total.depth.max(part.depth);
                }
                total.depth += 1;
            }
        }
        known[index] = Some(total);
        total
    }
    let mut known = vec![None; placed.len()];
    (0..placed.len()).map(|index| size(placed, index, &mut known)).collect()
}

fn limits(placed: &[Placed]) -> Limits {
    let narrow = |value: usize| u16::try_from(value).unwrap_or(u16::MAX);
    let mut limits = Limits::default();
    for (entry, size) in placed.iter().zip(sizes(placed)) {
        if let Glyph::Composite(glyph) = &entry.glyph {
            limits.composite_points = limits.composite_points.max(narrow(size.points));
            limits.composite_contours = limits.composite_contours.max(narrow(size.contours));
            limits.components = limits.components.max(narrow(glyph.components().len()));
            limits.depth = limits.depth.max(narrow(size.depth));
        } else {
            limits.points = limits.points.max(narrow(size.points));
            limits.contours = limits.contours.max(narrow(size.contours));
        }
    }
    limits
}

/// Every point of a glyph with its components placed, for measuring bounds.
fn flatten(glyphs: &[Placed], index: usize, done: &mut [Option<Vec<Point>>], depth: usize) -> Result<()> {
    if done[index].is_some() {
        return Ok(());
    }
    if depth > MAX_NESTING {
        return Err(ReadError::MalformedData("a glyph contains itself").into());
    }
    let mut points: Vec<Point> = Vec::new();
    match &glyphs[index].glyph {
        Glyph::Empty => {}
        Glyph::Simple(glyph) => {
            let curve = glyph.contours.iter().flat_map(|contour| contour.iter());
            points.extend(curve.map(|point| (f64::from(point.x), f64::from(point.y))));
        }
        Glyph::Composite(glyph) => {
            for component in glyph.components() {
                let child = component.glyph.to_u32() as usize;
                if child >= glyphs.len() {
                    return Err(ReadError::OutOfBounds.into());
                }
                flatten(glyphs, child, done, depth + 1)?;
                let part = done[child].as_deref().unwrap_or_default();
                let placement = placement(component, &points, part)?;
                let mut placed: Vec<Point> =
                    part.iter().map(|&point| (placement * KurboPoint::from(point)).into()).collect();
                points.append(&mut placed);
            }
        }
    }
    done[index] = Some(points);
    Ok(())
}

/// Where a part goes, given the points drawn before it and its own points.
fn placement(component: &Component, before: &[Point], part: &[Point]) -> Result<Affine> {
    let part_scale = &component.transform;
    let [xx, yx, xy, yy] =
        [part_scale.xx, part_scale.yx, part_scale.xy, part_scale.yy].map(|value| f64::from(value.to_f32()));
    let turn = Affine::new([xx, yx, xy, yy, 0.0, 0.0]);
    let shift = match component.anchor {
        Anchor::Offset { x, y } => {
            let offset = KurboPoint::new(f64::from(x), f64::from(y));
            if component.flags.scaled_component_offset { turn * offset } else { offset }.to_vec2()
        }
        Anchor::Point { base, component } => {
            let on_base = before.get(usize::from(base)).ok_or(ReadError::OutOfBounds)?;
            let on_part = part.get(usize::from(component)).ok_or(ReadError::OutOfBounds)?;
            KurboPoint::from(*on_base) - turn * KurboPoint::from(*on_part)
        }
    };
    Ok(turn.then_translate(shift))
}

/// Replaces placements that name point numbers, which stop being right once outlines change, with plain offsets.
/// Returns the points of every glyph with its components placed. Fails if a glyph contains itself.
pub fn resolve_point_anchors(placed: &mut [Placed]) -> Result<Vec<Vec<Point>>> {
    let mut flattened = vec![None; placed.len()];
    for index in 0..placed.len() {
        flatten(placed, index, &mut flattened, 0)?;
    }
    for entry in placed {
        let Glyph::Composite(glyph) = &mut entry.glyph else {
            continue;
        };
        let mut points: Vec<Point> = Vec::new();
        for component in glyph.components_mut() {
            let part = flattened[component.glyph.to_u32() as usize].as_deref().unwrap_or_default();
            let placement = placement(component, &points, part)?;
            points.extend(part.iter().map(|&point| Point::from(placement * KurboPoint::from(point))));
            if let Anchor::Point { .. } = component.anchor {
                let shift = placement.translation();
                component.anchor = Anchor::Offset { x: ot_round(shift.x) as i16, y: ot_round(shift.y) as i16 };
                component.flags.scaled_component_offset = false;
            }
        }
    }
    Ok(flattened.into_iter().map(Option::unwrap_or_default).collect())
}

/// Call after `resolve_point_anchors`.
pub fn offset_placement(component: &Component) -> Result<Affine> {
    placement(component, &[], &[])
}

fn bounds(points: &[Point]) -> Bbox {
    let Some(&first) = points.first() else {
        return Bbox::default();
    };
    let (low, high) = points.iter().fold((first, first), |(low, high), point| {
        ((low.0.min(point.0), low.1.min(point.1)), (high.0.max(point.0), high.1.max(point.1)))
    });
    let [x_min, y_min, x_max, y_max] = [low.0, low.1, high.0, high.1].map(|value| ot_round(value) as i16);
    Bbox { x_min, y_min, x_max, y_max }
}

fn union(boxes: impl Iterator<Item = Bbox>) -> Bbox {
    boxes.reduce(Bbox::union).unwrap_or_default()
}

struct Bearing {
    advance: f64,
    leading: f64,
    extent: i32,
    start: i16,
}

fn metrics(bearings: impl Iterator<Item = Bearing>, drawn: &[bool]) -> Metrics {
    let mut rows: Vec<(u16, i16)> = Vec::with_capacity(drawn.len());
    let (mut leading, mut trailing, mut furthest) = (Vec::new(), Vec::new(), Vec::new());
    let mut bearings_match_bounds = true;
    for (bearing, &drawn) in bearings.zip(drawn) {
        let (advance, lead) = (ot_round(bearing.advance).max(0.0) as u16, ot_round(bearing.leading) as i16);
        rows.push((advance, lead));
        if drawn {
            bearings_match_bounds &= lead == bearing.start;
            leading.push(i32::from(lead));
            trailing.push(i32::from(advance) - i32::from(lead) - bearing.extent);
            furthest.push(i32::from(lead) + bearing.extent);
        }
    }

    // The format lets a run of equal advances at the end be stored once.
    let last = rows.last().map_or(0, |row| row.0);
    let repeats = rows.iter().rev().take_while(|row| row.0 == last).count();
    let long_count = (rows.len() + 1).saturating_sub(repeats).max(1);
    let mut table = Vec::with_capacity(rows.len() * 4);
    for (index, (advance, lead)) in rows.iter().enumerate() {
        if index < long_count {
            table.extend(advance.to_be_bytes());
        }
        table.extend(lead.to_be_bytes());
    }

    let wide: Vec<f64> = rows.iter().filter(|row| row.0 > 0).map(|row| f64::from(row.0)).collect();
    let average = if wide.is_empty() { 0.0 } else { wide.iter().sum::<f64>() / wide.len() as f64 };
    Metrics {
        table,
        long_count: long_count as u16,
        widest_advance: rows.iter().map(|row| row.0).max().unwrap_or(0),
        least_leading: leading.into_iter().min().unwrap_or(0) as i16,
        least_trailing: trailing.into_iter().min().unwrap_or(0) as i16,
        furthest: furthest.into_iter().max().unwrap_or(0) as i16,
        average_advance: ot_round(average) as i16,
        bearings_match_bounds,
    }
}
