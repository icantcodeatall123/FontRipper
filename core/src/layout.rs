//! Reaches every position and distance in the kerning, mark, and caret tables.

use write_fonts::FontBuilder;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::tables::gdef::{CaretValue, Gdef};
use write_fonts::tables::gpos::{
    AnchorTable, CursivePos, ExtensionSubtable, Gpos, MarkArray, MarkBasePos, MarkLigPos, MarkMarkPos, PairPos,
    PositionLookup, SinglePos, ValueRecord,
};
use write_fonts::tables::layout::CoverageTable;
use write_fonts::types::{GlyphId, Tag};

use crate::error::{FontError, Result, optional, ot_round};

pub const GDEF: Tag = Tag::new(b"GDEF");
pub const GPOS: Tag = Tag::new(b"GPOS");
const KERN: Tag = Tag::new(b"kern");

pub trait Visitor {
    /// A point on a glyph where marks or neighboring letters attach.
    fn anchor(&mut self, glyph: GlyphId, anchor: &mut AnchorTable);
    /// A change to the space around a glyph, such as kerning.
    fn value(&mut self, value: &mut ValueRecord);
}

pub fn visit(gpos: &mut Gpos, visitor: &mut impl Visitor) -> Result<()> {
    if gpos.lookup_list2.is_some() {
        return Err(FontError::Unsupported(GPOS));
    }
    gpos.lookup_list.iter_mut().flat_map(|list| &mut list.lookups).try_for_each(|lookup| visit_lookup(lookup, visitor))
}

fn visit_lookup(lookup: &mut PositionLookup, visitor: &mut impl Visitor) -> Result<()> {
    match lookup {
        PositionLookup::Single(lookup) => lookup.subtables.iter_mut().try_for_each(|table| single(table, visitor)),
        PositionLookup::Pair(lookup) => lookup.subtables.iter_mut().try_for_each(|table| pair(table, visitor)),
        PositionLookup::Cursive(lookup) => lookup.subtables.iter_mut().try_for_each(|table| cursive(table, visitor)),
        PositionLookup::MarkToBase(lookup) => lookup.subtables.iter_mut().try_for_each(|table| base(table, visitor)),
        PositionLookup::MarkToLig(lookup) => lookup.subtables.iter_mut().try_for_each(|table| ligature(table, visitor)),
        PositionLookup::MarkToMark(lookup) => lookup.subtables.iter_mut().try_for_each(|table| mark(table, visitor)),
        PositionLookup::Extension(lookup) => lookup.subtables.iter_mut().try_for_each(|table| match &mut **table {
            ExtensionSubtable::Single(table) => single(&mut table.extension, visitor),
            ExtensionSubtable::Pair(table) => pair(&mut table.extension, visitor),
            ExtensionSubtable::Cursive(table) => cursive(&mut table.extension, visitor),
            ExtensionSubtable::MarkToBase(table) => base(&mut table.extension, visitor),
            ExtensionSubtable::MarkToLig(table) => ligature(&mut table.extension, visitor),
            ExtensionSubtable::MarkToMark(table) => mark(&mut table.extension, visitor),
            ExtensionSubtable::Contextual(_) | ExtensionSubtable::ChainContextual(_) => Ok(()),
        }),
        // These only point at other lookups.
        PositionLookup::Contextual(_) | PositionLookup::ChainContextual(_) => Ok(()),
    }
}

/// The formats these reject exist only for fonts with more than 65,535 glyphs.
fn single(table: &mut SinglePos, visitor: &mut impl Visitor) -> Result<()> {
    match table {
        SinglePos::Format1(table) => visitor.value(&mut table.value_record),
        SinglePos::Format2(table) => table.value_records.iter_mut().for_each(|value| visitor.value(value)),
        SinglePos::Format3(_) | SinglePos::Format4(_) => return Err(FontError::Unsupported(GPOS)),
    }
    Ok(())
}

fn pair(table: &mut PairPos, visitor: &mut impl Visitor) -> Result<()> {
    match table {
        PairPos::Format1(table) => {
            for record in table.pair_sets.iter_mut().flat_map(|set| &mut set.pair_value_records) {
                visitor.value(&mut record.value_record1);
                visitor.value(&mut record.value_record2);
            }
        }
        PairPos::Format2(table) => {
            for record in table.class1_records.iter_mut().flat_map(|row| &mut row.class2_records) {
                visitor.value(&mut record.value_record1);
                visitor.value(&mut record.value_record2);
            }
        }
        PairPos::Format3(_) | PairPos::Format4(_) => return Err(FontError::Unsupported(GPOS)),
    }
    Ok(())
}

