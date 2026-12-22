//! Moves the edge of a shape without adding or removing points, so curves keep the structure they were drawn with.

use kurbo::{Point, Vec2};

use crate::outline::Contour;

/// Sharp tips would otherwise grow into long spikes. Letter apexes and serifs stay well below this.
const MAX_MITER: f64 = 2.0;
/// About 12 degrees. Edges closer to parallel than this meet too far away to compute a corner from.
const CORNER_SINE: f64 = 0.2;
/// About 3 degrees. Rounding to whole units bends curves that were drawn smooth by up to this much.
const SMOOTH_SINE: f64 = 0.05;
/// Outline length, in multiples of the distance moved, below which a bend moves as one piece. A quarter circle this
/// long has a radius of 1.6 distances. Moving the points of a tighter one separately would fold it over itself.
const DETAIL_LENGTH: f64 = 2.5;
/// Cosine of 150 degrees. The end of a thin stroke turns further than this and has no single direction to move in.
const DETAIL_TURN: f64 = -0.866_025_403_784_438_6;
/// Shorter lengths are treated as this one, to avoid dividing by zero.
const TINY: f64 = 1e-9;

/// The outline around one point.
#[derive(Clone, Copy)]
struct Bend {
    /// Unit vector of the line that arrives.
    before: Vec2,
    /// Unit vector of the line that leaves.
    after: Vec2,
    length_before: f64,
    length_after: f64,
}

fn bends(contour: &Contour) -> Vec<Bend> {
    let count = contour.len();
    let step = |index: usize| contour.after(index).at - contour.nodes[index].at;
    let leaving: Vec<(Vec2, f64)> = (0..count)
        .map(|index| {
            // A point that repeats the previous one takes its direction from the next distinct point.
            let steps = (index..index + count).map(|index| step(index % count));
            let step = steps.into_iter().find(|step| step.hypot() > 0.0).unwrap_or_default();
            let length = step.hypot().max(TINY);
            (step / length, length)
        })
        .collect();
    (0..count)
        .map(|index| {
            let (before, length_before) = leaving[(index + count - 1) % count];
            let (after, length_after) = leaving[index];
            Bend { before, after, length_before, length_after }
        })
        .collect()
}

/// Unit vectors that point away from the filled side of the outline at each point.
pub fn outward(contour: &Contour) -> Vec<Vec2> {
    let bends = bends(contour).into_iter();
    bends.map(|bend| normal(bend.before + bend.after)).map(|normal| normal / normal.hypot().max(TINY)).collect()
}

fn normal(direction: Vec2) -> Vec2 {
    Vec2::new(-direction.y, direction.x)
}

/// How far each point moves when upright edges move outward by `dx` and level edges by `dy`.
///
/// Sloped edges move by a mix of the two, and corners move to where their two edges meet again.
pub fn edge_shifts(contour: &Contour, dx: f64, dy: f64) -> Vec<Vec2> {
    let bends = bends(contour);
    let distance = if dx.abs() > dy.abs() { dx } else { dy };
    let mut shifts: Vec<Vec2> = bends
        .iter()
        .map(|bend| {
            let shift = corner_shift(bend.before, bend.after, dx, dy);
            if bend.before.cross(bend.after) * distance <= 0.0 {
                return limited(shift, MAX_MITER * distance.abs());
            }
            // On the inside of a corner, both neighboring lines get shorter. Past half their length, their ends could
            // cross.
            let shortening = shift.dot(bend.before).abs().max(shift.dot(bend.after).abs());
            let room = bend.length_before.min(bend.length_after) / 2.0;
            if shortening > room { shift * (room / shortening.max(TINY)) } else { shift }
        })
        .collect();

    let count = bends.len();
    for (first, last) in details(&bends, DETAIL_LENGTH * distance.abs()) {
        let (into, out) = (bends[first % count].before, bends[last % count].after);
        if into.dot(out) > DETAIL_TURN {
            let shift = limited(corner_shift(into, out, dx, dy), MAX_MITER * distance.abs());
            (first..=last).for_each(|index| shifts[index % count] = shift);
        }
    }
    shifts
}

fn limited(shift: Vec2, longest: f64) -> Vec2 {
    shift * (longest / shift.hypot().max(TINY)).min(1.0)
}

