//! Builds and packs the exported font. The same base and recipe always produce the same bytes.

mod fontlog;
mod naming;

use std::io::{Cursor, Write};

use ttf2woff2::{BrotliQuality, EncodeOptions, encode_with_options};
use write_fonts::read::{FontRef, TableProvider};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::base::Base;
use crate::checks::{FONTRIPPER, Finding, Severity, check_outlines, check_with_fontspector};
use crate::editing::{EditError, base_at_axes, check_steps, edit};
use crate::error::FontError;
use crate::file::with_long_offsets;
use crate::licensing::{Refusal, check_export_name};
use crate::merge::merge_font;
use crate::recipe::{InvalidRecipe, Recipe};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error(transparent)]
    Name(#[from] Refusal),
    #[error(transparent)]
    Recipe(#[from] InvalidRecipe),
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error("This font can't be exported until these problems are fixed: {0}.")]
    ChecksFailed(String),
    #[error("The WOFF2 file could not be made: {0}")]
    Woff2(#[from] ttf2woff2::Error),
    #[error("The ZIP file could not be made: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("The ZIP file could not be made: {0}")]
    Write(#[from] std::io::Error),
}

impl From<FontError> for ExportError {
    fn from(error: FontError) -> Self {
        Self::Edit(error.into())
    }
}

pub struct Package {
    pub filename: String,
    pub ttf: Vec<u8>,
    pub archive: Vec<u8>,
}

/// A built font and everything the checks found in it.
pub struct Checked {
    package: Package,
    findings: Vec<Finding>,
}

impl Checked {
    /// Errors come first.
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// The only way to get a finished font, so an export cannot skip the checks.
    pub fn into_package(self) -> Result<Package, ExportError> {
        let mut problems: Vec<String> = Vec::new();
        for finding in self.findings.into_iter().filter(|finding| finding.severity == Severity::Error) {
            if !problems.contains(&finding.title) {
                problems.push(finding.title);
            }
        }
        if problems.is_empty() { Ok(self.package) } else { Err(ExportError::ChecksFailed(problems.join(", "))) }
    }
}

/// Builds and checks a font. Refuses names that belong to the base font before doing any font work.
pub fn build(base: &Base, recipe: &Recipe) -> Result<Checked, ExportError> {
    recipe.validate()?;
    let output = &recipe.output;
    let protected: Vec<String> = std::iter::once(&base.family).chain(&base.trademarks).cloned().collect();
    check_export_name(&output.family, &output.style, &base.reserved_font_names, &protected)?;

    check_steps(base, recipe)?;
    let unmodified = base_at_axes(base, recipe)?;
    let clean = merge_font(&unmodified)?;
    let edited = edit(&clean, recipe)?;
    let (ttf, changes) = naming::finish(&edited.data, base, output, &recipe.digest()?)?;
    let was_variable = FontRef::new(&base.data).map_err(FontError::from)?.fvar().is_ok();

    let notes = [edited.notes.as_slice(), &changes].concat();
    let stem = naming::postscript_name(output);
    let files = [
        (format!("{stem}.ttf"), ttf.clone()),
        (format!("{stem}.woff2"), woff2(&ttf)?),
        (base.license_file.clone(), base.license_text.clone()),
        ("FONTLOG.txt".into(), fontlog::fontlog(base, recipe, &notes, was_variable).into_bytes()),
        ("recipe.json".into(), recipe.to_json()?.into_bytes()),
    ];
    let (outlines, metadata) = rayon::join(
        || check_outlines(&ttf, &clean),
        || check_with_fontspector(&ttf, &format!("{stem}.ttf"), &unmodified),
    );
    let mut findings = outlines?;
    let held_back = |note| Finding::new(Severity::Warning, "Edits held back", note, FONTRIPPER);
    findings.extend(edited.notes.iter().map(held_back));
    findings.extend(metadata);
    findings.sort_by_key(|finding| finding.severity);
    Ok(Checked { package: Package { filename: format!("{stem}.zip"), ttf, archive: pack(&files)? }, findings })
}

fn woff2(ttf: &[u8]) -> Result<Vec<u8>, ExportError> {
    // The smallest files these options can make, which took under half a second for the largest catalog font.
    let options =
        EncodeOptions { quality: BrotliQuality::from(11), transform_glyf_loca: true, ..EncodeOptions::default() };
    Ok(encode_with_options(&with_long_offsets(ttf)?, options)?)
}

fn pack(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, ExportError> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    // A real time stamp would make every export of the same recipe different.
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    for (name, data) in files {
        archive.start_file(name.as_str(), options)?;
        archive.write_all(data)?;
    }
    Ok(archive.finish()?.into_inner())
}
