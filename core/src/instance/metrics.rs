//! Moves font-wide numbers to the chosen point: line spacing, x-height, underline, and weight class.

use write_fonts::read::{FontRef, TableProvider};
use write_fonts::types::{Fixed, Tag};

use super::{Axis, ItemDeltas, remap};
use crate::error::{Result, optional, ot_round};
use crate::header::{HHEA, OS2, POST, Patches, VHEA};

/// Ascender, descender, and line gap sit next to each other in both tables.
const TYPO_LINE_METRICS: usize = 68;
const HEADER_LINE_METRICS: usize = 4;

/// Where each `MVAR` tag's value is stored, from the OpenType specification's table of value tags.
const FIELDS: [(&[u8; 4], Tag, usize); 28] = [
    (b"hasc", OS2, 68),
    (b"hdsc", OS2, 70),
    (b"hlgp", OS2, 72),
    (b"hcla", OS2, 74),
    (b"hcld", OS2, 76),
    (b"xhgt", OS2, 86),
    (b"cpht", OS2, 88),
    (b"sbxs", OS2, 10),
    (b"sbys", OS2, 12),
    (b"sbxo", OS2, 14),
    (b"sbyo", OS2, 16),
    (b"spxs", OS2, 18),
    (b"spys", OS2, 20),
    (b"spxo", OS2, 22),
    (b"spyo", OS2, 24),
    (b"strs", OS2, 26),
    (b"stro", OS2, 28),
    (b"undo", POST, 8),
    (b"unds", POST, 10),
    (b"hcrs", HHEA, 18),
    (b"hcrn", HHEA, 20),
    (b"hcof", HHEA, 22),
    (b"vasc", VHEA, 4),
    (b"vdsc", VHEA, 6),
    (b"vlgp", VHEA, 8),
    (b"vcrs", VHEA, 18),
    (b"vcrn", VHEA, 20),
    (b"vcof", VHEA, 22),
];

/// Width percentages for `OS/2` classes 1 to 9, from the table's specification.
const WIDTH_CLASSES: [(f64, f64); 9] = [
    (50.0, 1.0),
    (62.5, 2.0),
    (75.0, 3.0),
    (87.5, 4.0),
    (100.0, 5.0),
    (112.5, 6.0),
    (125.0, 7.0),
    (150.0, 8.0),
    (200.0, 9.0),
];

fn line_metrics(patches: &mut Patches, tag: Tag, at: usize) -> [Option<i16>; 3] {
    let table = patches.table(tag);
    [0, 2, 4].map(|step| table.as_ref()?.word(at + step))
}

pub fn apply_mvar(patches: &mut Patches, font: &FontRef, axes: &[Axis]) -> Result<()> {
    let Some(mvar) = optional(font.mvar())? else {
        return Ok(());
    };
    let Some(store) = mvar.item_variation_store() else {
        return Ok(());
    };
    let deltas = ItemDeltas::new(store?, axes)?;
    let before = line_metrics(patches, OS2, TYPO_LINE_METRICS);
    let in_step = before == line_metrics(patches, HHEA, HEADER_LINE_METRICS);
    for record in mvar.value_records().iter() {
        let record = record?;
        // The tags not listed set gasp sizes, and this app replaces that table.
        let Some(&(_, table, at)) = FIELDS.iter().find(|(tag, ..)| Tag::new(tag) == record.value_tag()) else {
            continue;
        };
        let delta = deltas.rounded(record.delta_set_outer_index(), record.delta_set_inner_index());
        if let Some(table) = patches.table(table)
            && let Some(value) = table.word(at)
        {
            table.set(at, value.saturating_add(delta));
        }
    }
    // MVAR has no tags for the hhea copies. If they matched before, a mismatch would change line spacing between
    // systems that read one table and systems that read the other.
    if in_step {
        let after = line_metrics(patches, OS2, TYPO_LINE_METRICS);
        if let Some(table) = patches.table(HHEA) {
            for (index, value) in after.into_iter().flatten().enumerate() {
                table.set(HEADER_LINE_METRICS + 2 * index, value);
            }
        }
    }
    Ok(())
}

pub fn set_style(patches: &mut Patches, axes: &[Axis]) {
    for axis in axes {
        match &axis.tag.to_be_bytes() {
            b"wght" => patches.set(OS2, 4, ot_round(axis.value.clamp(1.0, 1000.0)) as u16),
            b"wdth" => {
                let class = remap(axis.value.clamp(50.0, 200.0), &WIDTH_CLASSES);
                patches.set(OS2, 6, ot_round(class) as u16);
            }
            b"slnt" => patches.set(POST, 4, Fixed::from_f64(axis.value.clamp(-90.0, 90.0))),
            _ => {}
        }
    }
}