fn cursive(table: &mut CursivePos, visitor: &mut impl Visitor) -> Result<()> {
    let CursivePos::Format1(table) = table else {
        return Err(FontError::Unsupported(GPOS));
    };
    for (glyph, record) in table.coverage.iter().zip(&mut table.entry_exit_record) {
        for anchor in [&mut record.entry_anchor, &mut record.exit_anchor] {
            anchor.iter_mut().for_each(|anchor| visitor.anchor(glyph, anchor));
        }
    }
    Ok(())
}

fn base(table: &mut MarkBasePos, visitor: &mut impl Visitor) -> Result<()> {
    let MarkBasePos::Format1(table) = table else {
        return Err(FontError::Unsupported(GPOS));
    };
    marks(&table.mark_coverage, &mut table.mark_array, visitor);
    for (glyph, record) in table.base_coverage.iter().zip(&mut table.base_array.base_records) {
        let anchors = record.base_anchors.iter_mut().flat_map(|anchor| anchor.iter_mut());
        anchors.for_each(|anchor| visitor.anchor(glyph, anchor));
    }
    Ok(())
}

fn ligature(table: &mut MarkLigPos, visitor: &mut impl Visitor) -> Result<()> {
    let MarkLigPos::Format1(table) = table else {
        return Err(FontError::Unsupported(GPOS));
    };
    marks(&table.mark_coverage, &mut table.mark_array, visitor);
    for (glyph, attach) in table.ligature_coverage.iter().zip(&mut table.ligature_array.ligature_attaches) {
        let anchors = attach.component_records.iter_mut().flat_map(|part| &mut part.ligature_anchors);
        anchors.flat_map(|anchor| anchor.iter_mut()).for_each(|anchor| visitor.anchor(glyph, anchor));
    }
    Ok(())
}

fn mark(table: &mut MarkMarkPos, visitor: &mut impl Visitor) -> Result<()> {
    let MarkMarkPos::Format1(table) = table else {
        return Err(FontError::Unsupported(GPOS));
    };
    marks(&table.mark1_coverage, &mut table.mark1_array, visitor);
    for (glyph, record) in table.mark2_coverage.iter().zip(&mut table.mark2_array.mark2_records) {
        let anchors = record.mark2_anchors.iter_mut().flat_map(|anchor| anchor.iter_mut());
        anchors.for_each(|anchor| visitor.anchor(glyph, anchor));
    }
    Ok(())
}

fn marks(coverage: &CoverageTable, array: &mut MarkArray, visitor: &mut impl Visitor) {
    for (glyph, record) in coverage.iter().zip(&mut array.mark_records) {
        visitor.anchor(glyph, &mut record.mark_anchor);
    }
}

/// Where a point on a glyph ends up.
pub type Move<'a> = dyn Fn(GlyphId, f64, f64) -> (f64, f64) + 'a;

struct Edited<'a> {
    place: &'a Move<'a>,
    spacing: f64,
}

impl Visitor for Edited<'_> {
    fn anchor(&mut self, glyph: GlyphId, anchor: &mut AnchorTable) {
        let (x, y) = match anchor {
            AnchorTable::Format1(anchor) => (anchor.x_coordinate, anchor.y_coordinate),
            AnchorTable::Format2(anchor) => (anchor.x_coordinate, anchor.y_coordinate),
            AnchorTable::Format3(anchor) => (anchor.x_coordinate, anchor.y_coordinate),
        };
        let (x, y) = (self.place)(glyph, x.into(), y.into());
        // The other formats add a point number or pixel-size adjustments, which are wrong for changed outlines.
        *anchor = AnchorTable::format_1(ot_round(x) as i16, ot_round(y) as i16);
    }

    fn value(&mut self, value: &mut ValueRecord) {
        for distance in [&mut value.x_placement, &mut value.x_advance].into_iter().flatten() {
            *distance = ot_round(f64::from(*distance) * self.spacing) as i16;
        }
    }
}

/// Makes anchors and carets follow edited outlines, and scales kerning.
pub fn follow_outlines(font: &FontRef, place: &Move, spacing: f64, builder: &mut FontBuilder) -> Result<()> {
    if let Some(gpos) = optional(font.gpos())? {
        let mut gpos: Gpos = gpos.to_owned_table();
        visit(&mut gpos, &mut Edited { place, spacing })?;
        builder.add_table(&gpos)?;
    }
    change_carets(font, builder, |glyph, caret| match caret {
        CaretValue::Format1(caret) => Some(place(glyph, caret.coordinate.into(), 0.0).0),
        CaretValue::Format3(caret) => Some(place(glyph, caret.coordinate.into(), 0.0).0),
        CaretValue::Format2(_) => None,
    })?;
    if spacing != 1.0
        && let Some(kern) = font.table_data(KERN)
    {
        builder.add_raw(KERN, scaled_kern(kern.as_bytes(), spacing));
    }
    Ok(())
}

