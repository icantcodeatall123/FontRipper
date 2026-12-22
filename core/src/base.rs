//! An approved base font together with the license terms that follow it into the export.

use std::borrow::Cow;
use std::collections::BTreeMap;

use write_fonts::read::{FontRef, TableProvider};

use crate::catalog::{self, Entry};
use crate::error::{Result as FontResult, optional};
use crate::licensing::{Approval, Basis, License, Refusal, license_of_file, reserved_font_names, trademark_names};
use crate::names::{COPYRIGHT, LICENSE, LICENSE_URL, Names, TRADEMARK};

const OFL: &str = include_str!("../../backend/fontripper/licensing/texts/OFL-1.1.txt");
const APACHE: &str = include_str!("../../backend/fontripper/licensing/texts/Apache-2.0.txt");

#[derive(Debug, Clone)]
pub struct Base {
    pub id: String,
    pub family: String,
    pub sha256: String,
    pub data: Cow<'static, [u8]>,
    pub license: License,
    pub license_file: String,
    pub license_text: Vec<u8>,
    pub copyright: Vec<String>,
    pub reserved_font_names: Vec<String>,
    pub trademarks: Vec<String>,
    pub basis: Basis,
    pub source_url: Option<String>,
}

impl Base {
    pub fn from_catalog(entry: &Entry) -> Self {
        Self {
            id: entry.id.clone(),
            family: entry.family.clone(),
            sha256: entry.sha256.clone(),
            data: Cow::Borrowed(entry.font()),
            license: entry.license,
            license_file: entry.license_file.clone(),
            license_text: entry.license_text().to_vec(),
            copyright: vec![entry.copyright.clone()],
            reserved_font_names: entry.reserved_font_names.clone(),
            trademarks: entry.trademarks.clone(),
            basis: Basis::Catalog,
            source_url: Some(entry.source_url.clone()),
        }
    }

    /// `approval` must come from `licensing::evaluate` for the same data.
    pub fn from_upload(data: Vec<u8>, approval: Approval, supplied_license: Option<&str>) -> Result<Self, Refusal> {
        let unreadable = |_| Refusal::new("invalid_font", "This file is damaged or is not a valid font.");
        let font = FontRef::new(&data).map_err(|error| unreadable(error.into()))?;
        let names = Names::read(&font).map_err(unreadable)?;

        let family = names.family().unwrap_or_else(|| "Unnamed font".into());
        let copyright = names.every(COPYRIGHT);
        let license_notes = names.every(LICENSE);
        let texts = copyright.iter().chain(&license_notes).map(String::as_str).chain(supplied_license);
        let mut reserved = reserved_font_names(texts);
        // Name tables often omit the reservation that the project's OFL.txt makes, as Bitter's does.
        for entry in catalog::entries().iter().filter(|entry| entry.family.to_lowercase() == family.to_lowercase()) {
            for name in &entry.reserved_font_names {
                if !reserved.contains(name) {
                    reserved.push(name.clone());
                }
            }
        }
        Ok(Self {
            id: format!("upload-{}", &approval.sha256[..16]),
            family,
            license: approval.license,
            license_file: if approval.license == License::Ofl { "OFL.txt" } else { "LICENSE.txt" }.into(),
            license_text: license_text(approval.license, &names, &copyright, supplied_license)?.into_bytes(),
            copyright,
            reserved_font_names: reserved,
            trademarks: trademark_names(names.every(TRADEMARK).iter().map(String::as_str)),
            basis: approval.basis,
            source_url: None,
            sha256: approval.sha256,
            data: Cow::Owned(data),
        })
    }

    /// Where editing begins: the regular weight, which is not always the font's default.
    pub fn start_location(&self) -> FontResult<BTreeMap<String, f64>> {
        if let Some(entry) = catalog::entry(&self.id) {
            return Ok(entry.measured_at.clone());
        }
        let font = FontRef::new(&self.data)?;
        let Some(fvar) = optional(font.fvar())? else {
            return Ok(BTreeMap::new());
        };
        let start = |axis: &write_fonts::read::tables::fvar::VariationAxisRecord| {
            let tag = axis.axis_tag().to_string();
            let regular = 400_f64.max(axis.min_value().to_f64()).min(axis.max_value().to_f64());
            let value = if tag == "wght" { regular } else { axis.default_value().to_f64() };
            (tag, value)
        };
        Ok(fvar.axes()?.iter().map(start).collect())
    }
}

fn license_text(
    license: License,
    names: &Names,
    copyright: &[String],
    supplied: Option<&str>,
) -> Result<String, Refusal> {
    let standard = match license {
        License::Ofl => OFL,
        License::Apache => APACHE,
        License::Other => {
            let mut parts = vec!["Notices from the base font:".to_owned()];
            parts.extend([COPYRIGHT, TRADEMARK, LICENSE, LICENSE_URL].iter().flat_map(|&id| names.every(id)));
            if parts.len() == 1 {
                parts.push("The base font contains no license notices.".into());
            }
            if let Some(supplied) = supplied {
                parts.extend(["License supplied with the base font:".into(), supplied.into()]);
            }
            return Ok(parts.join("\n\n") + "\n");
        }
    };
    if supplied.is_some_and(|supplied| license_of_file(supplied) != license) {
        return Err(Refusal::new(
            "license_file_mismatch",
            format!("The font declares {license}, but the license file you added is not that license."),
        ));
    }
    let text = supplied.unwrap_or(standard);
    let missing: Vec<&str> = copyright.iter().map(String::as_str).filter(|notice| !text.contains(notice)).collect();
    Ok(if missing.is_empty() { text.to_owned() } else { format!("{}\n\n{text}", missing.join("\n")) })
}
