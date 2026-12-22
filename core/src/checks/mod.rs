//! Finds problems in an edited font before it can be exported.

mod explanations;
mod outlines;
mod spector;

use serde::Serialize;

pub(crate) use outlines::check_outlines;
pub(crate) use spector::check_with_fontspector;

/// Where findings from this app's own checks come from.
pub(crate) const FONTRIPPER: &str = "FontRipper";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Blocks the export.
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub source: &'static str,
    /// The unmodified base font has the same problem.
    pub in_base: bool,
}

impl Finding {
    pub(crate) fn new(severity: Severity, title: &str, detail: impl Into<String>, source: &'static str) -> Self {
        Self { severity, title: title.into(), detail: detail.into(), source, in_base: false }
    }

    pub(crate) fn inherited(self) -> Self {
        Self { severity: Severity::Warning, in_base: true, ..self }
    }
}