/// Replaces anchors and carets that name point numbers, which stop being right once outlines change, with positions.
pub fn settle_points(
    font: &FontRef,
    builder: &mut FontBuilder,
    point_x: impl Fn(GlyphId, u16) -> Option<f64>,
) -> Result<()> {
    struct Settled(bool);
    impl Visitor for Settled {
        fn anchor(&mut self, _: GlyphId, anchor: &mut AnchorTable) {
            if let AnchorTable::Format2(named) = anchor {
                *anchor = AnchorTable::format_1(named.x_coordinate, named.y_coordinate);
                self.0 = true;
            }
        }
        fn value(&mut self, _: &mut ValueRecord) {}
    }
    if let Some(gpos) = optional(font.gpos())? {
        let mut gpos: Gpos = gpos.to_owned_table();
        let mut settled = Settled(false);
        visit(&mut gpos, &mut settled)?;
        if settled.0 {
            builder.add_table(&gpos)?;
        }
    }
    change_carets(font, builder, |glyph, caret| match caret {
        CaretValue::Format2(caret) => point_x(glyph, caret.caret_value_point_index),
        _ => None,
    })
}

/// Puts carets at the positions that `place` returns, and leaves the others alone.
fn change_carets(
    font: &FontRef,
    builder: &mut FontBuilder,
    place: impl Fn(GlyphId, &CaretValue) -> Option<f64>,
) -> Result<()> {
    let Some(gdef) = optional(font.gdef())? else {
        return Ok(());
    };
    let mut gdef: Gdef = gdef.to_owned_table();
    let mut changed = false;
    if let Some(list) = gdef.lig_caret_list.as_mut() {
        for (glyph, carets) in list.coverage.iter().zip(&mut list.lig_glyphs) {
            for caret in &mut carets.caret_values {
                if let Some(x) = place(glyph, caret) {
                    **caret = CaretValue::format_1(ot_round(x) as i16);
                    changed = true;
                }
            }
        }
    }
    if changed {
        builder.add_table(&gdef)?;
    }
    Ok(())
}

/// Scales the pairs of the older kerning table in place. Only its first format is common enough to support, and it is
/// the only one that Windows reads.
fn scaled_kern(table: &[u8], scale: f64) -> Vec<u8> {
    let mut scaled = table.to_vec();
    let word = |at: usize| table.get(at..at + 2).map(|bytes| usize::from(u16::from_be_bytes([bytes[0], bytes[1]])));
    // Apple's version has longer headers. The upper half of its 32-bit length is always 0 in practice.
    let apple = word(0) == Some(1);
    let (mut start, header, count) = if apple { (8, 8, word(6)) } else { (4, 6, word(2)) };
    for _ in 0..count.unwrap_or(0) {
        let (Some(length), Some(coverage)) = (word(start + 2), word(start + 4)) else {
            break;
        };
        let format = if apple { coverage & 0xFF } else { coverage >> 8 };
        let mut end = start + length;
        if format == 0 {
            let pairs = word(start + header).unwrap_or(0);
            let first = start + header + 8;
            for at in (0..pairs).map(|pair| first + 6 * pair + 4) {
                if let Some(value) = word(at) {
                    let value = ot_round(f64::from(value as u16 as i16) * scale) as i16;
                    scaled[at..at + 2].copy_from_slice(&value.to_be_bytes());
                }
            }
            // Tables with more than about 10,000 pairs do not fit the length field, so it wraps around.
            end = end.max(first + 6 * pairs);
        }
        start = end.max(start + header);
    }
    scaled
}

#[cfg(test)]
mod tests {
    use super::scaled_kern;

    #[test]
    fn both_versions_of_the_old_kerning_table_scale() {
        let words = |words: &[i16]| words.iter().flat_map(|word| word.to_be_bytes()).collect::<Vec<u8>>();
        // Each has a subtable in another format first, which stays the same.
        let windows = |a, b| words(&[0, 2, 0, 8, 0x0200, 7, 0, 26, 1, 2, 0, 0, 0, 4, 5, a, 4, 6, b]);
        let apple = |a, b| words(&[1, 0, 0, 2, 0, 10, 2, 0, 7, 0, 28, 0, 0, 2, 0, 0, 0, 4, 5, a, 4, 6, b]);
        assert_eq!(scaled_kern(&windows(-100, 51), 0.5), windows(-50, 26));
        assert_eq!(scaled_kern(&apple(-100, 51), 0.5), apple(-50, 26));
        assert_eq!(scaled_kern(&windows(-100, 51)[..30], 0.5).len(), 30);
    }
}
