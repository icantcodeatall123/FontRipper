//! Rounds the outward corners of a shape.

use std::f64::consts::PI;

use kurbo::{Point, Vec2};

use crate::outline::{Contour, Node};

const DEGREE: f64 = PI / 180.0;
/// Shallower joins are how fonts draw flat facets in curves, not corners.
const MIN_TURN: f64 = 25.0 * DEGREE;
/// Anything sharper is a fold left by another edit, not a tip.
const MAX_TURN: f64 = 165.0 * DEGREE;
/// At a stroke's end, two corners turn the outline back on itself. The ranges allow for slanted cuts and tapers.
const END_TURN: (f64, f64) = (55.0 * DEGREE, 125.0 * DEGREE);
const END_TOTAL: (f64, f64) = (150.0 * DEGREE, 210.0 * DEGREE);
/// Longest stroke end, in stems. Diagonal cuts and wide figures reach 1.5; the foot of a slab serif starts near 2.
const END_LENGTH: f64 = 1.6;
/// In radii. Keeps sharp tips, where a true arc would start far down both sides, from losing their length.
const MAX_CUT: f64 = 3.0;
/// In stems. Longest outline that counts as a blunted corner. Fonts with rounder corners are left as they were drawn.
const SPECK: f64 = 0.25;
/// Smaller corners, in units, vanish when the font is saved.
const SMALLEST_CUT: f64 = 0.5;
const SAME_PLACE: f64 = 1e-6;

/// A line, or a curve with one handle.
#[derive(Clone, Copy, Debug)]
struct Segment {
    start: Point,
    handle: Option<Point>,
    end: Point,
}

impl Segment {
    fn length(&self) -> f64 {
        const STEPS: usize = 8;
        let Some(handle) = self.handle else {
            return self.start.distance(self.end);
        };
        let at = |step: usize| {
            let t = step as f64 / STEPS as f64;
            self.start.lerp(handle, t).lerp(handle.lerp(self.end, t), t)
        };
        (0..STEPS).map(|step| at(step).distance(at(step + 1))).sum()
    }

    fn first_heading(&self) -> Vec2 {
        let handle = self.handle.unwrap_or(self.end);
        heading(if apart(self.start, handle) > SAME_PLACE { handle - self.start } else { self.end - handle })
    }

    fn last_heading(&self) -> Vec2 {
        -self.reversed().first_heading()
    }

    fn reversed(&self) -> Self {
        Self { start: self.end, handle: self.handle, end: self.start }
    }

    /// What is left after a share of the segment.
    fn after(&self, t: f64) -> Self {
        let Some(handle) = self.handle else {
            return Self { start: self.start.lerp(self.end, t), ..*self };
        };
        let later = handle.lerp(self.end, t);
        Self { start: self.start.lerp(handle, t).lerp(later, t), handle: Some(later), end: self.end }
    }
}

fn heading(vector: Vec2) -> Vec2 {
    vector / vector.hypot().max(1e-9)
}

fn apart(a: Point, b: Point) -> f64 {
    (a.x - b.x).abs().max((a.y - b.y).abs())
}

fn segments(contour: &Contour) -> Vec<Segment> {
    let segment = |index: usize| {
        let (node, after) = (contour.nodes[index], contour.after(index));
        if !node.on {
            let (start, end) = contour.curve_ends(index);
            return Some(Segment { start, handle: Some(node.at), end });
        }
        after.on.then_some(Segment { start: node.at, handle: None, end: after.at })
    };
    let drawn = |segment: &Segment| apart(segment.start, segment.end) > SAME_PLACE;
    (0..contour.len()).filter_map(segment).filter(drawn).collect()
}

/// Radians that the outline turns between two segments. Outward corners turn clockwise, in counters too, and have
/// positive angles.
fn turn(before: &Segment, after: &Segment) -> f64 {
    let (a, b) = (before.last_heading(), after.first_heading());
    -a.cross(b).atan2(a.dot(b))
}

