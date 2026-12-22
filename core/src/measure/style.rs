//! The aggregate numbers that describe a style. This is all that is kept of a reference image.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::StyleMeasurements;

const LONGEST_REASON: usize = 200;

/// In the order that the interface lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    XHeightRatio,
    AscenderRatio,
    DescenderRatio,
    VerticalStem,
    HorizontalStem,
    Contrast,
    AverageWidth,
    SlantDegrees,
    Spacing,
    CornerRoundness,
    HasSerifs,
}

impl Property {
    pub const ALL: [Self; 11] = [
        Self::XHeightRatio,
        Self::AscenderRatio,
        Self::DescenderRatio,
        Self::VerticalStem,
        Self::HorizontalStem,
        Self::Contrast,
        Self::AverageWidth,
        Self::SlantDegrees,
        Self::Spacing,
        Self::CornerRoundness,
        Self::HasSerifs,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Flag(bool),
    Number(f64),
}

impl Value {
    pub fn rounded(self) -> Self {
        match self {
            Self::Number(value) => Self::Number(round_to(value, 4)),
            flag => flag,
        }
    }
}

pub fn round_to(value: f64, digits: i32) -> f64 {
    let scale = 10_f64.powi(digits);
    (value * scale).round() / scale
}

impl StyleMeasurements {
    pub fn get(&self, property: Property) -> Value {
        Value::Number(match property {
            Property::XHeightRatio => self.x_height_ratio,
            Property::AscenderRatio => self.ascender_ratio,
            Property::DescenderRatio => self.descender_ratio,
            Property::VerticalStem => self.vertical_stem,
            Property::HorizontalStem => self.horizontal_stem,
            Property::Contrast => self.contrast,
            Property::AverageWidth => self.average_width,
            Property::SlantDegrees => self.slant_degrees,
            Property::Spacing => self.spacing,
            Property::CornerRoundness => self.corner_roundness,
            Property::HasSerifs => return Value::Flag(self.has_serifs),
        })
    }
}

/// The height that the other measurements are divided by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    CapHeight,
    XHeight,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measured {
    pub value: Option<Value>,
    /// From 0 to 1.
    pub confidence: f64,
    /// Which letters the text would need for this measurement.
    #[serde(default)]
    pub missing: Option<String>,
}

impl Measured {
    pub fn new(value: Value, confidence: f64) -> Self {
        Self { value: Some(value), confidence, missing: None }
    }

    pub fn missing(needs: &str) -> Self {
        Self { value: None, confidence: 0.0, missing: Some(needs.into()) }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceStyle {
    pub normalized_by: Option<Unit>,
    pub measurements: BTreeMap<Property, Measured>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidStyle(String);

impl ReferenceStyle {
    pub fn from_json(json: &str) -> Result<Self, InvalidStyle> {
        let style: Self = serde_json::from_str(json).map_err(|error| InvalidStyle(error.to_string()))?;
        style.validate()?;
        Ok(style)
    }

    pub fn validate(&self) -> Result<(), InvalidStyle> {
        if !Property::ALL.iter().all(|property| self.measurements.contains_key(property)) {
            return Err(InvalidStyle("A reference must list every measurement.".into()));
        }
        let is_valid = |(property, measured): (&Property, &Measured)| {
            let suits = match measured.value {
                None => true,
                Some(Value::Flag(_)) => *property == Property::HasSerifs,
                Some(Value::Number(value)) => *property != Property::HasSerifs && value.is_finite(),
            };
            let reason = measured.missing.as_ref().map_or(0, |reason| reason.chars().count());
            suits && (0.0..=1.0).contains(&measured.confidence) && reason <= LONGEST_REASON
        };
        let valid = self.measurements.iter().all(is_valid);
        valid.then_some(()).ok_or_else(|| InvalidStyle("A reference measurement is out of range.".into()))
    }

    /// Everything that was measured, with its confidence.
    pub fn known(&self) -> impl Iterator<Item = (Property, Value, f64)> {
        let known =
            |(&property, measured): (&Property, &Measured)| Some((property, measured.value?, measured.confidence));
        self.measurements.iter().filter_map(known).filter(|&(_, _, confidence)| confidence > 0.0)
    }
}
