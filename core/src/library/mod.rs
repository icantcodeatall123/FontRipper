//! What the app keeps on the PC: fonts that the user added, and saved projects.

mod fonts;
mod projects;

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;

pub use fonts::{FontStore, MAX_FONT_BYTES, MAX_LICENSE_BYTES, Statement};
pub use projects::{Project, ProjectDraft, ProjectStore};

use crate::licensing::Refusal;

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("{0}")]
    Invalid(String),
    #[error("That project no longer exists.")]
    NoSuchProject,
    #[error("FontRipper can't use its folder on this PC ({path}): {reason}")]
    Disk { path: PathBuf, reason: std::io::Error },
}

pub type Result<T> = std::result::Result<T, LibraryError>;

/// One unusable file must not hide the others, and must not disappear without a word either.
#[derive(Debug, Serialize)]
pub struct Listing<T> {
    pub items: Vec<T>,
    pub problems: Vec<String>,
}

fn disk(path: &Path) -> impl Fn(std::io::Error) -> LibraryError {
    move |reason| LibraryError::Disk { path: path.to_owned(), reason }
}

fn create_folder(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).map_err(disk(path))
}

/// Replaces the file in one step, so a crash or a full disk leaves the previous version intact.
fn write(path: &Path, data: &[u8]) -> Result<()> {
    let save = || {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        file.write_all(data)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    save().map_err(disk(path))
}

fn json_files(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for file in std::fs::read_dir(folder).map_err(disk(folder))? {
        let path = file.map_err(disk(folder))?.path();
        if path.extension() == Some(OsStr::new("json")) {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

fn now() -> String {
    jiff::Timestamp::now().to_string()
}
