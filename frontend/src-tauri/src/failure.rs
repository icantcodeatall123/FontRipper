use fontripper_core::editing::EditError;
use fontripper_core::error::FontError;
use fontripper_core::export::ExportError;
use fontripper_core::fitting::CannotFit;
use fontripper_core::library::LibraryError;
use fontripper_core::licensing::Refusal;
use fontripper_core::measure::reference::ReferenceError;
use fontripper_core::measure::style::InvalidStyle;
use fontripper_core::recipe::InvalidRecipe;
use serde::Serialize;

/// An error as the interface receives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// Lets the interface offer the right next step after a font is refused.
    pub code: &'static str,
    pub message: String,
}

impl Failure {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Self::new(refusal.code, refusal.message)
    }
}

impl From<LibraryError> for Failure {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::Refused(refusal) => refusal.into(),
            other => Self::new("library", other.to_string()),
        }
    }
}

macro_rules! failure {
    ($($error:ty => $code:literal),* $(,)?) => {
        $(impl From<$error> for Failure {
            fn from(error: $error) -> Self {
                Self::new($code, error.to_string())
            }
        })*
    };
}

failure! {
    CannotFit => "cannot_fit",
    EditError => "cannot_edit",
    ExportError => "cannot_export",
    FontError => "font",
    InvalidRecipe => "invalid_recipe",
    InvalidStyle => "invalid_reference",
    ReferenceError => "unusable_reference",
}
