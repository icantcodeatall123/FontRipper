//! Reads fonts back the way `reference/make_reference.py` does, so that both sides can be compared.
// Each test file is its own program and uses only some of these.
#![allow(dead_code)]

pub mod picture;

use std::collections::BTreeMap;
use std::fmt::Display;
use std::path::PathBuf;

use fontripper_core::base::Base;
use fontripper_core::catalog::{self, Entry};
use fontripper_core::recipe::{BaseRef, OutputName, Recipe, Step};
use harfrust::{Buffer, Font, ShapeOptions, ShaperFont, shape};
use kurbo::BezPath;
use sha2::{Digest, Sha256};
use skrifa::MetadataProvider;
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use write_fonts::FontBuilder;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::types::Tag;

pub fn folder(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name)
}

pub fn font(name: &str) -> Vec<u8> {
    let catalog = folder("../backend/fontripper/catalog/fonts").join(name);
    std::fs::read(&catalog).or_else(|_| std::fs::read(folder("tests/reference").join(name))).unwrap()
}

#[derive(Default)]
pub struct Record(pub Vec<String>);

impl Record {
    pub fn add(&mut self, value: impl Display) {
        self.0.push(value.to_string());
    }

    pub fn digest(self) -> String {
        Sha256::digest(self.0.join(" ")).iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

pub type Name = (u16, u16, u16, u16, Vec<u8>);

pub fn names(font: &FontRef) -> Vec<Name> {
    let name = font.name().unwrap();
    let text = name.string_data();
    let read = |record: &write_fonts::read::tables::name::NameRecord| {
        let start = record.string_offset().to_u32() as usize;
        let bytes = text.as_bytes()[start..start + usize::from(record.length())].to_vec();
        (record.platform_id(), record.encoding_id(), record.language_id(), record.name_id().to_u16(), bytes)
    };
    name.name_record().iter().map(read).collect()
}

pub fn name_digest(font: &FontRef) -> String {
    let mut record = Record::default();
    for (platform, encoding, language, id, bytes) in names(font) {
        [platform, encoding, language, id].iter().for_each(|value| record.add(value));
        record.add(bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    }
    record.digest()
}

pub fn shaped(data: &[u8], texts: &[&str]) -> String {
    let font = Font::new(data.to_vec(), 0).expect("HarfBuzz could not load the font");
    let mut record = Record::default();
    for text in texts {
        let mut buffer = Buffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        shape(&ShaperFont::new(&font), &mut buffer, ShapeOptions::new()).unwrap();
        for (glyph, at) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
            record.add(glyph.glyph_id);
            [at.x_advance, at.x_offset, at.y_offset].iter().for_each(|value| record.add(value));
        }
    }
    record.digest()
}

/// A small font that is in no catalog, with these names only.
pub fn named(names: &[(u16, &str)]) -> Vec<u8> {
    let source = font("vertical.ttf");
    let source = FontRef::new(&source).unwrap();
    let mut names = names.to_vec();
    names.sort();
    let (mut entries, mut text) = (Vec::new(), Vec::new());
    for (id, value) in &names {
        let bytes: Vec<u8> = value.encode_utf16().flat_map(u16::to_be_bytes).collect();
        entries.extend([3, 1, 0x409, *id, bytes.len() as u16, text.len() as u16]);
        text.extend(bytes);
    }
    let header = [0, names.len() as u16, 6 + 12 * names.len() as u16];
    let table: Vec<u8> = header.into_iter().chain(entries).flat_map(u16::to_be_bytes).chain(text).collect();
    let mut builder = FontBuilder::new();
    builder.add_raw(Tag::new(b"name"), table);
    builder.copy_missing_tables(source);
    builder.build()
}

pub fn recipe(base: &Base, steps: Vec<Step>, family: &str, style: &str) -> Recipe {
    Recipe {
        schema_version: 1,
        base: BaseRef { id: base.id.clone(), sha256: base.sha256.clone() },
        steps,
        output: OutputName { family: family.into(), style: style.into(), version: "1.000".into() },
    }
}

/// Runs a check on every catalog font at the same time.
pub fn for_each_font(check: impl Fn(&'static Entry) + Sync) {
    std::thread::scope(|scope| {
        for entry in catalog::entries() {
            let check = &check;
            scope.spawn(move || check(entry));
        }
    });
}

/// The axis values of a font's regular style, and the measurements that the Python version recorded there.
pub fn regular(id: &str) -> (BTreeMap<String, f64>, serde_json::Value) {
    let entry = catalog::entry(id).unwrap();
    (entry.measured_at.clone(), serde_json::to_value(entry.measurements).unwrap())
}

#[derive(Default)]
pub struct Pen(pub BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(cx), f64::from(cy)), (f64::from(x), f64::from(y)));
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        unreachable!("TrueType outlines have no cubic curves");
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

pub fn letter(data: &[u8], letter: char, location: &Location) -> BezPath {
    let font = skrifa::FontRef::new(data).unwrap();
    let glyph = font.charmap().map(letter).unwrap();
    let mut pen = Pen::default();
    let settings = DrawSettings::unhinted(Size::unscaled(), location);
    font.outline_glyphs().get(glyph).unwrap().draw(settings, &mut pen).unwrap();
    pen.0
}
