//! Turns a reference image into ink coverage and separate marks. Nothing here is written to disk.

use std::collections::BTreeMap;
use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader};
use rayon::prelude::*;

use super::ReferenceError;
use super::raster::Grid;
use crate::linear::solve;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = b"\xff\xd8\xff";
const MAX_BYTES: usize = 20 * 1024 * 1024;
const MAX_PIXELS: u64 = 50_000_000;
const MIN_SIDE: u32 = 8;
/// Larger images are reduced. Letters are still far taller than the 200 px that accurate measurement needs.
const MAX_SIDE: usize = 3000;
/// Matching letters to marks takes time in proportion to both. A photo of a page can hold thousands of specks.
pub const MAX_MARKS: usize = 600;

const NO_TEXT: ReferenceError = ReferenceError::Unreadable("No text was found in this image.");

/// One connected area of ink. Coordinates are page pixels, with y pointing down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub id: u32,
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Mark {
    pub fn width(&self) -> usize {
        self.x1 - self.x0
    }

    pub fn height(&self) -> usize {
        self.y1 - self.y0
    }
}

pub struct Page {
    pub ink: Grid<f32>,
    /// The mark that each pixel belongs to. 0 is the background.
    pub labels: Grid<u32>,
    pub marks: BTreeMap<u32, Mark>,
    /// Standard deviation of the background, relative to the contrast between background and ink.
    pub noise: f64,
}

/// Brightness from 0 to 1.
pub fn decode(data: &[u8]) -> Result<Grid<f32>, ReferenceError> {
    if data.len() > MAX_BYTES {
        return Err(ReferenceError::Unreadable("The image is larger than 20 MB."));
    }
    let format = match data {
        _ if data.starts_with(PNG) => ImageFormat::Png,
        _ if data.starts_with(JPEG) => ImageFormat::Jpeg,
        _ => return Err(ReferenceError::Unreadable("Choose a PNG or JPG image.")),
    };
    let unusable = ReferenceError::Unreadable("This image is damaged, too small, or larger than 50 megapixels.");
    let mut decoder = ImageReader::with_format(Cursor::new(data), format).into_decoder().map_err(|_| unusable)?;
    let (width, height) = decoder.dimensions();
    if width.min(height) < MIN_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(unusable);
    }
    // Phones store photos sideways with a note on how to turn them.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| unusable)?;
    image.apply_orientation(orientation);
    Ok(brightness(&image).shrunk(MAX_SIDE))
}

fn brightness(image: &DynamicImage) -> Grid<f32> {
    let mut opacity = Vec::new();
    let mut cells = Vec::with_capacity(image.width() as usize * image.height() as usize);
    let (mut opaque, mut total) = (0_u64, 0.0);
    for (_, _, image::Rgba([red, green, blue, alpha])) in image.pixels() {
        let [red, green, blue, alpha] = [red, green, blue, alpha].map(|value| f32::from(value) / 255.0);
        let gray = 0.299 * red + 0.587 * green + 0.114 * blue;
        cells.push(gray);
        if image.color().has_alpha() {
            opacity.push(alpha);
            if alpha > 0.5 {
                opaque += 1;
                total += f64::from(gray);
            }
        }
    }
    // Light artwork on a transparent page would vanish on white.
    let paper = if total > 0.5 * opaque as f64 { 0.0 } else { 1.0 };
    for (gray, alpha) in cells.iter_mut().zip(&opacity) {
        *gray = *gray * alpha + paper * (1.0 - alpha);
    }
    Grid { width: image.width() as usize, height: image.height() as usize, cells }
}

/// The brightness that best separates two groups of pixels, by Otsu's method.
fn threshold(values: &Grid<f32>) -> f32 {
    let mut counts = [0_u64; 256];
    for value in &values.cells {
        counts[(value * 255.0).clamp(0.0, 255.0) as usize] += 1;
    }
    let total: u64 = counts.iter().sum();
    let sum: u64 = counts.iter().zip(0..).map(|(count, level)| count * level).sum();
    let (mut below, mut sum_below) = (0, 0);
    let mut best = (0.0, 0, 0);
    for (level, count) in counts.iter().enumerate() {
        below += count;
        sum_below += count * level as u64;
        if below == 0 || below == total {
            continue;
        }
        let (darker, lighter) = (below as f64, (total - below) as f64);
        let gap = sum_below as f64 / darker - (sum - sum_below) as f64 / lighter;
        let separation = darker * lighter * gap * gap;
        if separation > best.0 {
            best = (separation, level, level);
        } else if separation == best.0 {
            best.2 = level;
        }
    }
    // Every level in an empty gap between the groups separates them equally well. The first would call pure black
    // light, and so find no text in an image without any gray.
    ((best.1 + best.2) as f32 / 2.0 + 1.0) / 255.0
}

