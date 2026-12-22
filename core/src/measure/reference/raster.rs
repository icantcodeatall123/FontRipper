//! The few image operations that reading a reference needs.

use rayon::prelude::*;

/// Values in rows from the top down.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid<T> {
    pub width: usize,
    pub height: usize,
    pub cells: Vec<T>,
}

impl<T: Copy> Grid<T> {
    pub fn row(&self, y: usize) -> &[T] {
        &self.cells[y * self.width..(y + 1) * self.width]
    }

    pub fn at(&self, x: usize, y: usize) -> T {
        self.cells[y * self.width + x]
    }

    pub fn map<U>(&self, change: impl Fn(T) -> U) -> Grid<U> {
        let cells = self.cells.iter().map(|&cell| change(cell)).collect();
        Grid { width: self.width, height: self.height, cells }
    }
}

impl Grid<f32> {
    /// The same picture, no larger than `longest` on either side. Every pixel is the average of the area it covers.
    pub fn shrunk(self, longest: usize) -> Self {
        let scale = longest as f64 / self.width.max(self.height) as f64;
        if scale >= 1.0 {
            return self;
        }
        let scaled = |side: usize| ((side as f64 * scale).round() as usize).max(1);
        let (width, height) = (scaled(self.width), scaled(self.height));
        let (columns, rows) = (shares(self.width, width), shares(self.height, height));
        let mut cells = vec![0.0; width * height];
        cells.par_chunks_mut(width).zip(&rows).for_each(|(line, (top, row_weights))| {
            for (offset, down) in row_weights.iter().enumerate() {
                let source = self.row(top + offset);
                for (cell, (left, weights)) in line.iter_mut().zip(&columns) {
                    let covered: f32 = weights.iter().zip(&source[*left..]).map(|(across, value)| across * value).sum();
                    *cell += down * covered;
                }
            }
        });
        Self { width, height, cells }
    }

    /// Rotates counterclockwise onto a page large enough to keep the corners.
    pub fn rotated(&self, degrees: f64) -> Self {
        if degrees == 0.0 {
            return self.clone();
        }
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (across, down) = (self.width as f64, self.height as f64);
        let width = (across * cos.abs() + down * sin.abs()).ceil() as usize;
        let height = (across * sin.abs() + down * cos.abs()).ceil() as usize;
        let mut cells = vec![0.0; width * height];
        cells.par_chunks_mut(width).enumerate().for_each(|(y, line)| {
            let y = y as f64 - (height as f64 - 1.0) / 2.0;
            for (x, cell) in line.iter_mut().enumerate() {
                let x = x as f64 - (width as f64 - 1.0) / 2.0;
                *cell = self.between((across - 1.0) / 2.0 + cos * x - sin * y, (down - 1.0) / 2.0 + sin * x + cos * y);
            }
        });
        Self { width, height, cells }
    }

    /// The value between four pixels. Everything outside the picture is 0.
    fn between(&self, x: f64, y: f64) -> f32 {
        let (left, top) = (x.floor(), y.floor());
        let (right_share, bottom_share) = ((x - left) as f32, (y - top) as f32);
        let value = |x: f64, y: f64| {
            let inside = x >= 0.0 && y >= 0.0 && x < self.width as f64 && y < self.height as f64;
            if inside { self.at(x as usize, y as usize) } else { 0.0 }
        };
        let blend = |a: f32, b: f32, share: f32| a + (b - a) * share;
        let upper = blend(value(left, top), value(left + 1.0, top), right_share);
        let lower = blend(value(left, top + 1.0), value(left + 1.0, top + 1.0), right_share);
        blend(upper, lower, bottom_share)
    }
}

/// For each output pixel, the first input pixel it covers and how much each one from there on contributes.
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let size = from as f64 / to as f64;
    let share = |index: usize| {
        let (start, end) = (index as f64 * size, ((index + 1) as f64 * size).min(from as f64));
        let first = start.floor() as usize;
        let last = (end.ceil() as usize).min(from);
        let covered = |pixel: usize| (end.min(pixel as f64 + 1.0) - start.max(pixel as f64)).max(0.0);
        (first, (first..last).map(|pixel| (covered(pixel) / size) as f32).collect())
    };
    (0..to).map(share).collect()
}

impl Grid<bool> {
    /// Adds every pixel within `reach` of a set one, diagonally too.
    pub fn grown(&self, reach: usize) -> Self {
        let spread = |set: &dyn Fn(usize) -> bool, length: usize| -> Vec<bool> {
            let mut result = vec![false; length];
            for index in (0..length).filter(|&index| set(index)) {
                result[index.saturating_sub(reach)..(index + reach + 1).min(length)].fill(true);
            }
            result
        };
        let mut wide = Vec::with_capacity(self.cells.len());
        for y in 0..self.height {
            wide.extend(spread(&|x| self.at(x, y), self.width));
        }
        let wide = Self { cells: wide, ..*self };
        let mut cells = vec![false; self.cells.len()];
        for x in 0..self.width {
            for (y, set) in spread(&|y| wide.at(x, y), self.height).into_iter().enumerate() {
                cells[y * self.width + x] = set;
            }
        }
        Self { cells, ..*self }
    }

    /// Removes every pixel within `reach` of an unset one. The edge of the picture does not count as unset.
    pub fn shrunk_by(&self, reach: usize) -> Self {
        self.map(|set| !set).grown(reach).map(|set| !set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(width: usize, cells: &[f32]) -> Grid<f32> {
        Grid { width, height: cells.len() / width, cells: cells.to_vec() }
    }

    #[test]
    fn shrinking_averages_the_covered_area() {
        let small = grid(4, &[0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.0]).shrunk(2);
        assert_eq!(small, grid(2, &[0.5, 0.5]));
        let uneven = grid(3, &[0.0, 0.6, 0.9]).shrunk(2);
        assert!((uneven.cells[0] - 0.2).abs() < 1e-6 && (uneven.cells[1] - 0.8).abs() < 1e-6, "{uneven:?}");
    }

    #[test]
    fn a_quarter_turn_moves_every_pixel() {
        let turned = grid(3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).rotated(90.0);
        // Rounding can add an empty row or column, so only the content is compared.
        let rows: Vec<Vec<i32>> =
            (0..turned.height).map(|y| turned.row(y).iter().map(|v| v.round() as i32).collect()).collect();
        let filled: Vec<i32> = rows.concat().into_iter().filter(|&value| value > 0).collect();
        assert_eq!(filled, [3, 6, 2, 5, 1, 4], "{rows:?}");
    }

    #[test]
    fn growing_and_shrinking_are_opposites() {
        let mut dot = Grid { width: 7, height: 7, cells: vec![false; 49] };
        dot.cells[24] = true;
        let grown = dot.grown(2);
        assert_eq!(grown.cells.iter().filter(|&&set| set).count(), 25);
        assert_eq!(grown.shrunk_by(2), dot);
        let full = Grid { width: 7, height: 7, cells: vec![true; 49] };
        assert_eq!(full.shrunk_by(2), full);
    }
}
