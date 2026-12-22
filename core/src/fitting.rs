//! Finds the axis values that bring a variable font closest to a reference's measurements.

use std::collections::BTreeMap;

use rayon::prelude::*;
use serde::Serialize;
use write_fonts::read::{FontRef, TableProvider};

use crate::error::{FontError, optional};
use crate::linear::solve;
use crate::matching::{Difference, compare, gaps};
use crate::measure::style::{ReferenceStyle, round_to};
use crate::measure::{StyleMeasurements, measure_font};

const SAMPLES: usize = 192;
/// How many samples a search starts from, besides the starting design.
const REFINED: usize = 4;
const MAX_STEPS: usize = 30;
/// A smaller step would measure how spacing is rounded to whole units.
const SLOPE_STEP: f64 = 0.02;
/// Pull toward the starting design. Without it, axes that do the same job (such as weight and grade) could trade off
/// against each other and end up at opposite extremes for no visible gain.
const STAY: f64 = 0.1;
/// Standard deviations. An axis that moves every measurement by less than this, over its full range, is left alone.
const NO_EFFECT: f64 = 0.02;
const UNMEASURABLE: f64 = 10.0;
/// No measurement tells monospaced letters apart, and a value between 0 and 1 is neither monospaced nor well spaced.
const HELD: &str = "MONO";

#[derive(Debug, thiserror::Error)]
pub enum CannotFit {
    #[error("This font has no variable axes, so it can't be fitted.")]
    NoAxes,
    #[error("Nothing was measured in the image, so there is nothing to fit to.")]
    NothingMeasured,
    #[error("This font lacks some basic Latin letters, so it can't be fitted.")]
    MissingLetters,
    #[error(transparent)]
    Font(#[from] FontError),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fit {
    /// Only the axes that affect a measured property.
    pub location: BTreeMap<String, f64>,
    pub distance: f64,
    pub start_distance: f64,
    pub differences: Vec<Difference>,
    pub start_differences: Vec<Difference>,
}

struct Axis {
    tag: String,
    low: f64,
    high: f64,
    start: f64,
}

impl Axis {
    fn scaled(&self, value: f64) -> f64 {
        (value - self.low) / (self.high - self.low)
    }

    /// Matches the step size of the sliders in the interface.
    fn rounded(&self, share: f64) -> f64 {
        let range = self.high - self.low;
        let digits = if range <= 2.0 {
            2
        } else if range <= 20.0 {
            1
        } else {
            0
        };
        round_to(self.low + share * range, digits).clamp(self.low, self.high)
    }
}

/// Axis values are scaled to 0-1, so that weight and slant count equally.
struct Problem<'a> {
    font: &'a [u8],
    start: &'a BTreeMap<String, f64>,
    style: &'a ReferenceStyle,
    axes: Vec<Axis>,
    home: Vec<f64>,
    stay: f64,
}

impl Problem<'_> {
    fn measure(&self, point: &[f64]) -> Option<StyleMeasurements> {
        let mut location = self.start.clone();
        for (axis, share) in self.axes.iter().zip(point) {
            location.insert(axis.tag.clone(), axis.low + share * (axis.high - axis.low));
        }
        measure_font(self.font, &location).ok()
    }

    fn gaps(&self, point: &[f64]) -> Option<Vec<f64>> {
        let gaps = gaps(self.style, &self.measure(point)?);
        let weighted: Vec<f64> = gaps.iter().map(|(gap, confidence)| gap * confidence.sqrt()).collect();
        weighted.iter().all(|gap| gap.is_finite()).then_some(weighted)
    }

    fn residuals(&self, point: &[f64]) -> Vec<f64> {
        // Extreme settings can close a counter or remove a crossbar.
        let mut found = self.gaps(point).unwrap_or_else(|| vec![UNMEASURABLE; self.style.known().count()]);
        found.extend(point.iter().zip(&self.home).map(|(share, home)| self.stay * (share - home)));
        found
    }

    fn cost(&self, point: &[f64]) -> f64 {
        self.residuals(point).iter().map(|residual| residual * residual).sum()
    }

    fn drop_idle_axes(&mut self) {
        let reference = self.gaps(&self.home);
        let moves = |index: usize| {
            [0.0, 1.0].iter().any(|&end| {
                let mut point = self.home.clone();
                point[index] = end;
                let Some((moved, reference)) = self.gaps(&point).zip(reference.as_ref()) else {
                    return true;
                };
                moved.iter().zip(reference).any(|(moved, reference)| (moved - reference).abs() > NO_EFFECT)
            })
        };
        let active: Vec<bool> = (0..self.axes.len()).into_par_iter().map(moves).collect();
        let mut keep = active.iter();
        self.axes.retain(|_| keep.next() == Some(&true));
        let mut keep = active.iter();
        self.home.retain(|_| keep.next() == Some(&true));
    }

    /// Damped least squares that stays between 0 and 1.
    fn descend(&self, start: &[f64]) -> Vec<f64> {
        let count = start.len();
        let mut point = start.to_vec();
        let mut residuals = self.residuals(&point);
        let mut cost: f64 = residuals.iter().map(|residual| residual * residual).sum();
        let mut damping = 1e-2;
        for _ in 0..MAX_STEPS {
            let slope = |index: usize| -> Vec<f64> {
                let step = if point[index] + SLOPE_STEP <= 1.0 { SLOPE_STEP } else { -SLOPE_STEP };
                let mut moved = point.clone();
                moved[index] += step;
                self.residuals(&moved).iter().zip(&residuals).map(|(moved, now)| (moved - now) / step).collect()
            };
            let slopes: Vec<Vec<f64>> = (0..count).map(slope).collect();
            let product = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
            let downhill: Vec<f64> = slopes.iter().map(|slope| -product(slope, &residuals)).collect();
            // An axis at its limit that wants to go further must not hold the others back.
            let is_free = |&index: &usize| {
                !(point[index] <= 0.0 && downhill[index] < 0.0 || point[index] >= 1.0 && downhill[index] > 0.0)
            };
            let free: Vec<usize> = (0..count).filter(is_free).collect();

            let mut improved = None;
            while improved.is_none() && damping < 1e6 {
                let row = |&a: &usize| -> Vec<f64> {
                    let entry = |&b: &usize| {
                        let product = product(&slopes[a], &slopes[b]);
                        if a == b { product * (1.0 + damping) + 1e-9 } else { product }
                    };
                    free.iter().map(entry).collect()
                };
                let step = solve(free.iter().map(row).collect(), free.iter().map(|&index| downhill[index]).collect());
                let mut next = point.clone();
                for (index, step) in free.iter().zip(step.unwrap_or_default()) {
                    next[*index] = (next[*index] + step).clamp(0.0, 1.0);
                }
                let found = self.residuals(&next);
                let next_cost: f64 = found.iter().map(|residual| residual * residual).sum();
                if next_cost < cost {
                    improved = Some((next, found, next_cost));
                    damping = (damping / 5.0).max(1e-9);
                } else {
                    damping *= 4.0;
                }
            }
            let Some((next, found, next_cost)) = improved else {
                break;
            };
            let gain = cost - next_cost;
            (point, residuals, cost) = (next, found, next_cost);
            if gain < 1e-5 * cost {
                break;
            }
        }
        point
    }

    /// The nearest setting that the sliders can show.
    fn on_sliders(&self, point: &[f64]) -> Vec<f64> {
        self.axes.iter().zip(point).map(|(axis, &share)| axis.scaled(axis.rounded(share))).collect()
    }

    fn cheapest(&self, candidates: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
        let priced = candidates.into_par_iter().map(|point| (self.cost(&point), point));
        let mut priced: Vec<(f64, Vec<f64>)> = priced.collect();
        // A stable sort keeps the earliest of equal candidates, so the starting design wins ties.
        priced.sort_by(|a, b| a.0.total_cmp(&b.0));
        priced.into_iter().map(|(_, point)| point).collect()
    }
}

