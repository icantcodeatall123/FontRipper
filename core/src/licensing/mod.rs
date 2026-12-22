//! Decides which fonts may be modified, and which names the result may have.

mod gate;
mod notices;
mod reserved;

pub use gate::{Approval, Attestation, Basis, evaluate};
pub use notices::{License, declared_license, license_of_file, reserved_font_names, trademark_names};
pub use reserved::check_export_name;

/// A refusal that the interface shows to the user. The code lets it offer the right next step.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
}

impl Refusal {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}