fn corner_shift(before: Vec2, after: Vec2, dx: f64, dy: f64) -> Vec2 {
    let (normal_in, normal_out) = (normal(before), normal(after));
    let cross = normal_in.cross(normal_out);
    if cross.abs() < CORNER_SINE {
        let summed = normal_in + normal_out;
        let along = summed / summed.hypot().max(TINY);
        return Vec2::new(along.x * dx, along.y * dy);
    }
    // Solves for the one move that takes both edges as far along their normals as they should go.
    let far = |normal: Vec2| normal.x * normal.x * dx + normal.y * normal.y * dy;
    let (far_in, far_out) = (far(normal_in), far(normal_out));
    Vec2::new(
        (far_in * normal_out.y - far_out * normal_in.y) / cross,
        (far_out * normal_in.x - far_in * normal_out.x) / cross,
    )
}

/// First and last point of every run of short lines that is no longer than the limit in total. Points past the end
/// continue from the start of the outline.
fn details(bends: &[Bend], limit: f64) -> Vec<(usize, usize)> {
    let count = bends.len();
    let length = |index: usize| bends[index % count].length_after;
    let Some(long) = (0..count).find(|&index| length(index) >= limit) else {
        return Vec::new();
    };
    // Starting after a long line keeps every run in one piece.
    let (mut runs, mut first, mut total) = (Vec::new(), long + 1, 0.0);
    for index in long + 1..=long + count {
        if length(index) < limit {
            total += length(index);
            continue;
        }
        if index > first && total < limit {
            runs.push((first, index));
        }
        (first, total) = (index + 1, 0.0);
    }
    runs
}

/// Indexes of on-curve points that join two curves without a corner.
pub fn smooth_points(contour: &Contour) -> Vec<usize> {
    let bends = bends(contour);
    let joins = |index: &usize| {
        let bend = bends[*index];
        let between_curves = contour.nodes[*index].on && !contour.before(*index).on && !contour.after(*index).on;
        between_curves && bend.before.cross(bend.after).abs() < SMOOTH_SINE && bend.before.dot(bend.after) > 0.0
    };
    (0..contour.len()).filter(joins).collect()
}

/// Puts joins back on the line between their curve handles, which uneven vertical moves can bend.
pub fn restore_smoothness(contour: &mut Contour, smooth: &[usize]) {
    for &index in smooth {
        let (start, end) = (contour.before(index).at, contour.after(index).at);
        let span = end - start;
        if span.hypot2() > 0.0 {
            let along = (contour.nodes[index].at - start).dot(span) / span.hypot2();
            contour.nodes[index].at = start + span * along.clamp(0.0, 1.0);
        }
    }
}

pub fn shifted(contour: &Contour, shifts: &[Vec2]) -> Contour {
    let mut shifts = shifts.iter();
    contour.map(|point: Point| point + shifts.next().copied().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outline::Node;

    fn polygon(points: &[(f64, f64)]) -> Contour {
        Contour { nodes: points.iter().map(|&point| Node::new(point.into(), true)).collect() }
    }

    #[test]
    fn a_box_grows_by_a_different_amount_on_each_axis() {
        let square = polygon(&[(0.0, 0.0), (0.0, 100.0), (100.0, 100.0), (100.0, 0.0)]);
        let grown = shifted(&square, &edge_shifts(&square, 10.0, 3.0));
        assert_eq!(grown, polygon(&[(-10.0, -3.0), (-10.0, 103.0), (110.0, 103.0), (110.0, -3.0)]));
    }

    #[test]
    fn sharp_tips_do_not_grow_into_spikes() {
        let needle = polygon(&[(0.0, 0.0), (5.0, 1000.0), (10.0, 0.0)]);
        let tip = edge_shifts(&needle, 10.0, 10.0)[1];
        assert!(tip.hypot() <= 20.0 + 1e-9 && tip.y > 0.0, "{tip:?}");
    }

    #[test]
    fn small_bends_move_as_one_piece() {
        let blunted = polygon(&[(0.0, 0.0), (0.0, 98.0), (1.0, 99.5), (2.0, 100.0), (100.0, 100.0), (100.0, 0.0)]);
        let shifts = edge_shifts(&blunted, -10.0, -10.0);
        assert!(shifts[1] == shifts[2] && shifts[2] == shifts[3], "{shifts:?}");
        assert!((shifts[1] - Vec2::new(10.0, -10.0)).hypot() < 1e-9, "{shifts:?}");
    }
}
