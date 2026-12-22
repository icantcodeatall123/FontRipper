//! One interface over a letter's shape, whether it comes from font outlines or from pixels.
//!
//! Measuring both through the same interface keeps the definitions identical, so a font and an image of that font give
//! the same numbers.

use kurbo::{BezPath, ParamCurve, PathEl, PathSeg, Point, Rect};

/// Chords per curve. This many keep the error under 0.1% of a quarter circle's radius.
const STEPS: usize = 24;

/// A filled interval along a line across the letter.
pub type Run = (f64, f64);

pub fn length(run: Run) -> f64 {
    run.1 - run.0
}

/// Heights are measured up from the baseline.
pub trait Letter {
    fn bounds(&self) -> Option<Rect>;

    /// Filled intervals from left to right at a height.
    fn rows(&self, y: f64) -> Vec<Run>;

    /// Filled intervals from the bottom up at a distance across.
    fn columns(&self, x: f64) -> Vec<Run>;

    /// Filled area inside a rectangle whose left, right, and bottom sides lie on the letter's edges.
    fn area(&self, across: Run, up: Run) -> f64;
}

/// A letter's outline as straight lines, which makes it simple to cut across.
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    contours: Vec<Vec<Point>>,
}

impl Drawing {
    pub fn new(path: &BezPath) -> Self {
        let mut contours: Vec<Vec<Point>> = Vec::new();
        for subpath in path.subpaths() {
            let mut points = Vec::new();
            for segment in kurbo::segments(subpath.iter().copied()) {
                match segment {
                    PathSeg::Line(line) => points.push(line.p1),
                    curve => points.extend((1..=STEPS).map(|step| curve.eval(step as f64 / STEPS as f64))),
                }
            }
            if let (true, Some(PathEl::MoveTo(start))) = (points.is_empty(), subpath.first()) {
                points.push(*start);
            }
            contours.push(points);
        }
        Self { contours }
    }

    pub fn map(&self, place: impl Fn(Point) -> Point) -> Self {
        let contours = self.contours.iter().map(|contour| contour.iter().map(|&point| place(point)).collect());
        Self { contours: contours.collect() }
    }

    /// The same letter with its slant removed.
    pub fn upright(&self, slant_degrees: f64) -> Self {
        let shear = slant_degrees.to_radians().tan();
        self.map(|point| Point::new(point.x - point.y * shear, point.y))
    }
}

impl Letter for Drawing {
    fn bounds(&self) -> Option<Rect> {
        let mut points = self.contours.iter().flatten();
        let first = *points.next()?;
        Some(points.fold(Rect::from_points(first, first), |bounds, &point| bounds.union_pt(point)))
    }

    fn rows(&self, y: f64) -> Vec<Run> {
        let mut crossings: Vec<(f64, i32)> = Vec::new();
        for contour in &self.contours {
            for (a, b) in contour.iter().zip(contour.iter().cycle().skip(1)) {
                if (a.y <= y) != (b.y <= y) {
                    crossings.push((a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y), if b.y > a.y { 1 } else { -1 }));
                }
            }
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

        // Counting directions keeps the overlapping pieces of variable fonts filled.
        let (mut runs, mut winding, mut start) = (Vec::new(), 0, 0.0);
        for (x, direction) in crossings {
            if winding == 0 {
                start = x;
            }
            winding += direction;
            if winding == 0 && x > start {
                runs.push((start, x));
            }
        }
        runs
    }

    fn columns(&self, x: f64) -> Vec<Run> {
        self.map(|point| Point::new(point.y, point.x)).rows(x)
    }

    fn area(&self, across: Run, up: Run) -> f64 {
        const SAMPLES: usize = 32;
        let step = length(up) / SAMPLES as f64;
        let covered = |sample: usize| -> f64 {
            let runs = self.rows(up.0 + (sample as f64 + 0.5) * step);
            runs.iter().map(|run| (run.1.min(across.1) - run.0.max(across.0)).max(0.0)).sum()
        };
        step * (0..SAMPLES).map(covered).sum::<f64>()
    }
}
