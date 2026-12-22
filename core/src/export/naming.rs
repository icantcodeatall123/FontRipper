//! Gives an edited font its own identity while keeping the base font's legal notices.

use std::collections::BTreeSet;

use write_fonts::FontBuilder;
use write_fonts::read::tables::layout::{FeatureList, FeatureParams};
use write_fonts::read::{FontRef, ReadError, TableProvider};
use write_fonts::types::{Fixed, Tag};

use crate::base::Base;
use crate::error::{Result, optional};
use crate::file::{add_header_tables, copy_rest};
use crate::header::{HEAD, OS2, Patches};
use crate::names::{COPYRIGHT, FIRST_LABEL, LICENSE, LICENSE_URL, Names, TRADEMARK, WINDOWS};
use crate::recipe::OutputName;

const MANUFACTURER: u16 = 8;
const DESIGNER: u16 = 9;
const VENDOR_URL: u16 = 11;
const DESIGNER_URL: u16 = 12;
const PRESERVED: [u16; 8] =
    [COPYRIGHT, TRADEMARK, MANUFACTURER, DESIGNER, VENDOR_URL, DESIGNER_URL, LICENSE, LICENSE_URL];
const LINKED_STYLES: [&str; 4] = ["Regular", "Italic", "Bold", "Bold Italic"];

const FS_SELECTION: usize = 62;
const FS_ITALIC: u16 = 1 << 0;
const FS_BOLD: u16 = 1 << 5;
const FS_REGULAR: u16 = 1 << 6;
const VENDOR: usize = 58;
const WIN_ASCENT: usize = 74;
const WIN_DESCENT: usize = 76;
const FONT_REVISION: usize = 4;
const MAC_STYLE: usize = 44;
const MAC_BOLD: u16 = 1 << 0;
const MAC_ITALIC: u16 = 1 << 1;

pub fn postscript_name(output: &OutputName) -> String {
    let plain = |text: &str| text.chars().filter(char::is_ascii_alphanumeric).collect::<String>();
    format!("{}-{}", plain(&output.family), plain(&standard(&output.style)))
}

/// Returns the finished font and the changes made to its line spacing, for the font log.
pub fn finish(data: &[u8], base: &Base, output: &OutputName, digest: &str) -> Result<(Vec<u8>, Vec<String>)> {
    let font = FontRef::new(data)?;
    let mut patches = Patches::new(&font)?;
    let changes = fit_windows_metrics(&mut patches, &font)?;
    set_style(&mut patches, output);

    let mut builder = FontBuilder::new();
    builder.add_raw(Tag::new(b"name"), rename(&font, base, output, digest)?);
    add_header_tables(&mut builder, patches);
    // STAT describes the base family's axes.
    copy_rest(&mut builder, &font, &[b"STAT"])?;
    Ok((builder.build(), changes))
}

fn rename(font: &FontRef, base: &Base, output: &OutputName, digest: &str) -> Result<Vec<u8>> {
    let mut names = Names::read(font)?;
    let on_windows: BTreeSet<u16> =
        names.records.iter().filter(|record| record.platform == WINDOWS).map(|record| record.id).collect();
    let elsewhere: BTreeSet<u16> =
        names.records.iter().map(|record| record.id).filter(|id| !on_windows.contains(id)).collect();
    for id in elsewhere {
        if let Some(text) = names.best(id) {
            names.set(id, &text);
        }
    }
    let labels = labels(font)?;
    names.records.retain(|record| {
        let wanted = PRESERVED.contains(&record.id) || record.id >= FIRST_LABEL && labels.contains(&record.id);
        record.platform == WINDOWS && wanted
    });

    let (family, style, version) = (&output.family, standard(&output.style), &output.version);
    let postscript = postscript_name(output);
    names.set(3, &format!("{version};{postscript};{}", &digest[..16]));
    names.set(4, &format!("{family} {style}"));
    names.set(5, &format!("Version {version}"));
    names.set(6, &postscript);
    names.set(10, &format!("Modified version of {}. See FONTLOG.txt for changes.", base.family));
    if LINKED_STYLES.contains(&style.as_str()) {
        names.set(1, family);
        names.set(2, &style);
    } else {
        let upright: Vec<String> = words(&style).into_iter().filter(|word| !is_italic(word)).collect();
        names.set(1, &format!("{family} {}", upright.join(" ")));
        names.set(2, if words(&style).iter().any(|word| is_italic(word)) { "Italic" } else { "Regular" });
        names.set(16, family);
        names.set(17, &style);
    }
    names.write()
}

