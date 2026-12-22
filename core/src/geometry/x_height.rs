//! Makes lowercase letters taller or shorter without moving ascenders.

use std::collections::HashSet;

use kurbo::{Point, Vec2};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
use write_fonts::read::tables::gsub::{AlternateSubst, Gsub, LigatureSubst, SingleSubst, SubstitutionSubtables};
use write_fonts::read::{ReadError, TableProvider};
use write_fonts::types::GlyphId;

use super::offset::{edge_shifts, restore_smoothness, shifted, smooth_points};
use super::outlines::Outlines;
use super::strokes::interpolate;
use super::{CannotEdit, Proportions, edit_shapes};
use crate::error::ot_round;
use crate::header::OS2;
use crate::names::stem_of;
use crate::outline::Contour;

/// Features whose results are not lowercase letters even when they replace one.
const NOT_LOWERCASE: [&str; 11] =
    ["smcp", "c2sc", "pcap", "c2pc", "sups", "subs", "sinf", "ordn", "frac", "numr", "dnom"];
/// Share of the x-height from which a contour counts as sitting on top of the letter, such as a dot.
const ON_TOP: f64 = 0.95;
/// Where OS/2 stores the x-height, in versions that have it.
const OS2_X_HEIGHT: usize = 86;

pub fn change(outlines: &mut Outlines, percent: f64) -> Result<(), CannotEdit> {
    let zones = Proportions::of(outlines)?;
    let (x_height, ascender) = (zones.x_height, zones.ascender.max(zones.x_height * 1.15));
    let raised = x_height * percent / 100.0 - x_height;
    let lowercase = lowercase(outlines);
    // Strokes along the baseline and the x-height move as a whole, so only the space between them stretches.
    let rigid = (zones.bar * 1.15).min(x_height * 0.3);
    let overshoot = x_height * 0.04;
    // How far a height moves. Ascenders keep theirs.
    let lift = move |y: f64| interpolate(&[(0.0, 0.0), (x_height, raised), (ascender, 0.0)], y);
    let lowest = |contour: &Contour| contour.points().map(|point| point.y).fold(f64::INFINITY, f64::min);
    let body_top = |contours: &[Contour]| {
        let body = contours.iter().filter(|contour| lowest(contour) < x_height * ON_TOP);
        body.flat_map(Contour::points).map(|point| point.y).reduce(f64::max).unwrap_or(0.0)
    };

    // Composites are read before their parts change, because accents follow the original height of the letter.
    let mut lifts = Vec::new();
    for (glyph, shape) in outlines.shapes.iter().enumerate() {
        if shape.parts().is_empty() {
            continue;
        }
        let top = if lowercase.contains(&glyph) { Some(body_top(&outlines.contours(glyph))) } else { None };
        lifts.extend(shape.parts().iter().map(|part| {
            let on_top = outlines.bounds(part.glyph).is_some_and(|box_| box_.y0 + part.offset.y >= x_height * ON_TOP);
            top.filter(|_| on_top && !lowercase.contains(&part.glyph)).map_or(0.0, lift)
        }));
    }

    edit_shapes(outlines, "x-height", |glyph, contours, strength| {
        if !lowercase.contains(&glyph) {
            return contours.to_vec();
        }
        let top = body_top(contours);
        let mut moves = vec![(0.0, 0.0), (rigid, 0.0), (x_height - rigid, raised), (x_height + overshoot, raised)];
        if top > x_height + overshoot + rigid {
            moves.push(((top - rigid).max(x_height + overshoot + 1.0), lift(top)));
            moves.push((top, lift(top)));
        }
        let stretch = (x_height + strength * raised - 2.0 * rigid) / (x_height - 2.0 * rigid);
        let restored = zones.bar * (1.0 - stretch) / 2.0;
        let edit = |contour: &Contour| {
            if lowest(contour) >= x_height * ON_TOP {
                // Dots and accents drawn into the letter ride on top of it without changing shape.
                return contour.map(|point| point + Vec2::new(0.0, strength * lift(top)));
            }
            let mut shifts = edge_shifts(contour, 0.0, restored);
            for (shift, point) in shifts.iter_mut().zip(contour.points()) {
                if point.y <= rigid || point.y >= x_height - rigid {
                    *shift = Vec2::ZERO;
                }
                shift.y += strength * interpolate(&moves, point.y);
            }
            let mut moved = shifted(contour, &shifts);
            restore_smoothness(&mut moved, &smooth_points(contour));
            moved
        };
        contours.iter().map(edit).collect()
    });

    let mut lifts = lifts.into_iter();
    outlines.move_parts(|part| part.offset.y += lifts.next().unwrap_or(0.0));
    outlines.move_anchors(move |glyph, point| {
        if lowercase.contains(&glyph) { Point::new(point.x, point.y + lift(point.y)) } else { point }
    });
    if let Some(recorded) = outlines.header.word(OS2, OS2_X_HEIGHT).filter(|&recorded| recorded != 0) {
        let changed = ot_round(f64::from(recorded as i16) * percent / 100.0) as i16;
        outlines.header.set(OS2, OS2_X_HEIGHT, changed);
    }
    Ok(())
}