fn median(mut values: Vec<f32>) -> f64 {
    let middle = values.len() / 2;
    let is_even = values.len().is_multiple_of(2);
    let (below, &mut upper, _) = values.select_nth_unstable_by(middle, f32::total_cmp);
    let lower = if is_even { below.iter().copied().fold(f32::MIN, f32::max) } else { upper };
    (f64::from(lower) + f64::from(upper)) / 2.0
}

fn chosen(values: &Grid<f32>, mask: &Grid<bool>) -> Vec<f32> {
    values.cells.iter().zip(&mask.cells).filter(|(_, keep)| **keep).map(|(value, _)| *value).collect()
}

/// Removes slow lighting changes by fitting a quadratic surface to the background.
fn even_out(gray: Grid<f32>, background: &Grid<bool>) -> Grid<f32> {
    let (width, height) = (gray.width as f64, gray.height as f64);
    let terms = |x: usize, y: usize| {
        let (u, v) = (x as f64 / width - 0.5, y as f64 / height - 0.5);
        [1.0, u, v, u * v, u * u, v * v]
    };
    let step = (gray.width.max(gray.height) / 200).max(1);
    let (mut matrix, mut values, mut count) = (vec![vec![0.0; 6]; 6], vec![0.0; 6], 0);
    for y in (0..gray.height).step_by(step) {
        for x in (0..gray.width).step_by(step).filter(|&x| background.at(x, y)) {
            let terms = terms(x, y);
            for (row, a) in terms.iter().enumerate() {
                for (column, b) in terms.iter().enumerate() {
                    matrix[row][column] += a * b;
                }
                values[row] += a * f64::from(gray.at(x, y));
            }
            count += 1;
        }
    }
    let Some(fit) = (count >= 50).then(|| solve(matrix, values)).flatten() else {
        return gray;
    };
    let light = |index: usize| -> f32 {
        let terms = terms(index % gray.width, index / gray.width);
        terms.iter().zip(&fit).map(|(term, factor)| term * factor).sum::<f64>() as f32
    };
    let surface: Vec<f32> = (0..gray.cells.len()).into_par_iter().map(light).collect();
    let darkest = surface.iter().copied().fold(f32::MAX, f32::min);
    let level = median(surface.clone()) as f32;
    let even = |(value, light): (&f32, f32)| {
        // Light falls on paper and ink alike, so dividing restores both. On a dark page that would amplify noise.
        if darkest > 0.2 { value * (level / light) } else { value - (light - level) }
    };
    Grid { cells: gray.cells.iter().zip(surface).map(even).collect(), ..gray }
}

/// Ink coverage from 0 to 1, and the background noise.
pub fn to_ink(gray: Grid<f32>) -> Result<(Grid<f32>, f64), ReferenceError> {
    let (last_row, last_column) = (gray.height - 1, gray.width - 1);
    let sides = (0..gray.height).flat_map(|y| [gray.at(0, y), gray.at(last_column, y)]);
    let border = [gray.row(0), gray.row(last_row)].concat().into_iter().chain(sides).collect();
    let split = threshold(&gray);
    // Letters rarely cover most of the border, so its brightness tells which side is the page.
    let is_inverted = median(border) < f64::from(split);
    let background = gray.map(|value| if is_inverted { value < split } else { value > split });
    // Skips the blurred edge pixels, which would pull the surface toward the ink.
    let background = background.shrunk_by(2);
    let mut gray = even_out(gray, &background);
    if is_inverted {
        gray = gray.map(|value| 1.0 - value);
    }
    let split = threshold(&gray);
    let dark = gray.map(|value| value < split);
    let light = chosen(&gray, &background);
    if light.is_empty() || !dark.cells.contains(&true) {
        return Err(NO_TEXT);
    }
    let core = Some(chosen(&gray, &dark.shrunk_by(1))).filter(|core| !core.is_empty());
    let mean = light.iter().map(|&value| f64::from(value)).sum::<f64>() / light.len() as f64;
    let variance = light.iter().map(|&value| (f64::from(value) - mean).powi(2)).sum::<f64>() / light.len() as f64;
    let paper = median(light);
    let contrast = paper - median(core.unwrap_or_else(|| chosen(&gray, &dark)));
    if contrast < 0.1 {
        return Err(ReferenceError::Unreadable(
            "The text and background are too similar. Use an image with more contrast.",
        ));
    }
    let noise = variance.sqrt() / contrast;
    // A small margin at each end absorbs noise, so that paper reads as exactly 0 and ink as exactly 1.
    let margin = (noise * 2.0).min(0.1);
    let ink = |value: f32| (((paper - f64::from(value)) / contrast - margin) / (1.0 - 2.0 * margin)).clamp(0.0, 1.0);
    Ok((gray.map(|value| ink(value) as f32), noise))
}