fn set_style(patches: &mut Patches, output: &OutputName) {
    let style = standard(&output.style);
    let italic = words(&style).iter().any(|word| is_italic(word));
    let bold = ["Bold", "Bold Italic"].contains(&style.as_str());

    let flag = |on: bool, bit: u16| if on { bit } else { 0 };
    let selected = match flag(italic, FS_ITALIC) | flag(bold, FS_BOLD) {
        0 => FS_REGULAR,
        styled => styled,
    };
    let others = patches.word(OS2, FS_SELECTION).unwrap_or(0) & !(FS_ITALIC | FS_BOLD | FS_REGULAR);
    patches.set(OS2, FS_SELECTION, others | selected);
    patches.set(HEAD, MAC_STYLE, flag(bold, MAC_BOLD) | flag(italic, MAC_ITALIC));
    patches.set(HEAD, FONT_REVISION, Fixed::from_f64(output.version.parse().unwrap_or(1.0)));
    // The base foundry did not make this font, so it should not carry their vendor ID.
    patches.set(OS2, VENDOR, *b"NONE");
}

/// Raises the Windows clipping bounds where glyphs would be cut off.
fn fit_windows_metrics(patches: &mut Patches, font: &FontRef) -> Result<Vec<String>> {
    let head = font.head()?;
    let mut changes = Vec::new();
    let needs =
        [("usWinAscent", WIN_ASCENT, i32::from(head.y_max())), ("usWinDescent", WIN_DESCENT, -i32::from(head.y_min()))];
    for (name, at, needed) in needs {
        let current = patches.word(OS2, at).unwrap_or(0);
        if let Ok(needed) = u16::try_from(needed)
            && needed > current
        {
            patches.set(OS2, at, needed);
            changes
                .push(format!("Raised {name} from {current} to {needed} so tall glyphs are not clipped on Windows."));
        }
    }
    Ok(changes)
}

/// People also write "BoldItalic" or "bold italic", but apps link styles only by their exact names.
fn standard(style: &str) -> String {
    let lower = |words: Vec<String>| words.iter().map(|word| word.to_lowercase()).collect::<Vec<_>>();
    let wanted = lower(words(style));
    let linked = LINKED_STYLES.into_iter().find(|name| lower(words(name)) == wanted);
    linked.unwrap_or(style).to_owned()
}

fn is_italic(word: &str) -> bool {
    word.eq_ignore_ascii_case("italic")
}

/// Splits at spaces and around "italic", which people often attach to the weight.
fn words(style: &str) -> Vec<String> {
    let mut spaced = style.to_owned();
    if let Some(at) = style.to_ascii_lowercase().find("italic") {
        spaced.insert(at + "italic".len(), ' ');
        spaced.insert(at, ' ');
    }
    spaced.split_whitespace().map(str::to_owned).collect()
}

/// The name IDs that layout features and color palettes show in menus.
fn labels(font: &FontRef) -> Result<BTreeSet<u16>> {
    let mut used = BTreeSet::new();
    if let Some(gsub) = optional(font.gsub())? {
        feature_labels(&gsub.feature_list()?, &mut used)?;
    }
    if let Some(gpos) = optional(font.gpos())? {
        feature_labels(&gpos.feature_list()?, &mut used)?;
    }
    if let Some(cpal) = optional(font.cpal())? {
        for labels in [cpal.palette_labels_array(), cpal.palette_entry_labels_array()].into_iter().flatten() {
            used.extend(labels?.iter().map(|id| id.get().to_u16()));
        }
    }
    Ok(used)
}

fn feature_labels(features: &FeatureList, used: &mut BTreeSet<u16>) -> std::result::Result<(), ReadError> {
    for record in features.feature_records() {
        match record.feature(features.offset_data())?.feature_params().transpose()? {
            Some(FeatureParams::Size(size)) => {
                used.insert(size.name_entry());
            }
            Some(FeatureParams::StylisticSet(set)) => {
                used.insert(set.ui_name_id().to_u16());
            }
            Some(FeatureParams::CharacterVariant(variant)) => {
                used.insert(variant.feat_ui_label_name_id().to_u16());
                used.insert(variant.feat_ui_tooltip_text_name_id().to_u16());
                used.insert(variant.sample_text_name_id().to_u16());
                let first = variant.first_param_ui_label_name_id().to_u16();
                used.extend(first..first.saturating_add(variant.num_named_parameters()));
            }
            None => {}
        }
    }
    Ok(())
}