/// Lowercase letters, including alternates that only layout features or glyph names connect to them.
fn lowercase(outlines: &Outlines) -> HashSet<usize> {
    let is_lowercase = |c: &char| c.general_category() == GeneralCategory::LowercaseLetter;
    let mut found: HashSet<usize> =
        outlines.characters.iter().filter(|(c, _)| is_lowercase(c)).map(|(_, &glyph)| glyph).collect();
    let encoded: HashSet<usize> = outlines.characters.values().copied().collect();
    // A damaged table was already refused when the font was read, so nothing is lost by skipping one here.
    let replacements = outlines.font.gsub().and_then(|gsub| replacements(&gsub)).unwrap_or_default();
    let allowed = |glyph: usize| {
        // Damaged tables can refer to glyphs that do not exist.
        let suffixes = outlines.names.get(glyph).map(|name| name.split('.').skip(1));
        !encoded.contains(&glyph)
            && suffixes.is_some_and(|mut suffixes| suffixes.all(|suffix| !NOT_LOWERCASE.contains(&suffix)))
    };
    loop {
        let names: HashSet<&str> = found.iter().map(|&glyph| outlines.names[glyph].as_str()).collect();
        let replaced = replacements.iter().filter(|(old, _)| old.iter().all(|glyph| found.contains(glyph)));
        let named = outlines.names.iter().enumerate().filter(|(_, name)| names.contains(stem_of(name)));
        let added = replaced.map(|(_, new)| *new).chain(named.map(|(glyph, _)| glyph));
        let added: Vec<usize> = added.filter(|&glyph| allowed(glyph) && !found.contains(&glyph)).collect();
        if added.is_empty() {
            return found;
        }
        found.extend(added);
    }
}

/// The glyphs that each substitution replaces, and one that it can put in their place.
type Replacement = (Vec<usize>, usize);

/// Leaves out the table formats that exist only for fonts with more than 65,535 glyphs.
fn replacements(gsub: &Gsub) -> Result<Vec<Replacement>, ReadError> {
    let features = gsub.feature_list()?;
    let mut skipped = HashSet::new();
    for record in features.feature_records() {
        if NOT_LOWERCASE.contains(&record.feature_tag().to_string().as_str()) {
            let feature = record.feature(features.offset_data())?;
            skipped.extend(feature.lookup_list_indices().iter().map(|index| usize::from(index.get())));
        }
    }
    let mut found = Vec::new();
    for (index, lookup) in gsub.lookup_list()?.lookups().iter().enumerate() {
        if skipped.contains(&index) {
            continue;
        }
        match lookup?.subtables()? {
            SubstitutionSubtables::Single(tables) => {
                tables.iter().try_for_each(|table| single(&table?, &mut found))?;
            }
            SubstitutionSubtables::Alternate(tables) => {
                tables.iter().try_for_each(|table| alternate(&table?, &mut found))?;
            }
            SubstitutionSubtables::Ligature(tables) => {
                tables.iter().try_for_each(|table| ligature(&table?, &mut found))?;
            }
            _ => {}
        }
    }
    Ok(found)
}

fn index(glyph: impl Into<GlyphId>) -> usize {
    glyph.into().to_u32() as usize
}

fn single(table: &SingleSubst, found: &mut Vec<Replacement>) -> Result<(), ReadError> {
    match table {
        SingleSubst::Format1(table) => {
            let delta = isize::from(table.delta_glyph_id());
            let new = |old: usize| (old as isize + delta).rem_euclid(1 << 16) as usize;
            found.extend(table.coverage()?.iter().map(index).map(|old| (vec![old], new(old))));
        }
        SingleSubst::Format2(table) => {
            let new = table.substitute_glyph_ids().iter().map(|new| index(new.get()));
            found.extend(table.coverage()?.iter().map(|old| vec![index(old)]).zip(new));
        }
        _ => {}
    }
    Ok(())
}

fn alternate(table: &AlternateSubst, found: &mut Vec<Replacement>) -> Result<(), ReadError> {
    if let AlternateSubst::Format1(table) = table {
        for (old, set) in table.coverage()?.iter().zip(table.alternate_sets().iter()) {
            let set = set?;
            found.extend(set.alternate_glyph_ids().iter().map(|new| (vec![index(old)], index(new.get()))));
        }
    }
    Ok(())
}

fn ligature(table: &LigatureSubst, found: &mut Vec<Replacement>) -> Result<(), ReadError> {
    if let LigatureSubst::Format1(table) = table {
        for (first, set) in table.coverage()?.iter().zip(table.ligature_sets().iter()) {
            for ligature in set?.ligatures().iter() {
                let ligature = ligature?;
                let rest = ligature.component_glyph_ids().iter().map(|part| index(part.get()));
                found.push((std::iter::once(index(first)).chain(rest).collect(), index(ligature.ligature_glyph())));
            }
        }
    }
    Ok(())
}
