//! Edits that change how thick strokes are, or keep their thickness while letters get wider or narrower.

use std::collections::HashSet;

use kurbo::{Point, Vec2};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use super::offset::{edge_shifts, outward, restore_smoothness, shifted, smooth_points};
use super::outlines::Outlines;
use super::{CannotEdit, Proportions, edit_shapes};
use crate::measure::median;
use crate::names::stem_of;
use crate::outline::Contour;

/// Glyphs with strokes thinner than this share of a letter's, such as superscripts, change in proportion. Letters all
/// stay above it, so they get exactly the same change and keep matching stems.
const SMALL_GLYPH: f64 = 0.75;
/// Vertical part of the outward direction above which an edge counts as the top or bottom of a stroke.
const OUTER_EDGE: f64 = 0.9;

pub fn change_weight(outlines: &mut Outlines, percent: f64) -> Result<(), CannotEdit> {
    let zones = Proportions::of(outlines)?;
    let growth = Vec2::new(zones.stem * percent / 200.0, bar_growth(&zones, percent));
    change_strokes(outlines, "Weight", zones, 1.0, growth);
    Ok(())
}

pub fn change_width(outlines: &mut Outlines, percent: f64) -> Result<(), CannotEdit> {
    let (zones, scale) = (Proportions::of(outlines)?, percent / 100.0);
    // Scaling makes stems thinner or thicker by this much on each side, and moving the edges undoes it.
    let lost = zones.stem * (1.0 - scale) / 2.0;
    change_strokes(outlines, "Width", zones, scale, Vec2::new(lost, 0.0));
    Ok(())
}

pub fn change_contrast(outlines: &mut Outlines, percent: f64) -> Result<(), CannotEdit> {
    let zones = Proportions::of(outlines)?;
    change_strokes(outlines, "Contrast", zones, 1.0, Vec2::new(0.0, bar_growth(&zones, -percent)));
    Ok(())
}

/// How far to move each edge of a crossbar so that it ends up `percent` thicker.
///
/// Keeping letter heights fixed squeezes everything between top and bottom, bars included, so this solves
/// `(bar + 2 * growth) * (1 - 2 * growth / cap_height) = wanted thickness`.
fn bar_growth(zones: &Proportions, percent: f64) -> f64 {
    let (cap, rest) = (zones.cap_height, zones.cap_height - zones.bar);
    (rest - (rest * rest - 4.0 * cap * zones.bar * percent / 100.0).max(0.0).sqrt()) / 4.0
}

/// Scales widths, then moves edges outward by `growth`, or by less in glyphs with thin strokes.
fn change_strokes(outlines: &mut Outlines, label: &str, zones: Proportions, scale: f64, growth: Vec2) {
    let (strokes, text) = (stroke_scale(outlines), text_glyphs(outlines));
    let side = if outlines.fixed_pitch { 0.0 } else { growth.x };

    edit_shapes(outlines, label, |glyph, contours, strength| {
        let growth = growth * strength * strokes[glyph];
        let scaled: Vec<Contour> =
            contours.iter().map(|contour| contour.map(|point| Point::new(point.x * scale, point.y))).collect();
        let grow = |contour: &Contour| {
            let grown = shifted(contour, &edge_shifts(contour, growth.x, growth.y));
            grown.map(|point| point + Vec2::new(side, 0.0))
        };
        let mut grown: Vec<Contour> = scaled.iter().map(grow).collect();
        if growth.y != 0.0 {
            keep_heights(&scaled, &mut grown, growth.y, &zones, text.contains(&glyph));
        }
        for (contour, before) in grown.iter_mut().zip(&scaled) {
            restore_smoothness(contour, &smooth_points(before));
        }
        grown
    });
    outlines.move_parts(|part| part.offset.x *= scale);
    outlines.scale_advances(scale, 2.0 * side);
    outlines.move_anchors(move |_, point| Point::new(point.x * scale + side, point.y));
    outlines.scale_kerning(scale);
}

