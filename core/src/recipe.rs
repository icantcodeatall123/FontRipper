//! The ordered, non-destructive list of edits that turns a base font into the output.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::catalog::sha256;

const SCHEMA_VERSION: u32 = 1;
const MAX_STEPS: usize = 20;
const MAX_FAMILY_LENGTH: usize = 40;
const MAX_STYLE_LENGTH: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidRecipe(String);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    #[serde(default = "schema_version")]
    pub schema_version: u32,
    pub base: BaseRef,
    #[serde(default)]
    pub steps: Vec<Step>,
    pub output: OutputName,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseRef {
    pub id: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    SetAxes {
        location: BTreeMap<String, f64>,
    },
    /// Percent change in the thickness of vertical and horizontal strokes.
    Weight {
        percent: f64,
    },
    /// Letter widths as a percentage of the base font's. Stems keep their thickness.
    Width {
        percent: f64,
    },
    /// Percent by which horizontal strokes get thinner. Negative values make them thicker.
    Contrast {
        percent: f64,
    },
    /// Height of lowercase letters as a percentage of the base font's. Ascenders stay where they are.
    XHeight {
        percent: f64,
    },
    /// Degrees, with the sign convention of the "slnt" axis: negative leans right.
    Slant {
        degrees: f64,
    },
    /// Percent of the roundest possible: 100 makes the end of a main stem a half circle.
    Round {
        #[serde(default)]
        corners: f64,
        #[serde(default)]
        terminals: f64,
    },
    /// Space added to every letter, in thousandths of an em.
    Tracking {
        amount: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputName {
    pub family: String,
    #[serde(default = "regular")]
    pub style: String,
    #[serde(default = "first_version")]
    pub version: String,
}

fn schema_version() -> u32 {
    SCHEMA_VERSION
}

fn regular() -> String {
    "Regular".into()
}

fn first_version() -> String {
    "1.000".into()
}

impl Step {
    fn limits(&self) -> Vec<(&'static str, f64, RangeInclusive<f64>)> {
        match *self {
            // Axis limits depend on the font, and the message for them names the axis.
            Self::SetAxes { .. } => vec![],
            Self::Weight { percent } => vec![("Weight", percent, -40.0..=60.0)],
            Self::Width { percent } => vec![("Width", percent, 75.0..=130.0)],
            Self::Contrast { percent } => vec![("Contrast", percent, -60.0..=60.0)],
            Self::XHeight { percent } => vec![("X-height", percent, 85.0..=115.0)],
            Self::Slant { degrees } => vec![("Slant", degrees, -20.0..=10.0)],
            Self::Round { corners, terminals } => {
                vec![("Corner rounding", corners, 0.0..=100.0), ("Stroke end rounding", terminals, 0.0..=100.0)]
            }
            Self::Tracking { amount } => vec![("Tracking", amount, -100.0..=200.0)],
        }
    }

    /// The same as `op` in JSON.
    pub fn name(&self) -> &'static str {
        match self {
            Self::SetAxes { .. } => "set_axes",
            Self::Weight { .. } => "weight",
            Self::Width { .. } => "width",
            Self::Contrast { .. } => "contrast",
            Self::XHeight { .. } => "x_height",
            Self::Slant { .. } => "slant",
            Self::Round { .. } => "round",
            Self::Tracking { .. } => "tracking",
        }
    }

    pub fn edits_outlines(&self) -> bool {
        !matches!(self, Self::SetAxes { .. })
    }
}

impl Recipe {
    pub fn from_json(json: &str) -> Result<Self, InvalidRecipe> {
        let recipe: Self = serde_json::from_str(json).map_err(|error| InvalidRecipe(error.to_string()))?;
        recipe.validate()?;
        Ok(recipe)
    }

    pub fn validate(&self) -> Result<(), InvalidRecipe> {
        let invalid = |message: String| Err(InvalidRecipe(message));
        if self.schema_version != SCHEMA_VERSION {
            return invalid("This recipe was made by a different version of FontRipper.".into());
        }
        if self.steps.len() > MAX_STEPS {
            return invalid(format!("A recipe can have at most {MAX_STEPS} steps."));
        }
        for (name, value, range) in self.steps.iter().flat_map(Step::limits) {
            // NaN is in no range.
            if !range.contains(&value) {
                return invalid(format!("{name} must be between {} and {}.", range.start(), range.end()));
            }
        }
        // Outlines are edited after the variable font becomes static, when no axes are left to set.
        if self.steps.iter().skip_while(|step| !step.edits_outlines()).any(|step| !step.edits_outlines()) {
            return invalid("Axis settings must come before outline edits.".into());
        }
        let OutputName { family, style, version } = &self.output;
        if family.chars().count() > MAX_FAMILY_LENGTH || style.chars().count() > MAX_STYLE_LENGTH {
            return invalid(format!(
                "The family name can have at most {MAX_FAMILY_LENGTH} characters, and the style at most \
                 {MAX_STYLE_LENGTH}."
            ));
        }
        let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
        let numbered = |(major, minor): (&str, &str)| {
            digits(major) && digits(minor) && (1..=3).contains(&major.len()) && minor.len() == 3
        };
        if !version.split_once('.').is_some_and(numbered) {
            return invalid("The version must look like 1.000.".into());
        }
        Ok(())
    }

    /// The final axis values. Later steps override earlier ones.
    pub fn location(&self) -> BTreeMap<String, f64> {
        let mut merged = BTreeMap::new();
        for step in &self.steps {
            if let Step::SetAxes { location } = step {
                merged.extend(location.iter().map(|(tag, value)| (tag.clone(), *value)));
            }
        }
        merged
    }

    pub fn to_json(&self) -> Result<String, InvalidRecipe> {
        let json = serde_json::to_string_pretty(self).map_err(|error| InvalidRecipe(error.to_string()))?;
        Ok(json + "\n")
    }

    /// Identifies the recipe inside the exported font.
    pub fn digest(&self) -> Result<String, InvalidRecipe> {
        let json = serde_json::to_vec(self).map_err(|error| InvalidRecipe(error.to_string()))?;
        Ok(sha256(&json))
    }
}
