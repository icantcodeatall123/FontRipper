//! Turns a base font and a recipe into the edited, static font.

use write_fonts::FontBuilder;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::types::Tag;

use crate::base::Base;
use crate::error::{FontError, Result, optional, ot_round};
use crate::file::{add_header_tables, copy_rest};
use crate::geometry::{CannotEdit, Outlines, apply_steps, axis_for};
use crate::header::{OS2, POST, Patches};
use crate::instance::{Location, instantiate};
use crate::merge::merge_font;
use crate::recipe::{Recipe, Step};

/// FontBakery treats a font as monospaced when this share of its ASCII characters has the same width.
const MONOSPACED_SHARE: f64 = 0.8;
const PANOSE_FAMILY: usize = 32;
const PANOSE_PROPORTION: usize = 35;
const ANY: u8 = 0;
const LATIN_TEXT: u8 = 2;
const MONOSPACED: u8 = 9;
const IS_FIXED_PITCH: usize = 12;
const WEIGHT_CLASS: usize = 4;
const WIDTH_CLASS: usize = 6;
/// Defined by the OS/2 table specification for classes 1 to 9.
const WIDTH_CLASS_PERCENT: [f64; 9] = [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0];

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error("This recipe was made for a different version of the base font.")]
    BaseMismatch,
    #[error(transparent)]
    CannotEdit(#[from] CannotEdit),
    #[error(transparent)]
    Font(#[from] FontError),
}

pub struct Edited {
    pub data: Vec<u8>,
    /// What the user should know about glyphs that could not take an edit at full strength.
    pub notes: Vec<String>,
}

pub fn edited_font(base: &Base, recipe: &Recipe) -> std::result::Result<Edited, EditError> {
    check_steps(base, recipe)?;
    edit(&clean_base(base, recipe)?, recipe)
}

/// Applies the outline steps of a recipe to the result of `clean_base`.
pub fn edit(clean: &[u8], recipe: &Recipe) -> std::result::Result<Edited, EditError> {
    if !recipe.steps.iter().any(Step::edits_outlines) {
        return Ok(Edited { data: describe(clean, &recipe.steps)?, notes: Vec::new() });
    }
    let mut outlines = Outlines::read(clean)?;
    apply_steps(&mut outlines, &recipe.steps)?;
    let notes = std::mem::take(&mut outlines.notes);
    Ok(Edited { data: describe(&outlines.write()?, &recipe.steps)?, notes })
}

pub(crate) fn check_steps(base: &Base, recipe: &Recipe) -> std::result::Result<(), EditError> {
    if recipe.base.sha256 != base.sha256 {
        return Err(EditError::BaseMismatch);
    }
    let font = FontRef::new(&base.data).map_err(FontError::from)?;
    let axes: Vec<String> = match optional(font.fvar())? {
        Some(fvar) => fvar.axes().map_err(FontError::from)?.iter().map(|axis| axis.axis_tag().to_string()).collect(),
        None => Vec::new(),
    };
    let replaced = recipe.steps.iter().filter_map(axis_for).find(|tag| axes.iter().any(|axis| axis == tag));
    match replaced {
        Some(tag) => {
            let family = &base.family;
            let message = format!("{family} has a \"{tag}\" axis. Set that instead of editing its outlines.");
            Err(CannotEdit(message).into())
        }
        None => Ok(()),
    }
}

/// The base font at the recipe's axis values, with overlapping pieces merged and nothing else changed.
pub fn clean_base(base: &Base, recipe: &Recipe) -> Result<Vec<u8>> {
    merge_font(&base_at_axes(base, recipe)?)
}

/// The unmodified base font at the recipe's axis values.
pub fn base_at_axes(base: &Base, recipe: &Recipe) -> Result<Vec<u8>> {
    let mut location = Location::new();
    for (name, value) in recipe.location() {
        let tag = name.parse::<Tag>().map_err(|_| FontError::UnknownAxis(name))?;
        location.insert(tag, value);
    }
    instantiate(&base.data, &location)
}

/// Updates the fields that describe a font's weight, width, and spacing.
fn describe(data: &[u8], steps: &[Step]) -> Result<Vec<u8>> {
    let font = FontRef::new(data)?;
    let (cmap, hmtx) = (font.cmap()?, font.hmtx()?);
    let widths: Vec<u16> =
        (' '..='~').filter_map(|c| cmap.map_codepoint(c)).filter_map(|glyph| hmtx.advance(glyph)).collect();
    let most_common =
        widths.iter().map(|width| widths.iter().filter(|other| *other == width).count()).max().unwrap_or(0);
    let mut patches = Patches::new(&font)?;
    describe_steps(&mut patches, steps);
    // Axis values and edits can make a font monospaced or proportional.
    if !widths.is_empty() {
        let monospaced = widths.len() > 1 && most_common as f64 / widths.len() as f64 >= MONOSPACED_SHARE;
        patches.set(POST, IS_FIXED_PITCH, u32::from(monospaced));
        let (family, proportion) = (patches.byte(OS2, PANOSE_FAMILY), patches.byte(OS2, PANOSE_PROPORTION));
        if monospaced && [Some(ANY), Some(LATIN_TEXT)].contains(&family) {
            patches.set(OS2, PANOSE_FAMILY, [LATIN_TEXT]);
            patches.set(OS2, PANOSE_PROPORTION, [MONOSPACED]);
        } else if !monospaced && proportion == Some(MONOSPACED) {
            patches.set(OS2, PANOSE_PROPORTION, [ANY]);
        }
    }
    let mut builder = FontBuilder::new();
    add_header_tables(&mut builder, patches);
    copy_rest(&mut builder, &font, &[])?;
    Ok(builder.build())
}

fn describe_steps(patches: &mut Patches, steps: &[Step]) {
    // Stems in the catalog fonts are about 1.6 times as thick at Bold (700) as at Regular (400).
    let per_log_stem = 300.0 / 1.6_f64.ln();
    for step in steps {
        match step {
            Step::Weight { percent } => {
                let class = f64::from(patches.word(OS2, WEIGHT_CLASS).unwrap_or(400));
                let moved = class + per_log_stem * (1.0 + percent / 100.0).ln();
                patches.set(OS2, WEIGHT_CLASS, ot_round(moved).clamp(1.0, 1000.0) as u16);
            }
            Step::Width { percent } => {
                let class = usize::from(patches.word(OS2, WIDTH_CLASS).unwrap_or(5)).clamp(1, 9);
                let wanted = WIDTH_CLASS_PERCENT[class - 1] * percent / 100.0;
                let off = |class: &u16| (WIDTH_CLASS_PERCENT[usize::from(*class) - 1] - wanted).abs();
                if let Some(nearest) = (1..=9_u16).min_by(|a, b| off(a).total_cmp(&off(b))) {
                    patches.set(OS2, WIDTH_CLASS, nearest);
                }
            }
            _ => {}
        }
    }
}
