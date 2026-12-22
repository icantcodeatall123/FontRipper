//! Removes the names of axes and presets that a static font no longer has.

use std::collections::BTreeSet;

use write_fonts::FontBuilder;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::read::tables::fvar::Fvar;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::tables::stat::{AxisValue, Stat};
use write_fonts::types::{NameId, Tag};

use super::Axis;
use crate::error::{Result, optional};
use crate::names::{FIRST_LABEL, Names};

pub fn instantiate(font: &FontRef, fvar: &Fvar, axes: &[Axis], builder: &mut FontBuilder) -> Result<()> {
    let mut unused: BTreeSet<NameId> = fvar.axes()?.iter().map(|axis| axis.axis_name_id()).collect();
    for instance in fvar.instances()?.iter() {
        let instance = instance?;
        unused.insert(instance.subfamily_name_id);
        unused.extend(instance.post_script_name_id);
    }
    if let Some(stat) = optional(font.stat())? {
        let mut stat: Stat = stat.to_owned_table();
        unused.extend(stat_names(&stat));
        keep_chosen_values(&mut stat, axes);
        for used in stat_names(&stat) {
            unused.remove(&used);
        }
        builder.add_table(&stat)?;
    }
    let mut names = Names::read(font)?;
    names.records.retain(|record| record.id < FIRST_LABEL || !unused.contains(&NameId::new(record.id)));
    builder.add_raw(Tag::new(b"name"), names.write()?);
    Ok(())
}

fn stat_names(stat: &Stat) -> BTreeSet<NameId> {
    let axes = stat.design_axes.iter().map(|axis| axis.axis_name_id);
    let values = stat.offset_to_axis_values.iter().flat_map(|values| values.iter()).map(|value| match &**value {
        AxisValue::Format1(value) => value.value_name_id,
        AxisValue::Format2(value) => value.value_name_id,
        AxisValue::Format3(value) => value.value_name_id,
        AxisValue::Format4(value) => value.value_name_id,
    });
    axes.chain(values).chain(stat.elided_fallback_name_id).collect()
}

fn keep_chosen_values(stat: &mut Stat, axes: &[Axis]) {
    let tags: Vec<Tag> = stat.design_axes.iter().map(|axis| axis.axis_tag).collect();
    let chosen = |index: u16, value: f64| {
        let axis = tags.get(usize::from(index)).and_then(|tag| axes.iter().find(|axis| axis.tag == *tag));
        axis.is_none_or(|axis| axis.value == value)
    };
    let Some(values) = stat.offset_to_axis_values.as_mut() else {
        return;
    };
    values.retain(|value| match &**value {
        AxisValue::Format1(value) => chosen(value.axis_index, value.value.to_f64()),
        AxisValue::Format2(value) => chosen(value.axis_index, value.nominal_value.to_f64()),
        AxisValue::Format3(value) => chosen(value.axis_index, value.value.to_f64()),
        AxisValue::Format4(value) => value.axis_values.iter().all(|part| chosen(part.axis_index, part.value.to_f64())),
    });
    if values.is_empty() {
        stat.offset_to_axis_values.clear();
    }
}