/// Fonts often blunt a corner with a few tiny lines. Replacing them leaves one corner to round, not several.
///
/// Pairs each segment with the radius that its starting corner had, so that rounding never makes it sharper.
fn without_specks(segments: Vec<Segment>, limit: f64) -> Vec<(Segment, f64)> {
    let count = segments.len();
    let long: Vec<usize> = (0..count).filter(|&index| segments[index].length() >= limit).collect();
    if long.len() < 2 || long.len() == count {
        return segments.into_iter().map(|segment| (segment, 0.0)).collect();
    }
    let next = |k: usize| long[(k + 1) % long.len()];
    let between = |k: usize| {
        let end = if next(k) > long[k] { next(k) } else { next(k) + count };
        (long[k] + 1..end).map(|index| segments[index % count]).collect::<Vec<_>>()
    };
    let corner = |k: usize| {
        let (before, after) = (&segments[long[k]], &segments[next(k)]);
        let total: f64 = between(k).iter().map(Segment::length).sum();
        let turned = turn(before, after).abs();
        let blunted = total > 0.0 && total < limit && MIN_TURN < turned && turned < PI - 0.3;
        let point = if blunted { meeting_point(before, after, 2.0 * limit) } else { None };
        point.map(|point| (point, total / turned))
    };
    let corners: Vec<Option<(Point, f64)>> = (0..long.len()).map(corner).collect();

    let mut kept = Vec::with_capacity(count);
    for (k, &index) in long.iter().enumerate() {
        let (mut segment, mut radius) = (segments[index], 0.0);
        if let Some(corner) = corners[(k + long.len() - 1) % long.len()] {
            (segment.start, radius) = corner;
        }
        if let Some((point, _)) = corners[k] {
            segment.end = point;
        }
        kept.push((segment, radius));
        if corners[k].is_none() {
            kept.extend(between(k).into_iter().map(|speck| (speck, 0.0)));
        }
    }
    kept
}

/// Where two segments would meet if they continued straight on, unless that is further away than `reach`.
fn meeting_point(before: &Segment, after: &Segment, reach: f64) -> Option<Point> {
    let (a, b) = (before.last_heading(), after.first_heading());
    let along = (after.start - before.end).cross(b) / a.cross(b);
    (0.0..=reach).contains(&along).then(|| before.end + a * along)
}

/// The outline between two corners.
struct Side {
    segments: Vec<Segment>,
    length: f64,
    /// At the corner where the side starts.
    turn: f64,
    /// Radius that the corner already had.
    radius: f64,
}

fn sides(pairs: &[(Segment, f64)]) -> Vec<Side> {
    let count = pairs.len();
    let turn = |index: usize| turn(&pairs[(index + count - 1) % count].0, &pairs[index].0);
    let corners: Vec<(usize, f64)> =
        (0..count).map(|index| (index, turn(index))).filter(|(_, turn)| turn.abs() > MIN_TURN).collect();
    let side = |k: usize| {
        let ((first, turn), (last, _)) = (corners[k], corners[(k + 1) % corners.len()]);
        let last = if last > first { last } else { last + count };
        let segments: Vec<Segment> = (first..last).map(|index| pairs[index % count].0).collect();
        Side { length: segments.iter().map(Segment::length).sum(), segments, turn, radius: pairs[first].1 }
    };
    (0..corners.len()).map(side).collect()
}

/// Removes a length from the start of a side. Treats a curve as if it were drawn at an even speed.
fn trim_start(side: &[Segment], mut cut: f64) -> Vec<Segment> {
    for (index, segment) in side.iter().enumerate() {
        let length = segment.length();
        if cut < length {
            let rest = side[index + 1..].iter().copied();
            return std::iter::once(segment.after(cut / length)).chain(rest).collect();
        }
        cut -= length;
    }
    side.last().copied().into_iter().collect()
}

fn reversed(side: &[Segment]) -> Vec<Segment> {
    side.iter().rev().map(Segment::reversed).collect()
}

