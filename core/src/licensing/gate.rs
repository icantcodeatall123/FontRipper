//! Decides whether an uploaded font may be used as a base. See hard rule 3 in CLAUDE.md.

use serde::{Deserialize, Serialize};
use write_fonts::read::{FontRef, ReadError, TableProvider};
use write_fonts::types::Tag;

use super::{License, Refusal, declared_license};
use crate::catalog;
use crate::error::{FontError, Result};
use crate::glyphs;
use crate::instance::{Location, instantiate};
use crate::names::Names;

const TRUETYPE_SIGNATURES: [&[u8]; 2] = [&[0, 1, 0, 0], b"true"];
const REQUIRED_TABLES: [&[u8; 4]; 10] =
    [b"name", b"head", b"hhea", b"maxp", b"OS/2", b"cmap", b"hmtx", b"glyf", b"loca", b"post"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attestation {
    Owner,
    WrittenPermission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Catalog,
    DeclaredLicense,
    Attestation(Attestation),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub basis: Basis,
    pub sha256: String,
    pub license: License,
}

pub fn evaluate(
    data: &[u8],
    license_confirmed: bool,
    attestation: Option<Attestation>,
) -> std::result::Result<Approval, Refusal> {
    let names = open(data)?;
    let sha256 = catalog::sha256(data);
    let declared = declared_license(&names);
    let approve = |basis| {
        let license = declared.unwrap_or(License::Other);
        Ok(Approval { basis, sha256: sha256.clone(), license })
    };

    if catalog::entries().iter().any(|entry| entry.sha256 == sha256) {
        return approve(Basis::Catalog);
    }
    if declared.is_some() && license_confirmed {
        return approve(Basis::DeclaredLicense);
    }
    if let Some(attestation) = attestation {
        return approve(Basis::Attestation(attestation));
    }
    Err(match declared {
        Some(license) => Refusal::new(
            "license_not_confirmed",
            format!(
                "This font declares the {license} license. Confirm that this license applies to your copy to use it."
            ),
        ),
        None => Refusal::new(
            "no_permission",
            "This font is not in the open-font catalog, and its metadata does not declare the SIL Open Font License or \
             Apache License 2.0. You can use it only if you own it or have written permission to modify it.",
        ),
    })
}

fn open(data: &[u8]) -> std::result::Result<Names, Refusal> {
    if !TRUETYPE_SIGNATURES.iter().any(|signature| data.starts_with(signature)) {
        return Err(Refusal::new(
            "unsupported_format",
            "FontRipper edits TrueType outlines, so it needs an uncompressed .ttf file. OpenType CFF (.otf), WOFF, \
             WOFF2, and font collections are not supported.",
        ));
    }
    let damaged = |_| Refusal::new("invalid_font", "This file is damaged or is not a valid font.");
    let font = FontRef::new(data).map_err(damaged)?;
    let missing: Vec<&str> = REQUIRED_TABLES
        .iter()
        .filter(|tag| !font.table_directory().table_records().iter().any(|record| record.tag() == Tag::new(tag)))
        .filter_map(|tag| std::str::from_utf8(*tag).ok())
        .collect();
    if !missing.is_empty() {
        let message = format!("This font is missing required tables: {}.", missing.join(", "));
        return Err(Refusal::new("invalid_font", message));
    }
    try_out(data, &font).map_err(|error| match error {
        FontError::Unsupported(_) => Refusal::new("unsupported_format", error.to_string()),
        _ => Refusal::new("invalid_font", "This file is damaged or is not a valid font."),
    })
}

/// Reads everything that editing will need, so that a font which cannot be edited is refused at once.
fn try_out(data: &[u8], font: &FontRef) -> Result<Names> {
    for record in font.table_directory().table_records() {
        font.table_data(record.tag()).ok_or(ReadError::OutOfBounds)?;
    }
    font.cmap()?;
    font.os2()?;
    glyphs::load(font)?;
    let fixed = instantiate(data, &Location::new())?;
    FontRef::new(&fixed)?;
    Names::read(font)
}
