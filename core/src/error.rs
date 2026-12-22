//! What can go wrong while reading, changing, or writing a font.

use write_fonts::BuilderError;
use write_fonts::read::ReadError;
use write_fonts::types::Tag;

#[derive(Debug, thiserror::Error)]
pub enum FontError {
    #[error("The base font has no \"{0}\" axis.")]
    UnknownAxis(String),
    #[error("\"{tag}\" must be between {low} and {high}.")]
    OutOfRange { tag: Tag, low: f64, high: f64 },
    #[error("This font varies its \"{0}\" table, which FontRipper cannot edit.")]
    Unsupported(Tag),
    #[error("The font file is damaged: {0}")]
    Damaged(#[from] ReadError),
    #[error("The static font could not be written: {0}")]
    Unwritable(String),
}

impl From<BuilderError> for FontError {
    fn from(error: BuilderError) -> Self {
        Self::Unwritable(error.to_string())
    }
}

impl From<write_fonts::error::Error> for FontError {
    fn from(error: write_fonts::error::Error) -> Self {
        Self::Unwritable(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, FontError>;

/// Separates a table the font never had from one that cannot be read. Treating a damaged table as absent would drop
/// kerning or axes without a word.
pub fn optional<T>(table: std::result::Result<T, ReadError>) -> Result<Option<T>> {
    match table {
        Ok(table) => Ok(Some(table)),
        Err(ReadError::TableIsMissing(_)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Python's `math.floor(x + 0.5)`, which the font formats use. `f64::round` differs on negative halves.
pub fn ot_round(value: f64) -> f64 {
    (value + 0.5).floor()
}
