//! Measures the style of letters: proportions, stroke thickness, slant, and corners.

mod font;
pub(crate) mod letter;
pub mod reference;
mod shape;
pub mod style;

pub use font::{CannotMeasure, StyleMeasurements, measure_font};
pub(crate) use shape::{Drawing, Letter};

/// Averages the two middle values of an even count.
pub(crate) fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len() % 2 == 1 {
        return Some(values[middle]);
    }
    Some((values.get(middle.checked_sub(1)?)? + values[middle]) / 2.0)
}
