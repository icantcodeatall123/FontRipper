//! Style measurements of a single letter. Each returns `None` when the letter's shape does not allow it.

use super::median;
use super::shape::{Letter, length};

/// Where stem feet are checked for serifs, relative to cap height. Below the thinnest serif in the catalog.
const SERIF_HEIGHT: f64 = 0.03;

/// Degrees from vertical of the letter's left edge. Positive leans right.
pub fn slant(letter: &impl Letter, height: f64) -> Option<f64> {
    const SAMPLES: usize = 16;
    let mut edges = Vec::with_capacity(SAMPLES);
    for sample in 0..SAMPLES {
        // Stays clear of serifs at both ends.
        let y = height * (0.25 + 0.5 * sample as f64 / (SAMPLES - 1) as f64);
        edges.push((y, letter.rows(y).first()?.0));
    }
    // The median slope ignores rows where a crossbar or a speck of noise moves the edge.
    let pairs = edges.iter().enumerate().flat_map(|(index, a)| edges[index + 1..].iter().map(move |b| (a, b)));
    let slope = median(pairs.map(|(a, b)| (b.1 - a.1) / (b.0 - a.0)).collect())?;
    slope.is_finite().then(|| slope.atan().to_degrees())
}

/// Width of the leftmost stem.
pub fn stem_width(letter: &impl Letter, cap: f64) -> Option<f64> {
    let heights = [0.26, 0.28, 0.3, 0.32, 0.34];
    median(heights.iter().filter_map(|height| letter.rows(height * cap).first().copied()).map(length).collect())
}

/// Thickness of the lowest horizontal stroke, at a fraction of the way across the letter.
pub fn bar_thickness(letter: &impl Letter, across: f64) -> Option<f64> {
    let bounds = letter.bounds()?;
    let column = |nudge: f64| letter.columns(bounds.x0 + bounds.width() * (across + nudge)).first().copied();
    median([-0.04, 0.0, 0.04].into_iter().filter_map(column).map(length).collect())
}

/// Thickness of a round letter's side divided by its thinnest part.
pub fn stroke_contrast(bowl: &impl Letter) -> Option<f64> {
    let bounds = bowl.bounds()?;
    let side = *bowl.rows(bounds.center().y).first()?;
    // Stress can be diagonal, so the thinnest part is not always at the center.
    let column = |across: f64| bowl.columns(bounds.x0 + bounds.width() * across).first().copied();
    let thin = [0.4, 0.45, 0.5, 0.55, 0.6].into_iter().filter_map(column).map(length).reduce(f64::min)?;
    Some(length(side) / thin)
}

/// Corner radius at the foot of the leftmost stem, as a fraction of half the stem's width.
pub fn corner_roundness(letter: &impl Letter, cap: f64) -> Option<f64> {
    let upper = 0.3 * cap;
    let straight = *letter.rows(upper).first()?;
    let stem = length(straight);
    let bottom = letter.columns((straight.0 + straight.1) / 2.0).first()?.0;
    // Just above where the largest possible corner would end.
    let lower = bottom + 0.6 * stem;
    if lower >= upper {
        return None;
    }
    let mut above = *letter.rows(lower).first()?;
    // A bracketed serif widens the stem here far more than the 2% that sans stems in the catalog taper by.
    // Following it down would expect the foot to be wider still, so the straight stem is used instead.
    if length(above) > 1.05 * stem {
        above = straight;
    }

    // Follows both sides of the stem down to the foot. Comparing against a plain rectangle instead would count
    // a slightly tapered or leaning stem as a missing corner.
    let follow = |low: f64, high: f64, y: f64| low + (low - high) * (lower - y) / (upper - lower);
    let left = |y: f64| follow(above.0, straight.0, y);
    let right = |y: f64| follow(above.1, straight.1, y);
    let height = stem / 2.0;
    let (middle, top) = (bottom + height / 2.0, bottom + height);
    let outer = (left(bottom).min(left(top)), right(bottom).max(right(top)));
    let covered = letter.area(outer, (bottom, top)) / ((right(middle) - left(middle)) * height);
    // A corner of radius r removes (1 - pi/4) * r^2, so the missing area grows with the square of the radius.
    Some(((1.0 - covered) / (1.0 - std::f64::consts::FRAC_PI_4)).clamp(0.0, 1.0).sqrt())
}

pub fn has_serif(letter: &impl Letter, cap: f64) -> Option<bool> {
    let stem = *letter.rows(0.3 * cap).first()?;
    let from_center = |run: &(f64, f64)| ((run.0 + run.1) / 2.0 - (stem.0 + stem.1) / 2.0).abs();
    let feet = letter.rows(SERIF_HEIGHT * cap);
    let foot = feet.into_iter().min_by(|a, b| from_center(a).total_cmp(&from_center(b)))?;
    // Slab and bracketed serifs extend a stem foot by well over a quarter of its width.
    Some(length(foot) > 1.25 * length(stem))
}
