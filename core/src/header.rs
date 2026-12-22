//! Font-wide numbers in the header tables.
//!
//! These tables are edited in place, so fields this code does not know about pass through untouched.

use write_fonts::read::{FontRef, ReadError};
use write_fonts::types::{Fixed, Tag};

use crate::error::Result;
use crate::glyphs::{Metrics, Tables};

pub const HEAD: Tag = Tag::new(b"head");
pub const HHEA: Tag = Tag::new(b"hhea");
pub const MAXP: Tag = Tag::new(b"maxp");
pub const OS2: Tag = Tag::new(b"OS/2");
pub const POST: Tag = Tag::new(b"post");
pub const VHEA: Tag = Tag::new(b"vhea");

pub const LOCA_FORMAT: usize = 50;

pub struct Patch {
    pub tag: Tag,
    pub bytes: Vec<u8>,
}

impl Patch {
    pub fn word(&self, at: usize) -> Option<i16> {
        Some(i16::from_be_bytes(self.bytes.get(at..at + 2)?.try_into().ok()?))
    }

    pub fn set(&mut self, at: usize, value: impl Into<Bytes>) {
        let Bytes(value) = value.into();
        if let Some(field) = self.bytes.get_mut(at..at + value.len()) {
            field.copy_from_slice(&value);
        }
    }
}

pub struct Bytes(Vec<u8>);

impl From<i16> for Bytes {
    fn from(value: i16) -> Self {
        Self(value.to_be_bytes().to_vec())
    }
}

impl From<u16> for Bytes {
    fn from(value: u16) -> Self {
        Self(value.to_be_bytes().to_vec())
    }
}

impl From<u32> for Bytes {
    fn from(value: u32) -> Self {
        Self(value.to_be_bytes().to_vec())
    }
}

impl<const N: usize> From<[u8; N]> for Bytes {
    fn from(value: [u8; N]) -> Self {
        Self(value.to_vec())
    }
}

impl From<Fixed> for Bytes {
    fn from(value: Fixed) -> Self {
        Self(value.to_be_bytes().to_vec())
    }
}

pub struct Patches(Vec<Patch>);

impl Patches {
    pub fn new(font: &FontRef) -> Result<Self> {
        let mut tables = Vec::new();
        for tag in [HEAD, HHEA, MAXP, OS2, POST, VHEA] {
            match font.table_data(tag) {
                Some(data) => tables.push(Patch { tag, bytes: data.as_bytes().to_vec() }),
                None if tag == VHEA => {}
                None => return Err(ReadError::TableIsMissing(tag).into()),
            }
        }
        Ok(Self(tables))
    }

    pub fn into_tables(self) -> Vec<Patch> {
        self.0
    }

    pub fn table(&mut self, tag: Tag) -> Option<&mut Patch> {
        self.0.iter_mut().find(|table| table.tag == tag)
    }

    pub fn set_extents(&mut self, outlines: &Tables) {
        let bounds = outlines.bounds;
        for (index, value) in [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max].into_iter().enumerate() {
            self.set(HEAD, 36 + 2 * index, value);
        }
        self.set(HEAD, LOCA_FORMAT, i16::from(outlines.long_loca));
        if let Some(head) = self.table(HEAD)
            && let Some(flags) = head.word(16)
        {
            let start_at_bearing = 1 << 1;
            let set = if outlines.horizontal.bearings_match_bounds { start_at_bearing } else { 0 };
            head.set(16, flags & !start_at_bearing | set);
        }
        let limits = outlines.limits;
        for (at, value) in [
            (6, limits.points),
            (8, limits.contours),
            (10, limits.composite_points),
            (12, limits.composite_contours),
            (28, limits.components),
            (30, limits.depth),
        ] {
            self.set(MAXP, at, value);
        }
        self.set(OS2, 2, outlines.horizontal.average_advance);
        self.set_header(HHEA, &outlines.horizontal);
        if let Some(vertical) = &outlines.vertical {
            self.set_header(VHEA, vertical);
        }
    }

    fn set_header(&mut self, tag: Tag, metrics: &Metrics) {
        self.set(tag, 10, metrics.widest_advance);
        self.set(tag, 12, metrics.least_leading);
        self.set(tag, 14, metrics.least_trailing);
        self.set(tag, 16, metrics.furthest);
        self.set(tag, 34, metrics.long_count);
    }

    pub fn set(&mut self, tag: Tag, at: usize, value: impl Into<Bytes>) {
        if let Some(table) = self.table(tag) {
            table.set(at, value);
        }
    }

    pub fn byte(&self, tag: Tag, at: usize) -> Option<u8> {
        self.0.iter().find(|table| table.tag == tag)?.bytes.get(at).copied()
    }

    pub fn word(&self, tag: Tag, at: usize) -> Option<u16> {
        Some(u16::from_be_bytes([self.byte(tag, at)?, self.byte(tag, at + 1)?]))
    }

    /// A 16.16 fixed-point number.
    pub fn fixed(&self, tag: Tag, at: usize) -> Option<f64> {
        let bits = u32::from(self.word(tag, at)?) << 16 | u32::from(self.word(tag, at + 2)?);
        Some(Fixed::from_bits(bits as i32).to_f64())
    }
}
