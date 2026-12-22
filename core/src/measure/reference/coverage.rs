//! A letter's shape as pixels, measured through the same interface as font outlines.

use kurbo::Rect;

use super::raster::Grid;
use crate::measure::shape::{Letter, Run};

/// Coverage below this is treated as background, so faint noise does not extend a letter's edges.
pub const FAINT: f64 = 0.06;

/// Ink from 0 to 1 per pixel.
#[derive(Clone, Debug)]
pub struct Coverage {
    pub ink: Grid<f64>,
    /// Page x of the crop's left edge.
    left: f64,
    /// Rows from the top of the crop down to the baseline.
    pub baseline: f64,
    bounds: Option<Rect>,
}

impl Coverage {
    pub fn new(ink: Grid<f64>, left: f64, baseline: f64) -> Self {
        let rows: Vec<Run> = (0..ink.height).filter_map(|y| ends(&runs(ink.row(y)))).collect();
        let columns: Vec<Run> = (0..ink.width).filter_map(|x| ends(&runs(&column(&ink, x)))).collect();
        let outermost =
            |lines: &[Run]| lines.iter().copied().reduce(|all, next| (all.0.min(next.0), all.1.max(next.1)));
        let bounds = outermost(&rows)
            .zip(outermost(&columns))
            .map(|(across, down)| Rect::new(left + across.0, baseline - down.1, left + across.1, baseline - down.0));
        Self { ink, left, baseline, bounds }
    }

    /// The same letter with its slant removed.
    pub fn upright(&self, slant_degrees: f64) -> Self {
        // Resampling blurs edges, so it is only worth it when the slant is large enough to matter.
        if slant_degrees.abs() < 0.3 {
            return self.clone();
        }
        let shear = slant_degrees.to_radians().tan();
        let shift = |row: usize| shear * (self.baseline - row as f64 - 0.5);
        let (first, last) = (shift(0), shift(self.ink.height - 1));
        let start = (-first.max(last)).floor() - 1.0;
        let stop = self.ink.width as f64 + (-first.min(last)).ceil() + 1.0;
        let width = (stop - start) as usize;
        let mut cells = Vec::with_capacity(width * self.ink.height);
        for y in 0..self.ink.height {
            let row = self.ink.row(y);
            cells.extend((0..width).map(|x| between(row, start + x as f64 + shift(y))));
        }
        Self::new(Grid { width, height: self.ink.height, cells }, self.left + start, self.baseline)
    }
}

fn between(row: &[f64], x: f64) -> f64 {
    let left = x.floor();
    let value = |x: f64| if x >= 0.0 { row.get(x as usize).copied().unwrap_or(0.0) } else { 0.0 };
    value(left) + (value(left + 1.0) - value(left)) * (x - left)
}

fn ends(runs: &[Run]) -> Option<Run> {
    Some((runs.first()?.0, runs.last()?.1))
}

fn column(ink: &Grid<f64>, x: usize) -> Vec<f64> {
    (0..ink.height).map(|y| ink.at(x, y)).collect()
}

/// Filled intervals along one line of pixels, placed between pixel edges by partial coverage.
fn runs(line: &[f64]) -> Vec<Run> {
    let mut cores: Vec<(usize, usize)> = Vec::new();
    for index in (0..line.len()).filter(|&index| line[index] >= 0.5) {
        match cores.last_mut() {
            Some(core) if core.1 == index => core.1 += 1,
            _ => cores.push((index, index + 1)),
        }
    }
    let halfway = |a: usize, b: usize| (a + b).div_ceil(2);
    let run = |(index, &(start, end)): (usize, &(usize, usize))| {
        let lowest = if index == 0 { 0 } else { halfway(cores[index - 1].1, start) };
        let highest = cores.get(index + 1).map_or(line.len(), |next| halfway(end, next.0));
        let (mut low, mut high) = (start, end);
        while low > lowest && line[low - 1] > FAINT {
            low -= 1;
        }
        while high < highest && line[high] > FAINT {
            high += 1;
        }
        // Ink between the two edge pixels counts as solid, so uneven printing or lighting cannot shorten a run.
        let middle = (start + end) / 2;
        let (left, right) = if end - start >= 3 { (start + 1, end - 1) } else { (middle, middle) };
        (left as f64 - line[low..left].iter().sum::<f64>(), right as f64 + line[right..high].iter().sum::<f64>())
    };
    cores.iter().enumerate().map(run).collect()
}

/// The pixel at a position, if it is inside the picture.
fn pixel(position: f64, count: usize) -> Option<usize> {
    let position = position.floor();
    (position >= 0.0 && position < count as f64).then_some(position as usize)
}

impl Letter for Coverage {
    fn bounds(&self) -> Option<Rect> {
        self.bounds
    }

    fn rows(&self, y: f64) -> Vec<Run> {
        let Some(row) = pixel(self.baseline - y, self.ink.height) else {
            return Vec::new();
        };
        runs(self.ink.row(row)).into_iter().map(|(start, end)| (self.left + start, self.left + end)).collect()
    }

    fn columns(&self, x: f64) -> Vec<Run> {
        let Some(x) = pixel(x - self.left, self.ink.width) else {
            return Vec::new();
        };
        let runs = runs(&column(&self.ink, x)).into_iter().rev();
        runs.map(|(top, bottom)| (self.baseline - bottom, self.baseline - top)).collect()
    }

    fn area(&self, across: Run, up: Run) -> f64 {
        // An extra pixel left, right, and below keeps the partial coverage of edges on the window's border.
        let first = ((across.0 - self.left).floor() - 1.0).max(0.0) as usize;
        let last = (((across.1 - self.left).ceil() + 1.0).max(0.0) as usize).min(self.ink.width);
        let covered = |y: usize| {
            let top = self.baseline - y as f64;
            let share = (top.min(up.1) - (top - 1.0).max(up.0 - 1.0)).clamp(0.0, 1.0);
            share * self.ink.row(y)[first.min(last)..last].iter().sum::<f64>()
        };
        (0..self.ink.height).map(covered).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partly_covered_pixels_place_the_edges() {
        assert_eq!(runs(&[0.0, 0.25, 1.0, 1.0, 1.0, 0.5, 0.0]), [(1.75, 5.5)]);
        assert_eq!(runs(&[0.0, 0.7, 0.0]), [(1.0, 1.7)]);
        // Faint noise does not count, and a gap inside a stroke does not split it.
        assert_eq!(runs(&[0.05, 1.0, 1.0, 0.9, 1.0, 1.0]), [(1.0, 6.0)]);
        assert_eq!(runs(&[1.0, 0.0, 0.0, 1.0]).len(), 2);
    }
}