/// `corners` and `terminals` run from 0 to 1, where 1 turns the end of a stem into a half circle.
pub fn round_corners(contour: &Contour, stem: f64, corners: f64, terminals: f64) -> Contour {
    let sides = sides(&without_specks(segments(contour), SPECK * stem));
    let count = sides.len();
    if count < 2 {
        return contour.clone();
    }
    let within = |value: f64, (low, high): (f64, f64)| low < value && value < high;
    let mut radii: Vec<f64> = sides
        .iter()
        .map(|side| if within(side.turn, (MIN_TURN, MAX_TURN)) { corners * stem / 2.0 } else { 0.0 })
        .collect();
    for (index, side) in sides.iter().enumerate() {
        let next = (index + 1) % count;
        let turns = (side.turn, sides[next].turn);
        let is_end = within(turns.0, END_TURN)
            && within(turns.1, END_TURN)
            && within(turns.0 + turns.1, END_TOTAL)
            && side.length <= END_LENGTH * stem;
        if is_end {
            for corner in [index, next] {
                radii[corner] = radii[corner].max(terminals * side.length / 2.0);
            }
        }
    }

    // A corner uses up part of the sides next to it. Two corners share a side in proportion to what each one wants.
    let wanted: Vec<f64> = sides
        .iter()
        .zip(radii)
        .map(|(side, radius)| match radius.max(side.radius) {
            0.0 => 0.0,
            radius => radius * (side.turn.abs() / 2.0).tan().min(MAX_CUT),
        })
        .collect();
    let mut cuts = wanted.clone();
    for (index, side) in sides.iter().enumerate() {
        let next = (index + 1) % count;
        let (total, room) = (wanted[index] + wanted[next], side.length * 0.999);
        if total > room {
            for corner in [index, next] {
                cuts[corner] = cuts[corner].min(wanted[corner] * room / total);
            }
        }
    }
    if cuts.iter().all(|&cut| cut < SMALLEST_CUT) {
        return contour.clone();
    }

    let trim = |(index, side): (usize, &Side)| {
        let from_start = trim_start(&side.segments, cuts[index]);
        reversed(&trim_start(&reversed(&from_start), cuts[(index + 1) % count]))
    };
    let trimmed: Vec<Vec<Segment>> = sides.iter().enumerate().map(trim).collect();
    let mut nodes: Vec<Node> = Vec::new();
    for (index, side) in trimmed.iter().enumerate() {
        if cuts[index] >= SMALLEST_CUT
            && let (Some(before), Some(after)) = (trimmed[(index + count - 1) % count].last(), side.first())
        {
            // Two curves follow a quarter circle to within 0.4% of its radius. One would be off by 6%.
            let [first, second] = arc_handles(before.end, before.last_heading(), after.start, after.first_heading());
            nodes.extend([Node::new(before.end, true), Node::new(first, false), Node::new(second, false)]);
        }
        for segment in side {
            nodes.push(Node::new(segment.start, true));
            nodes.extend(segment.handle.map(|handle| Node::new(handle, false)));
        }
    }
    let rounded = Contour { nodes };
    let moved = |index: &usize| apart(rounded.nodes[*index].at, rounded.before(*index).at) > 0.01;
    Contour { nodes: (0..rounded.len()).filter(moved).map(|index| rounded.nodes[index]).collect() }
}

fn arc_handles(a: Point, heading_a: Vec2, b: Point, heading_b: Vec2) -> [Point; 2] {
    let (cross, chord) = (heading_a.cross(heading_b), b - a);
    if cross.abs() > 1e-3 {
        let (along_a, along_b) = (chord.cross(heading_b) / cross, heading_a.cross(chord) / cross);
        let limit = 4.0 * chord.hypot();
        if 0.0 < along_a && along_a < limit && 0.0 < along_b && along_b < limit {
            let turn = cross.atan2(heading_a.dot(heading_b)).abs();
            let share = (turn / 4.0).tan() / (turn / 2.0).tan();
            return [a + heading_a * along_a * share, b - heading_b * along_b * share];
        }
    }
    [a + chord / 4.0, b - chord / 4.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_radius_turns_a_stem_end_into_a_half_circle() {
        let corners = [(0.0, 0.0), (0.0, 700.0), (100.0, 700.0), (100.0, 0.0)];
        let stem = Contour { nodes: corners.iter().map(|&corner| Node::new(corner.into(), true)).collect() };
        for (corners, terminals) in [(1.0, 0.0), (0.0, 1.0)] {
            let rounded = round_corners(&stem, 100.0, corners, terminals);
            let removed = stem.area() - rounded.area();
            // Four corners, each missing the area between a square and its quarter circle.
            let expected = (4.0 - PI) * 50.0 * 50.0;
            assert!((removed / expected - 1.0).abs() < 0.03, "{removed} instead of {expected}");
        }
        assert_eq!(round_corners(&stem, 100.0, 0.0, 0.0), stem);
    }

    #[test]
    fn a_blunted_corner_counts_as_one() {
        let corners = [(0.0, 0.0), (0.0, 690.0), (4.0, 697.0), (10.0, 700.0), (300.0, 700.0), (300.0, 0.0)];
        let blunted = Contour { nodes: corners.iter().map(|&corner| Node::new(corner.into(), true)).collect() };
        let rounded = round_corners(&blunted, 100.0, 0.6, 0.0);
        assert!(rounded.points().all(|point| point.distance(Point::new(4.0, 697.0)) > 1.0), "{rounded:?}");
    }
}
