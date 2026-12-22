//! Ranks catalog fonts by how close their measurements are to a reference.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Serialize;

use crate::catalog;
use crate::measure::StyleMeasurements;
use crate::measure::style::{Property, ReferenceStyle, Unit, Value, round_to};

const SHOWN: usize = 5;
/// Degrees. Every catalog font starts upright, so there is no spread to take a scale from. Half a typical italic.
const SLANT_SCALE: f64 = 6.0;
/// Counts as much as a measurement two standard deviations apart.
const SERIF_MISMATCH: f64 = 2.0;
const SMALLEST_SCALE: f64 = 0.02;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Difference {
    pub name: Property,
    pub reference: Value,
    pub font: Value,
    /// Standard deviations across the catalog. Positive means that the font has more of it.
    pub difference: f64,
    pub confidence: f64,
    /// How much of the distance comes from this measurement.
    pub share: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Match {
    pub base_id: String,
    pub distance: f64,
    pub differences: Vec<Difference>,
}

/// The font's value in the unit that the reference was measured in.
pub fn font_value(measurements: &StyleMeasurements, property: Property, unit: Option<Unit>) -> Value {
    let is_cap_relative = matches!(
        property,
        Property::AscenderRatio
            | Property::DescenderRatio
            | Property::VerticalStem
            | Property::HorizontalStem
            | Property::AverageWidth
            | Property::Spacing
    );
    match measurements.get(property) {
        Value::Number(value) if is_cap_relative && unit == Some(Unit::XHeight) => {
            Value::Number(value / measurements.x_height_ratio)
        }
        value => value,
    }
}

fn comparable(property: Property, value: f64) -> f64 {
    // Contrast is a ratio, so 1 to 2 is as big a step as 2 to 4.
    if property == Property::Contrast { value.max(f64::MIN_POSITIVE).ln() } else { value }
}

/// How far apart the catalog fonts are, as a standard deviation.
fn scale(property: Property, unit: Option<Unit>) -> f64 {
    type Scales = BTreeMap<Property, f64>;
    static SCALES: LazyLock<[Scales; 2]> = LazyLock::new(|| {
        [Unit::CapHeight, Unit::XHeight]
            .map(|unit| Property::ALL.into_iter().map(|property| (property, catalog_spread(property, unit))).collect())
    });
    let scales = &SCALES[usize::from(unit == Some(Unit::XHeight))];
    if property == Property::SlantDegrees { SLANT_SCALE } else { scales[&property].max(SMALLEST_SCALE) }
}

fn catalog_spread(property: Property, unit: Unit) -> f64 {
    let value = |entry: &catalog::Entry| match font_value(&entry.measurements, property, Some(unit)) {
        Value::Number(value) => Some(comparable(property, value)),
        Value::Flag(_) => None,
    };
    let values: Vec<f64> = catalog::entries().iter().filter_map(value).collect();
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    (values.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / values.len() as f64).sqrt()
}

fn difference(property: Property, reference: Value, font: Value, unit: Option<Unit>) -> f64 {
    match (reference, font) {
        (Value::Flag(reference), Value::Flag(font)) => SERIF_MISMATCH * f64::from(i8::from(font) - i8::from(reference)),
        (Value::Number(reference), Value::Number(font)) => {
            if property == Property::Contrast && reference <= 0.0 {
                return 0.0;
            }
            (comparable(property, font) - comparable(property, reference)) / scale(property, unit)
        }
        _ => 0.0,
    }
}

/// The gap and confidence of everything that was measured in the reference.
pub(crate) fn gaps(style: &ReferenceStyle, measurements: &StyleMeasurements) -> Vec<(f64, f64)> {
    let unit = style.normalized_by;
    let gap = |(property, reference, confidence)| {
        (difference(property, reference, font_value(measurements, property, unit), unit), confidence)
    };
    style.known().map(gap).collect()
}

/// The weighted distance, and what each measurement adds to it, largest first. `None` if nothing was measured.
pub fn compare(style: &ReferenceStyle, measurements: &StyleMeasurements) -> Option<(f64, Vec<Difference>)> {
    let gaps = gaps(style, measurements);
    let total: f64 = gaps.iter().map(|(gap, confidence)| confidence * gap * gap).sum();
    let weights: f64 = gaps.iter().map(|(_, confidence)| confidence).sum();
    let row = |((name, reference, confidence), (gap, _)): ((Property, Value, f64), &(f64, f64))| Difference {
        name,
        reference,
        font: font_value(measurements, name, style.normalized_by).rounded(),
        difference: round_to(*gap, 3),
        confidence,
        share: if total > 0.0 { round_to(confidence * gap * gap / total, 3) } else { 0.0 },
    };
    let mut rows: Vec<Difference> = style.known().zip(&gaps).map(row).collect();
    rows.sort_by(|a, b| b.share.total_cmp(&a.share));
    (weights > 0.0).then(|| ((total / weights).sqrt(), rows))
}

/// The closest catalog fonts, best first.
pub fn rank(style: &ReferenceStyle) -> Vec<Match> {
    let compared = catalog::entries().iter().filter_map(|entry| {
        let (distance, differences) = compare(style, &entry.measurements)?;
        Some(Match { base_id: entry.id.clone(), distance: round_to(distance, 3), differences })
    });
    let mut matches: Vec<Match> = compared.collect();
    matches.sort_by(|a, b| a.distance.total_cmp(&b.distance).then_with(|| a.base_id.cmp(&b.base_id)));
    matches.truncate(SHOWN);
    matches
}
