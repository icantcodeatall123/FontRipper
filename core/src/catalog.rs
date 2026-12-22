//! The open-licensed base fonts that ship inside the app.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use include_dir::{Dir, include_dir};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::licensing::License;
use crate::measure::StyleMeasurements;

static FONTS: Dir = include_dir!("$CARGO_MANIFEST_DIR/../backend/fontripper/catalog/fonts");
static LICENSES: Dir = include_dir!("$CARGO_MANIFEST_DIR/../backend/fontripper/catalog/licenses");
static ENTRIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../backend/fontripper/catalog/catalog.json")).expect("the catalog is valid")
});

#[derive(Debug, Deserialize)]
pub struct Entry {
    pub id: String,
    pub family: String,
    pub style_class: String,
    pub source_url: String,
    pub license: License,
    pub license_file: String,
    pub copyright: String,
    pub reserved_font_names: Vec<String>,
    pub trademarks: Vec<String>,
    /// Ties the font file to the license that was verified for it.
    pub sha256: String,
    /// Axis values of the regular style. Some fonts default to their lightest one, which would make them look like thin
    /// designs when matching.
    pub measured_at: BTreeMap<String, f64>,
    pub measurements: StyleMeasurements,
    /// Relative to cap height.
    pub letter_widths: BTreeMap<char, f64>,
}

impl Entry {
    pub fn font(&self) -> &'static [u8] {
        embedded(&FONTS, &format!("{}.ttf", self.id))
    }

    pub fn license_text(&self) -> &'static [u8] {
        embedded(&LICENSES, &format!("{}/{}", self.id, self.license_file))
    }
}

fn embedded(files: &'static Dir, path: &str) -> &'static [u8] {
    files.get_file(path).unwrap_or_else(|| panic!("{path} is missing from the app")).contents()
}

pub fn entries() -> &'static [Entry] {
    &ENTRIES
}

pub fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| entry.id == id)
}

pub fn sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect()
}