/// How much of a stroke change each glyph gets.
fn stroke_scale(outlines: &Outlines) -> Vec<f64> {
    let thickness = |contours: &[Contour]| {
        let edge = |contour: &Contour| {
            let polygon = contour.polygon();
            polygon.iter().zip(polygon.iter().cycle().skip(1)).map(|(a, b)| a.distance(*b)).sum::<f64>()
        };
        let area: f64 = contours.iter().map(Contour::area).sum();
        2.0 * area / contours.iter().map(edge).sum::<f64>().max(1e-9)
    };
    let letters = "HOnox".chars().filter_map(|c| outlines.characters.get(&c));
    let typical = median(letters.map(|&glyph| thickness(&outlines.contours(glyph))).collect()).unwrap_or(1.0);
    let mut scales = vec![1.0; outlines.shapes.len()];
    for (glyph, contours) in outlines.simple() {
        let ratio = thickness(contours) / typical;
        if ratio < SMALL_GLYPH {
            scales[glyph] = ratio.max(0.05);
        }
    }
    scales
}

/// Letters and figures, including alternates that only their names connect to them.
fn text_glyphs(outlines: &Outlines) -> HashSet<usize> {
    let is_text =
        |c: char| matches!(c.general_category_group(), GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number);
    let encoded: HashSet<usize> =
        outlines.characters.iter().filter(|(c, _)| is_text(**c)).map(|(_, &glyph)| glyph).collect();
    let names: HashSet<&str> = encoded.iter().map(|&glyph| outlines.names[glyph].as_str()).collect();
    let alternates = outlines.names.iter().enumerate().filter(|(_, name)| names.contains(stem_of(name)));
    encoded.iter().copied().chain(alternates.map(|(glyph, _)| glyph)).collect()
}

/// Moves the tops and bottoms of letters back to where they were after their edges moved by `growth`.
fn keep_heights(before: &[Contour], after: &mut [Contour], growth: f64, zones: &Proportions, is_text: bool) {
    let slack = zones.cap_height * 0.03;
    // Heights to keep, and the direction in which each one grew. Later entries win.
    let mut pins: Vec<(f64, f64)> = Vec::new();
    for contour in before {
        for (point, up) in contour.points().zip(outward(contour)) {
            let near = |heights: &[f64]| heights.iter().any(|height| (point.y - height).abs() < slack);
            if up.y > OUTER_EDGE && near(&[zones.x_height, zones.cap_height, zones.ascender]) {
                pins.push((point.y, 1.0));
            } else if up.y < -OUTER_EDGE && near(&[0.0, zones.descender]) {
                pins.push((point.y, -1.0));
            }
        }
    }
    let heights = || before.iter().flat_map(Contour::points).map(|point| point.y);
    let (lowest, highest) = (heights().fold(f64::INFINITY, f64::min), heights().fold(f64::NEG_INFINITY, f64::max));
    if is_text {
        pins.extend([(lowest, -1.0), (highest, 1.0)]);
    } else if highest.abs() < slack {
        // Cedillas and similar marks hang from the baseline and would come loose from their letter.
        pins.push((highest, 1.0));
    }
    pins.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut shifts: Vec<(f64, f64)> = Vec::new();
    for (index, &(old, direction)) in pins.iter().enumerate() {
        if pins.get(index + 1).is_some_and(|next| next.0 == old) {
            continue;
        }
        let new = old + growth * direction;
        // Overshoots put several pins close together. Dropping any that would swap places keeps the mapping in order.
        if shifts.last().is_none_or(|last| new > last.0) {
            shifts.push((new, old - new));
        }
    }
    for contour in after {
        *contour = contour.map(|point| Point::new(point.x, point.y + interpolate(&shifts, point.y)));
    }
}

/// The value at `x` on the line through `points`, which stays level past both ends.
pub fn interpolate(points: &[(f64, f64)], x: f64) -> f64 {
    let above = points.partition_point(|point| point.0 <= x);
    match (above.checked_sub(1).map(|below| points[below]), points.get(above)) {
        (Some(low), Some(high)) => low.1 + (high.1 - low.1) * (x - low.0) / (high.0 - low.0),
        (Some(end), None) => end.1,
        (None, Some(end)) => end.1,
        (None, None) => 0.0,
    }
}
