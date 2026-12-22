//! Turns a variable font into a static one at a chosen point on its axes.

mod deltas;
mod glyphs;
mod layout;
mod metrics;
mod names;

use std::collections::BTreeMap;

use write_fonts::FontBuilder;
use write_fonts::read::tables::fvar::Fvar;
use write_fonts::read::{FontRef, ReadError, TableProvider};
use write_fonts::types::{F2Dot14, Fixed, Tag};

use crate::error::{FontError, Result, optional, ot_round};
use crate::file::{add_header_tables, add_outlines, copy_rest};
use crate::header::Patches;
use deltas::ItemDeltas;

pub type Location = BTreeMap<Tag, f64>;

const VARIATIONS: [&[u8; 4]; 7] = [b"HVAR", b"MVAR", b"VVAR", b"avar", b"cvar", b"fvar", b"gvar"];

struct Axis {
    tag: Tag,
    value: f64,
    normalized: f64,
}

/// Returns a static font at the location. Axes that are not listed stay at their defaults.
pub fn instantiate(data: &[u8], location: &Location) -> Result<Vec<u8>> {
    let font = FontRef::new(data)?;
    for record in font.table_directory().table_records() {
        font.table_data(record.tag()).ok_or(ReadError::OutOfBounds)?;
    }
    let Some(fvar) = optional(font.fvar())? else {
        return match location.keys().next() {
            Some(tag) => Err(FontError::UnknownAxis(tag.to_string())),
            None => Ok(data.to_vec()),
        };
    };
    reject_unsupported(&font)?;
    let axes = resolve(&font, &fvar, location)?;

    let outlines = glyphs::instantiate(&font, &axes)?;
    let mut patches = Patches::new(&font)?;
    metrics::apply_mvar(&mut patches, &font, &axes)?;
    metrics::set_style(&mut patches, &axes);
    patches.set_extents(&outlines);

    let mut builder = FontBuilder::new();
    add_outlines(&mut builder, outlines);
    add_header_tables(&mut builder, patches);
    layout::instantiate(&font, &axes, &mut builder)?;
    names::instantiate(&font, &fvar, &axes, &mut builder)?;
    copy_rest(&mut builder, &font, &VARIATIONS)?;
    Ok(builder.build())
}

/// Copying these unchanged would leave them pointing at axes that no longer exist.
fn reject_unsupported(font: &FontRef) -> Result<()> {
    for tag in [b"CFF2", b"VARC", b"MATH", b"JSTF"].map(Tag::new) {
        if font.table_data(tag).is_some() {
            return Err(FontError::Unsupported(tag));
        }
    }
    if optional(font.base())?.is_some_and(|base| base.item_var_store().is_some()) {
        return Err(FontError::Unsupported(Tag::new(b"BASE")));
    }
    if optional(font.colr())?.is_some_and(|colr| colr.item_variation_store().is_some()) {
        return Err(FontError::Unsupported(Tag::new(b"COLR")));
    }
    Ok(())
}

fn resolve(font: &FontRef, fvar: &Fvar, location: &Location) -> Result<Vec<Axis>> {
    let records = fvar.axes()?;
    for (&tag, &value) in location {
        let Some(record) = records.iter().find(|record| record.axis_tag() == tag) else {
            return Err(FontError::UnknownAxis(tag.to_string()));
        };
        let (low, high) = (record.min_value().to_f64(), record.max_value().to_f64());
        // Clamping instead would make the saved recipe disagree with the output. NaN fails this test too.
        if !(low..=high).contains(&value) {
            return Err(FontError::OutOfRange { tag, low, high });
        }
    }

    let avar = optional(font.avar())?;
    let second_version = avar.as_ref().is_some_and(|avar| avar.version().major > 1);
    let mut coords = vec![F2Dot14::ZERO; records.len()];
    if second_version {
        let user = location.iter().map(|(&tag, &value)| (tag, Fixed::from_f64(value)));
        fvar.user_to_normalized(avar.as_ref(), user, &mut coords);
    }

    let mut segments = avar.as_ref().map(|avar| avar.axis_segment_maps().iter());
    let mut axes = Vec::with_capacity(records.len());
    for (record, coord) in records.iter().zip(coords) {
        let (low, default, high) =
            (record.min_value().to_f64(), record.default_value().to_f64(), record.max_value().to_f64());
        let tag = record.axis_tag();
        let value = location.get(&tag).copied().unwrap_or(default);
        let map: Vec<(f64, f64)> = match segments.as_mut().and_then(Iterator::next) {
            Some(segment) => {
                let pair = |map: &write_fonts::read::tables::avar::AxisValueMap| {
                    (f64::from(map.from_coordinate().to_f32()), f64::from(map.to_coordinate().to_f32()))
                };
                segment?.axis_value_maps().iter().map(pair).collect()
            }
            None => Vec::new(),
        };
        let normalized = if second_version {
            f64::from(coord.to_f32())
        } else {
            let plain = if value < default {
                (value - default) / (default - low)
            } else if value > default {
                (value - default) / (high - default)
            } else {
                0.0
            };
            // Font renderers store positions on an axis in steps of 1/16384.
            ot_round(remap(plain, &map) * 16384.0) / 16384.0
        };
        axes.push(Axis { tag, value, normalized });
    }
    Ok(axes)
}

fn remap(value: f64, map: &[(f64, f64)]) -> f64 {
    if let Some(&(_, to)) = map.iter().find(|(from, _)| *from == value) {
        return to;
    }
    let below = map.iter().rev().find(|(from, _)| *from < value);
    let above = map.iter().find(|(from, _)| *from > value);
    match (below, above) {
        (Some(low), Some(high)) => low.1 + (high.1 - low.1) * (value - low.0) / (high.0 - low.0),
        (Some(end), None) | (None, Some(end)) => value + end.1 - end.0,
        (None, None) => value,
    }
}
