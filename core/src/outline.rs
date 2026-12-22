//! Closed outlines made of lines and quadratic curves, as TrueType stores them.

use kurbo::{BezPath, PathEl, Point, Rect};
use write_fonts::read::tables::glyf::CurvePoint;
use write_fonts::tables::glyf;

use crate::error::ot_round;

/// How far a point may be from the middle of its neighbors and still count as the one that TrueType leaves out.
const MIDDLE: f64 = 1e-3;
/// How far a point may be from a line and still count as on it. Merging leaves errors far below this, and a point on a
/// whole number that misses a line does so by more in any letter up to 10,000 units long.
const STRAIGHT: f64 = 1e-4;
/// Just inside the TrueType specification's limit. The glyph writer overflows on steps longer than twice this.
pub const REACH: f64 = 16383.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub at: Point,
    /// Whether the outline passes through the point, or only bends toward it.
    pub on: bool,
}

impl Node {
    pub fn new(at: Point, on: bool) -> Self {
        Self { at, on }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contour {
    pub nodes: Vec<Node>,
}

impl Contour {
    pub fn read(stored: &glyf::Contour) -> Self {
        let node = |point: &CurvePoint| Node::new(Point::new(point.x.into(), point.y.into()), point.on_curve);
        Self { nodes: stored.iter().map(node).collect() }
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn points(&self) -> impl Iterator<Item = Point> + '_ {
        self.nodes.iter().map(|node| node.at)
    }

    pub fn map(&self, mut place: impl FnMut(Point) -> Point) -> Self {
        Self { nodes: self.nodes.iter().map(|node| Node::new(place(node.at), node.on)).collect() }
    }

    pub fn reversed(&self) -> Self {
        Self { nodes: self.nodes.iter().rev().copied().collect() }
    }

    pub fn before(&self, index: usize) -> Node {
        self.nodes[(index + self.len() - 1) % self.len()]
    }

    pub fn after(&self, index: usize) -> Node {
        self.nodes[(index + 1) % self.len()]
    }

    /// Positive for a filled shape and negative for a counter, following TrueType winding.
    pub fn area(&self) -> f64 {
        let polygon = self.polygon();
        let next = polygon.iter().cycle().skip(1);
        polygon.iter().zip(next).map(|(a, b)| b.x * a.y - a.x * b.y).sum::<f64>() / 2.0
    }

    /// The corners of a polygon with exactly the area inside the curves.
    pub fn polygon(&self) -> Vec<Point> {
        let mut polygon = Vec::with_capacity(self.len() * 3);
        for (index, node) in self.nodes.iter().enumerate() {
            if node.on {
                polygon.push(node.at);
                continue;
            }
            let (start, end) = self.curve_ends(index);
            // A quadratic curve covers two thirds of the triangle that its control point forms.
            polygon.extend([start, start.midpoint(end).lerp(node.at, 2.0 / 3.0), end]);
        }
        polygon
    }

    /// Where the curve that a control point bends starts and ends.
    pub fn curve_ends(&self, index: usize) -> (Point, Point) {
        let (before, control, after) = (self.before(index), self.nodes[index].at, self.after(index));
        let end = |neighbor: Node| if neighbor.on { neighbor.at } else { control.midpoint(neighbor.at) };
        (end(before), end(after))
    }

    pub fn draw(&self, path: &mut BezPath) {
        // Some fonts keep contours of one or two points as anchors. They draw nothing.
        if self.len() < 2 {
            return;
        }
        let first = self.nodes.iter().position(|node| node.on);
        path.move_to(match first {
            Some(first) => self.nodes[first].at,
            None => self.curve_ends(0).0,
        });
        let steps = match first {
            Some(first) => first + 1..first + 1 + self.len(),
            None => 0..self.len(),
        };
        for index in steps.map(|step| step % self.len()) {
            let node = self.nodes[index];
            if !node.on {
                path.quad_to(node.at, self.curve_ends(index).1);
            } else if self.before(index).on {
                path.line_to(node.at);
            }
        }
        path.close_path();
    }

    /// Returns `None` for contours that enclose nothing.
    pub fn from_path(elements: &[PathEl]) -> Option<Self> {
        let mut nodes: Vec<Node> = Vec::new();
        for element in elements {
            match *element {
                PathEl::MoveTo(to) | PathEl::LineTo(to) => nodes.push(Node::new(to, true)),
                PathEl::QuadTo(control, to) => nodes.extend([Node::new(control, false), Node::new(to, true)]),
                // TrueType outlines have no cubic curves, and merging does not add any.
                PathEl::CurveTo(..) => return None,
                PathEl::ClosePath => {}
            }
        }
        if nodes.len() > 1 && nodes.first() == nodes.last() {
            nodes.pop();
        }
        let contour = Self { nodes }.without_spare_points().without_implied_points();
        (contour.len() > 2).then_some(contour)
    }

    /// The contour as a font file stores it, with whole numbers, or `None` if nothing is left of it.
    pub fn rounded(&self) -> Option<Self> {
        let whole = |value: f64| ot_round(value).clamp(-REACH, REACH);
        let mut nodes: Vec<Node> = Vec::with_capacity(self.len());
        for node in &self.nodes {
            let at = Point::new(whole(node.at.x), whole(node.at.y));
            // Rounding can put two points in the same place.
            match nodes.last_mut() {
                Some(last) if last.at == at => last.on |= node.on,
                _ => nodes.push(Node::new(at, node.on)),
            }
        }
        if let [first, .., last] = nodes[..]
            && first.at == last.at
        {
            nodes[0].on |= last.on;
            nodes.pop();
        }
        (nodes.len() > 2).then_some(Self { nodes })
    }

    pub fn stored(&self) -> Option<glyf::Contour> {
        let point = |node: &Node| CurvePoint::new(node.at.x as i16, node.at.y as i16, node.on);
        Some(self.rounded()?.nodes.iter().map(point).collect::<Vec<_>>().into())
    }

    /// Leaves out points halfway between two control points, which TrueType puts back.
    pub fn without_implied_points(&self) -> Self {
        let implied = |index: usize| {
            let (before, node, after) = (self.before(index), self.nodes[index], self.after(index));
            node.on && !before.on && !after.on && before.at.midpoint(after.at).distance(node.at) < MIDDLE
        };
        Self { nodes: (0..self.len()).filter(|&index| !implied(index)).map(|index| self.nodes[index]).collect() }
    }

    /// Leaves out points along straight lines. Some fonts, such as Recursive, draw lines as curves so that their
    /// masters match, and edits work better on lines.
    pub fn without_spare_points(&self) -> Self {
        // Lines can continue into a curve without a stored point in between, so each curve is checked on its own.
        let mut nodes: Vec<Node> = Vec::with_capacity(self.len() * 2);
        for (index, node) in self.nodes.iter().enumerate() {
            nodes.push(*node);
            let after = self.after(index);
            if !node.on && !after.on {
                nodes.push(Node::new(node.at.midpoint(after.at), true));
            }
        }
        let mut index = 0;
        while nodes.len() > 2 && index < nodes.len() {
            let (before, node) = (nodes[(index + nodes.len() - 1) % nodes.len()], nodes[index]);
            let after = nodes[(index + 1) % nodes.len()];
            if before.on && after.on && is_straight(before.at, node.at, after.at) {
                nodes.remove(index);
                // The line before this one can now be part of a longer one.
                index = index.saturating_sub(1);
            } else {
                index += 1;
            }
        }
        // Stored points stay even where TrueType could leave them out, because edits hold on to the tops of curves there.
        let stored = |point: Point| self.nodes.iter().any(|node| node.on && node.at == point);
        let count = nodes.len();
        let between_curves = |index: usize| !nodes[(index + count - 1) % count].on && !nodes[(index + 1) % count].on;
        let needed = |&index: &usize| !nodes[index].on || !between_curves(index) || stored(nodes[index].at);
        Self { nodes: (0..count).filter(needed).map(|index| nodes[index]).collect() }
    }
}

/// Whether a point lies on the line between two others.
fn is_straight(from: Point, between: Point, to: Point) -> bool {
    let (chord, step) = (to - from, between - from);
    let length = chord.hypot();
    (0.0..=length).contains(&(step.dot(chord) / length)) && step.cross(chord).abs() / length < STRAIGHT
}

pub fn to_path(contours: &[Contour]) -> BezPath {
    let mut path = BezPath::new();
    contours.iter().for_each(|contour| contour.draw(&mut path));
    path
}

pub fn from_path(path: &BezPath) -> Vec<Contour> {
    path.subpaths().filter_map(Contour::from_path).collect()
}

/// The box around the polygons that stand in for the curves.
pub fn bounds(contours: &[Contour]) -> Option<Rect> {
    let mut corners = contours.iter().flat_map(Contour::polygon);
    let first = corners.next()?;
    Some(corners.fold(Rect::from_points(first, first), |bounds, corner| bounds.union_pt(corner)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contour(points: &[(i16, i16, bool)]) -> Contour {
        let node = |&(x, y, on): &(i16, i16, bool)| Node::new(Point::new(x.into(), y.into()), on);
        Contour { nodes: points.iter().map(node).collect() }
    }

    fn needed(points: &[(i16, i16, bool)]) -> Vec<(f64, f64)> {
        contour(points).without_spare_points().points().map(Into::into).collect()
    }

    #[test]
    fn straight_curves_become_lines() {
        let square = [(0, 0, true), (0, 50, false), (0, 100, true), (50, 100, true), (100, 100, true), (100, 0, true)];
        assert_eq!(needed(&square), [(0.0, 0.0), (0.0, 100.0), (100.0, 100.0), (100.0, 0.0)]);
    }

    #[test]
    fn points_that_shape_the_outline_stay() {
        let nearly_straight = [(0, 0, true), (1, 500, true), (0, 1000, true), (300, 500, false)];
        assert_eq!(needed(&nearly_straight).len(), 4);
        // The middle point is on the line but beyond its end, so removing it would cut off a spike.
        let spike = [(0, 0, true), (0, 200, true), (0, 100, true), (100, 100, true), (100, 0, true)];
        assert_eq!(needed(&spike).len(), 5);
        let circle = [(0, 0, false), (0, 100, false), (100, 100, false), (100, 0, false)];
        assert_eq!(needed(&circle).len(), 4);
    }

    #[test]
    fn area_matches_the_drawn_curves() {
        let shapes = [
            contour(&[(0, 0, false), (0, 100, false), (100, 100, false), (100, 0, false)]),
            contour(&[(0, 0, true), (0, 90, true), (40, 120, false), (80, 80, false), (100, 0, true)]),
        ];
        for shape in shapes {
            let drawn = kurbo::Shape::area(&to_path(std::slice::from_ref(&shape)));
            assert!(shape.area() > 0.0 && (shape.area() + drawn).abs() < 1e-6, "{} {drawn}", shape.area());
            assert!((shape.reversed().area() + shape.area()).abs() < 1e-6);
        }
    }
}
