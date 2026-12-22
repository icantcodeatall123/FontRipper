//! Applies the chosen point to kerning, mark anchors, ligature carets, and feature substitutions.

use write_fonts::FontBuilder;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::read::tables::gpos::ValueFormat;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::tables::gdef::{CaretValue, Gdef};
use write_fonts::tables::gpos::{AnchorTable, Gpos, ValueRecord};
use write_fonts::tables::gsub::Gsub;
use write_fonts::tables::layout::{Condition, DeviceOrVariationIndex, FeatureList, FeatureVariations};
use write_fonts::types::{GlyphId, Tag};

use super::{Axis, ItemDeltas};
use crate::error::{FontError, Result, optional};
use crate::layout::{GDEF, GPOS, Visitor, visit};

const GSUB: Tag = Tag::new(b"GSUB");

pub fn instantiate(font: &FontRef, axes: &[Axis], builder: &mut FontBuilder) -> Result<()> {
    let gdef = optional(font.gdef())?;
    let store = gdef.as_ref().and_then(|gdef| gdef.item_var_store()).transpose()?;
    let deltas = store.map(|store| ItemDeltas::new(store, axes)).transpose()?;

    if let (Some(gdef), Some(deltas)) = (gdef, &deltas) {
        let mut gdef: Gdef = gdef.to_owned_table();
        if gdef.lig_caret_list2.is_some() {
            return Err(FontError::Unsupported(GDEF));
        }
        gdef.item_var_store.clear();
        for glyph in gdef.lig_caret_list.iter_mut().flat_map(|list| &mut list.lig_glyphs) {
            for caret in &mut glyph.caret_values {
                if let CaretValue::Format3(varying) = &**caret {
                    let moved = varying.coordinate.saturating_add(change(deltas, Some(&varying.device)));
                    **caret = CaretValue::format_1(moved);
                }
            }
        }
        builder.add_table(&gdef)?;
    }

    if let Some(gsub) = optional(font.gsub())?
        && gsub.feature_variations().is_some()
    {
        let mut gsub: Gsub = gsub.to_owned_table();
        let variations = gsub.feature_variations.take();
        apply_feature_variations(GSUB, variations, gsub.feature_list.as_mut(), axes, deltas.as_ref())?;
        builder.add_table(&gsub)?;
    }

    if let Some(gpos) = optional(font.gpos())?
        && (deltas.is_some() || gpos.feature_variations().is_some())
    {
        let mut gpos: Gpos = gpos.to_owned_table();
        let variations = gpos.feature_variations.take();
        apply_feature_variations(GPOS, variations, gpos.feature_list.as_mut(), axes, deltas.as_ref())?;
        if let Some(deltas) = &deltas {
            visit(&mut gpos, &mut Fixed(deltas))?;
        }
        builder.add_table(&gpos)?;
    }
    Ok(())
}

fn apply_feature_variations(
    table: Tag,
    variations: Option<Box<FeatureVariations>>,
    features: Option<&mut FeatureList>,
    axes: &[Axis],
    deltas: Option<&ItemDeltas>,
) -> Result<()> {
    let (Some(variations), Some(features)) = (variations, features) else {
        return Ok(());
    };
    if variations.lookup_variation_records.is_some_and(|records| !records.is_empty()) {
        return Err(FontError::Unsupported(table));
    }
    // Only the first match counts, even when it substitutes nothing.
    let matching = variations.feature_variation_records.into_iter().find(|record| {
        let conditions = record.condition_set.iter().flat_map(|set| &set.conditions);
        conditions.into_iter().all(|condition| holds(condition, axes, deltas))
    });
    let Some(replacements) = matching.and_then(|record| record.feature_table_substitution.into_inner()) else {
        return Ok(());
    };
    for replacement in replacements.substitutions {
        if let Some(record) = features.feature_records.get_mut(usize::from(replacement.feature_index)) {
            record.feature = replacement.alternate_feature.into_inner().into();
        }
    }
    Ok(())
}

fn holds(condition: &Condition, axes: &[Axis], deltas: Option<&ItemDeltas>) -> bool {
    match condition {
        Condition::Format1AxisRange(range) => axes.get(usize::from(range.axis_index)).is_some_and(|axis| {
            let (low, high) = (range.filter_range_min_value.to_f32(), range.filter_range_max_value.to_f32());
            (f64::from(low)..=f64::from(high)).contains(&axis.normalized)
        }),
        Condition::Format2VariableValue(value) => {
            let change =
                deltas.map_or(0.0, |deltas| deltas.exact((value.var_index >> 16) as u16, value.var_index as u16));
            f64::from(value.default_value) + change > 0.0
        }
        Condition::Format3And(all) => all.conditions.iter().all(|condition| holds(condition, axes, deltas)),
        Condition::Format4Or(any) => any.conditions.iter().any(|condition| holds(condition, axes, deltas)),
        Condition::Format5Negate(not) => !holds(&not.condition, axes, deltas),
    }
}

struct Fixed<'a>(&'a ItemDeltas<'a>);

impl Visitor for Fixed<'_> {
    fn anchor(&mut self, _: GlyphId, anchor: &mut AnchorTable) {
        fix(anchor, self.0);
    }

    fn value(&mut self, value: &mut ValueRecord) {
        settle(value, self.0);
    }
}

/// Pixel-size adjustments count as no change: they are hints, and hints are dropped.
fn change(deltas: &ItemDeltas, device: Option<&DeviceOrVariationIndex>) -> i16 {
    match device {
        Some(DeviceOrVariationIndex::VariationIndex(index)) => {
            deltas.rounded(index.delta_set_outer_index, index.delta_set_inner_index)
        }
        _ => 0,
    }
}

fn fix(anchor: &mut AnchorTable, deltas: &ItemDeltas) {
    if let AnchorTable::Format3(varying) = anchor {
        *anchor = AnchorTable::format_1(
            varying.x_coordinate.saturating_add(change(deltas, varying.x_device.as_ref())),
            varying.y_coordinate.saturating_add(change(deltas, varying.y_device.as_ref())),
        );
    }
}

fn settle(value: &mut ValueRecord, deltas: &ItemDeltas) {
    let add = |fixed: Option<i16>, device: Option<&DeviceOrVariationIndex>| match (fixed, device) {
        (None, None) => None,
        (fixed, device) => Some(fixed.unwrap_or(0).saturating_add(change(deltas, device))),
    };
    let mut settled = ValueRecord::new();
    settled.x_placement = add(value.x_placement, value.x_placement_device.as_ref());
    settled.y_placement = add(value.y_placement, value.y_placement_device.as_ref());
    settled.x_advance = add(value.x_advance, value.x_advance_device.as_ref());
    settled.y_advance = add(value.y_advance, value.y_advance_device.as_ref());
    // Every record in a subtable must have the same fields, so a varying field counts even where this record has none.
    // The device flags sit four bits above the values they adjust.
    let fields = value.format().bits();
    settled.set_explicit_value_format(ValueFormat::from_bits_truncate((fields | fields >> 4) & 0x0F));
    *value = settled;
}