/// Points spread evenly through a unit cube of any size, always the same ones.
fn spread_out(axes: usize) -> Vec<Vec<f64>> {
    // The root of x^(axes + 1) = x + 1 generalizes the golden ratio, whose multiples are the most evenly spread.
    let root = (0..64).fold(2.0_f64, |root, _| (1.0 + root).powf(1.0 / (axes as f64 + 1.0)));
    let point = |sample: usize| {
        (1..=axes).map(|axis| (0.5 + sample as f64 * root.powi(-(axis as i32))).fract()).collect::<Vec<f64>>()
    };
    (1..=SAMPLES).map(point).collect()
}

/// `start` holds the axis values that the search begins at and prefers to stay near.
pub fn fit(font: &[u8], start: &BTreeMap<String, f64>, style: &ReferenceStyle) -> Result<Fit, CannotFit> {
    let tables = FontRef::new(font).map_err(FontError::from)?;
    let fvar = optional(tables.fvar())?.ok_or(CannotFit::NoAxes)?;
    let axis = |record: &write_fonts::read::tables::fvar::VariationAxisRecord| Axis {
        tag: record.axis_tag().to_string(),
        low: record.min_value().to_f64(),
        high: record.max_value().to_f64(),
        start: start.get(&record.axis_tag().to_string()).copied().unwrap_or(record.default_value().to_f64()),
    };
    let mut axes: Vec<Axis> = fvar.axes().map_err(FontError::from)?.iter().map(axis).collect();
    axes.retain(|axis| axis.high > axis.low && axis.tag != HELD);
    let confidence: f64 = style.known().map(|(_, _, confidence)| confidence).sum();
    if style.known().next().is_none() {
        return Err(CannotFit::NothingMeasured);
    }
    let home = axes.iter().map(|axis| axis.scaled(axis.start).clamp(0.0, 1.0)).collect();
    let mut problem = Problem { font, start, style, axes, home, stay: STAY * confidence.sqrt() };
    let compared = |problem: &Problem, point: &[f64]| {
        let measured = problem.measure(point)?;
        compare(style, &measured).filter(|(distance, _)| distance.is_finite())
    };
    let (start_distance, start_differences) = compared(&problem, &problem.home).ok_or(CannotFit::MissingLetters)?;
    problem.drop_idle_axes();

    // A local search alone can stop at the wrong end of an axis, so it also starts from the best of many samples.
    let mut starts = problem.cheapest(spread_out(problem.axes.len()));
    starts.truncate(REFINED);
    starts.insert(0, problem.home.clone());
    let found: Vec<Vec<f64>> = starts.par_iter().map(|start| problem.on_sliders(&problem.descend(start))).collect();
    let candidates = [vec![problem.home.clone()], found].concat();
    let mut best = problem.cheapest(candidates).swap_remove(0);
    // Puts an axis back if moving it did not help.
    for index in 0..best.len() {
        let mut restored = best.clone();
        restored[index] = problem.home[index];
        if problem.cost(&restored) <= problem.cost(&best) {
            best = restored;
        }
    }
    let location = problem.axes.iter().zip(&best).map(|(axis, &share)| (axis.tag.clone(), axis.rounded(share)));
    let location = location.collect();
    let (distance, differences) = compared(&problem, &problem.on_sliders(&best)).ok_or(CannotFit::MissingLetters)?;
    Ok(Fit { location, distance, start_distance, differences, start_differences })
}