/// The angle that lines the text up with the page, to the nearest half degree.
pub fn coarse_skew(ink: &Grid<f32>) -> f64 {
    let small = ink.clone().shrunk(600);
    let sharpness = |degrees: f64| -> f64 {
        // Level text makes the ink per row change abruptly at baselines and x-heights.
        let turned = small.rotated(degrees);
        let rows: Vec<f64> =
            (0..turned.height).map(|y| turned.row(y).iter().map(|&value| f64::from(value)).sum()).collect();
        rows.windows(2).map(|pair| (pair[1] - pair[0]).powi(2)).sum()
    };
    let scores: Vec<(f64, f64)> =
        (-30..=30).into_par_iter().map(|half| f64::from(half) / 2.0).map(|angle| (sharpness(angle), angle)).collect();
    let better = |a: &&(f64, f64), b: &&(f64, f64)| a.0.total_cmp(&b.0).then(b.1.abs().total_cmp(&a.1.abs()));
    let level = scores[30].0;
    match scores.iter().max_by(better) {
        // Short words can score slightly better when tilted, so a small gain is not evidence of skew.
        Some(&(score, angle)) if score > 1.15 * level => angle,
        _ => 0.0,
    }
}

pub fn find_marks(ink: Grid<f32>, noise: f64) -> Result<Page, ReferenceError> {
    let (labels, found) = connected(&ink);
    let largest = found.iter().map(|(mark, _)| mark.height()).max().unwrap_or(0);
    // A speck is far smaller than any dot or accent in the same text.
    let smallest_area = (0.04 * largest as f64).powi(2).max(4.0);
    let kept = found.into_iter().filter(|&(_, area)| area as f64 >= smallest_area);
    let marks: BTreeMap<u32, Mark> = kept.map(|(mark, _)| (mark.id, mark)).collect();
    if marks.is_empty() {
        return Err(NO_TEXT);
    }
    if marks.len() > MAX_MARKS {
        return Err(ReferenceError::Unreadable("This image has too much detail. Crop it to a few words of text."));
    }
    Ok(Page { ink, labels, marks, noise })
}

/// Numbers the areas of ink in reading order of their first pixel, and returns the size of each.
fn connected(ink: &Grid<f32>) -> (Grid<u32>, Vec<(Mark, usize)>) {
    let mut labels = ink.map(|_| 0_u32);
    let mut found = Vec::new();
    let mut pending = Vec::new();
    for start in 0..ink.cells.len() {
        if ink.cells[start] < 0.5 || labels.cells[start] != 0 {
            continue;
        }
        let id = found.len() as u32 + 1;
        let mut mark = Mark { id, x0: usize::MAX, y0: usize::MAX, x1: 0, y1: 0 };
        let mut area = 0;
        labels.cells[start] = id;
        pending.push(start);
        while let Some(index) = pending.pop() {
            let (x, y) = (index % ink.width, index / ink.width);
            (mark.x0, mark.y0) = (mark.x0.min(x), mark.y0.min(y));
            (mark.x1, mark.y1) = (mark.x1.max(x + 1), mark.y1.max(y + 1));
            area += 1;
            for y in y.saturating_sub(1)..(y + 2).min(ink.height) {
                for x in x.saturating_sub(1)..(x + 2).min(ink.width) {
                    let next = y * ink.width + x;
                    if ink.cells[next] >= 0.5 && labels.cells[next] == 0 {
                        labels.cells[next] = id;
                        pending.push(next);
                    }
                }
            }
        }
        found.push((mark, area));
    }
    (labels, found)
}
