//! What the interface needs to show a font: its description, its glyphs, and font files that a browser can draw.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use regex::Regex;
use serde::Serialize;
use skrifa::MetadataProvider;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
use write_fonts::FontBuilder;
use write_fonts::read::tables::fvar::VariationAxisRecord;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::tables::cmap::Cmap;
use write_fonts::types::GlyphId;

use crate::base::Base;
use crate::catalog;
use crate::editing::{EditError, check_steps, clean_base, edit};
use crate::error::{FontError, Result, optional};
use crate::geometry::available_edits;
use crate::licensing::{Basis, License};
use crate::measure::{StyleMeasurements, measure_font};
use crate::names::{Names, glyph_names};
use crate::recipe::Recipe;

/// Alternates and ligatures have no character of their own, and browsers draw a dotted circle under lone combining
/// marks. Giving every glyph a private-use code point lets the interface show each one as it is.
pub const GLYPH_CODE_BASE: u32 = 0xF0000;

/// Enough to switch back and forth between two fonts without keeping every one that was tried.
const KEPT: usize = 4;

#[derive(Debug, Serialize)]
pub struct Axis {
    pub tag: String,
    pub name: String,
    pub min: f64,
    pub default: f64,
    pub max: f64,
    pub start: f64,
}

#[derive(Debug, Serialize)]
pub struct Description {
    pub id: String,
    pub family: String,
    pub sha256: String,
    pub license: License,
    pub license_file: String,
    pub basis: &'static str,
    pub source_url: Option<String>,
    pub style_class: Option<&'static str>,
    pub copyright: Vec<String>,
    pub reserved_font_names: Vec<String>,
    pub trademarks: Vec<String>,
    pub units_per_em: u16,
    pub ascent: i16,
    pub descent: i16,
    /// Fonts with old OS/2 tables do not record these heights.
    pub cap_height: Option<i16>,
    pub x_height: Option<i16>,
    pub axes: Vec<Axis>,
    pub edits: Vec<&'static str>,
    /// Missing for fonts that lack some of the letters that measuring relies on.
    pub measurements: Option<StyleMeasurements>,
}

pub fn describe(base: &Base) -> Result<Description> {
    let font = FontRef::new(&base.data)?;
    let (names, start) = (Names::read(&font)?, base.start_location()?);
    let axis = |axis: &VariationAxisRecord| {
        let tag = axis.axis_tag().to_string();
        Axis {
            name: names.best(axis.axis_name_id().to_u16()).unwrap_or_else(|| tag.clone()),
            min: axis.min_value().to_f64(),
            default: axis.default_value().to_f64(),
            max: axis.max_value().to_f64(),
            start: start[&tag],
            tag,
        }
    };
    let axes: Vec<Axis> = match optional(font.fvar())? {
        Some(fvar) => fvar.axes()?.iter().map(axis).collect(),
        None => Vec::new(),
    };
    let entry = catalog::entry(&base.id);
    let (os2, hhea) = (font.os2()?, font.hhea()?);
    let recorded = |height: Option<i16>| height.filter(|&height| height != 0);
    Ok(Description {
        id: base.id.clone(),
        family: base.family.clone(),
        sha256: base.sha256.clone(),
        license: base.license,
        license_file: base.license_file.clone(),
        basis: match base.basis {
            Basis::Catalog => "catalog",
            Basis::DeclaredLicense => "declared_license",
            Basis::Attestation(_) => "attestation",
        },
        source_url: base.source_url.clone(),
        style_class: entry.map(|entry| entry.style_class.as_str()),
        copyright: base.copyright.clone(),
        reserved_font_names: base.reserved_font_names.clone(),
        trademarks: base.trademarks.clone(),
        units_per_em: font.head()?.units_per_em(),
        ascent: hhea.ascender().to_i16(),
        descent: -hhea.descender().to_i16(),
        cap_height: recorded(os2.s_cap_height()),
        x_height: recorded(os2.sx_height()),
        edits: available_edits(|tag| axes.iter().any(|axis| axis.tag == tag)),
        axes,
        measurements: match entry {
            Some(entry) => Some(entry.measurements),
            None => measure_font(&base.data, &start).ok(),
        },
    })
}

#[derive(Debug, Serialize)]
pub struct Glyph {
    pub index: usize,
    pub name: String,
    pub label: String,
    pub codepoint: Option<u32>,
    pub group: &'static str,
}

pub fn glyph_list(base: &Base) -> Result<Vec<Glyph>> {
    let font = FontRef::new(&base.data)?;
    let mut characters: BTreeMap<u32, char> = BTreeMap::new();
    for (c, glyph) in mapping(&font) {
        characters.entry(glyph.to_u32()).or_insert(c);
    }
    let describe = |(index, name): (usize, String)| {
        let character = characters.get(&(index as u32)).copied();
        Glyph {
            index,
            // Many fonts name glyphs only by number, such as "uni0041".
            label: character.and_then(readable_name).unwrap_or_else(|| name.clone()),
            name,
            codepoint: character.map(u32::from),
            group: character.map_or("Alternates and unencoded", group),
        }
    };
    Ok(glyph_names(&font)?.into_iter().enumerate().map(describe).collect())
}

fn group(c: char) -> &'static str {
    use GeneralCategory as Category;
    match c.general_category() {
        Category::UppercaseLetter => "Uppercase",
        Category::LowercaseLetter => "Lowercase",
        Category::TitlecaseLetter | Category::OtherLetter | Category::ModifierLetter => "Other letters",
        Category::NonspacingMark | Category::SpacingMark | Category::EnclosingMark => "Marks",
        Category::DecimalNumber | Category::OtherNumber | Category::LetterNumber => "Figures",
        _ => "Punctuation and symbols",
    }
}

/// The Unicode name in sentence case, except for the letter itself: "Latin capital letter A with grave".
fn readable_name(c: char) -> Option<String> {
    static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" letter \w{1,2}\b").expect("the pattern is valid"));
    let name = unicode_names2::name(c)?.to_string();
    let label = name[..1].to_owned() + &name[1..].to_lowercase();
    if !name.contains("CAPITAL") {
        return Some(label);
    }
    let shout = |found: &regex::Captures| found[0].to_uppercase().replace(" LETTER ", " letter ");
    Some(LETTER.replace_all(&label, shout).into_owned())
}

/// In order of code points.
fn mapping(font: &FontRef) -> BTreeMap<char, GlyphId> {
    font.charmap().mappings().filter_map(|(code, glyph)| Some((char::from_u32(code)?, glyph))).collect()
}

/// The base font, unchanged except that every glyph can be reached through `GLYPH_CODE_BASE`.
pub fn preview_font(base: &Base) -> Result<Vec<u8>> {
    with_every_glyph_mapped(&base.data)
}

fn with_every_glyph_mapped(data: &[u8]) -> Result<Vec<u8>> {
    let font = FontRef::new(data)?;
    let mut mapping = mapping(&font);
    let count = u32::from(font.maxp()?.num_glyphs());
    mapping
        .extend((0..count).filter_map(|glyph| Some((char::from_u32(GLYPH_CODE_BASE + glyph)?, GlyphId::new(glyph)))));
    let cmap = Cmap::from_mappings(mapping).map_err(|error| FontError::Unwritable(error.to_string()))?;
    let mut builder = FontBuilder::new();
    builder.add_table(&cmap)?;
    builder.copy_missing_tables(font);
    Ok(builder.build())
}

type Setting = (String, Vec<(String, u64)>);

/// Builds edited fonts for the preview. Setting axes and merging overlaps takes most of the time, and the result stays
/// the same while an outline slider moves, so the last few results are kept.
#[derive(Default)]
pub struct Previews {
    clean: Mutex<VecDeque<(Setting, Arc<Vec<u8>>)>>,
}

impl Previews {
    pub fn edited(&self, base: &Base, recipe: &Recipe) -> std::result::Result<Vec<u8>, EditError> {
        check_steps(base, recipe)?;
        let edited = edit(&self.clean(base, recipe)?, recipe)?;
        Ok(with_every_glyph_mapped(&edited.data)?)
    }

    fn clean(&self, base: &Base, recipe: &Recipe) -> Result<Arc<Vec<u8>>> {
        let location = recipe.location().into_iter().map(|(tag, value)| (tag, value.to_bits())).collect();
        let setting = (base.sha256.clone(), location);
        // A panic elsewhere cannot leave the list half changed.
        let lock = || self.clean.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, clean)) = lock().iter().find(|(kept, _)| *kept == setting) {
            return Ok(clean.clone());
        }
        let clean = Arc::new(clean_base(base, recipe)?);
        let mut kept = lock();
        kept.push_front((setting, clean.clone()));
        kept.truncate(KEPT);
        Ok(clean)
    }
}
