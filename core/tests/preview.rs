//! Checks what the interface gets to show: descriptions, glyph lists, and preview fonts.

mod common;

use std::collections::BTreeMap;

use common::{for_each_font, letter, named, recipe};
use fontripper_core::base::Base;
use fontripper_core::catalog;
use fontripper_core::editing::{EditError, edited_font};
use fontripper_core::licensing::{Attestation, evaluate};
use fontripper_core::preview::{GLYPH_CODE_BASE, Previews, describe, glyph_list, preview_font};
use fontripper_core::recipe::Step;
use skrifa::MetadataProvider;
use skrifa::instance::Location;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::types::Tag;

fn bundled(id: &str) -> Base {
    Base::from_catalog(catalog::entry(id).unwrap())
}

fn table(data: &[u8], tag: &[u8; 4]) -> Vec<u8> {
    FontRef::new(data).unwrap().table_data(Tag::new(tag)).unwrap().as_bytes().to_vec()
}

#[test]
fn preview_fonts_reach_every_glyph_and_change_no_outline() {
    for_each_font(|entry| {
        let preview = preview_font(&Base::from_catalog(entry)).unwrap();
        let (original, mapped) = (FontRef::new(entry.font()).unwrap(), FontRef::new(&preview).unwrap());
        for glyph in 0..u32::from(original.maxp().unwrap().num_glyphs()) {
            // Fonts cannot point to glyph 0, but browsers draw it for any character without a glyph.
            let found = mapped.charmap().map(GLYPH_CODE_BASE + glyph).map_or(0, |found| found.to_u32());
            assert_eq!(found, glyph, "{}", entry.id);
        }
        for (code, glyph) in original.charmap().mappings() {
            assert_eq!(mapped.charmap().map(code), Some(glyph), "{} U+{code:04X}", entry.id);
        }
        for tag in [b"glyf", b"gvar", b"hmtx"] {
            assert_eq!(table(&preview, tag), table(entry.font(), tag), "{}", entry.id);
        }
    });
}

#[test]
fn glyph_lists_are_complete_and_grouped() {
    let glyphs = glyph_list(&bundled("bitter")).unwrap();
    let count = FontRef::new(&bundled("bitter").data).unwrap().maxp().unwrap().num_glyphs();
    assert!(glyphs.iter().map(|glyph| glyph.index).eq(0..usize::from(count)));
    let expected = [
        ('A', "Uppercase", "Latin capital letter A"),
        ('a', "Lowercase", "Latin small letter a"),
        ('1', "Figures", "Digit one"),
        ('&', "Punctuation and symbols", "Ampersand"),
        ('À', "Uppercase", "Latin capital letter A with grave"),
        ('Æ', "Uppercase", "Latin capital letter AE"),
        ('\u{301}', "Marks", "Combining acute accent"),
    ];
    for (c, group, label) in expected {
        let found = glyphs.iter().find(|glyph| glyph.codepoint == Some(c.into())).unwrap();
        assert_eq!((found.group, found.label.as_str()), (group, label));
    }
    let unencoded = |glyph: &&fontripper_core::preview::Glyph| glyph.codepoint.is_none();
    assert!(glyphs.iter().any(|glyph| glyph.codepoint.is_none()));
    assert!(glyphs.iter().filter(unencoded).all(|glyph| glyph.group == "Alternates and unencoded"));
}

#[test]
fn descriptions_start_at_the_regular_weight() {
    let bitter = describe(&bundled("bitter")).unwrap();
    let weight = bitter.axes.iter().find(|axis| axis.tag == "wght").unwrap();
    assert_eq!((weight.name.as_str(), weight.default, weight.start), ("Weight", 100.0, 400.0));
    assert_eq!((bitter.basis, bitter.style_class), ("catalog", Some("slab")));
    assert_eq!(bitter.edits, ["width", "contrast", "x_height", "slant", "round", "tracking"]);
    assert_eq!(describe(&bundled("roboto-flex")).unwrap().edits, ["round", "tracking"]);
}

#[test]
fn added_fonts_are_described_even_without_basic_letters() {
    let data = named(&[(0, "Copyright 2024 Me"), (1, "House Sans")]);
    let approval = evaluate(&data, false, Some(Attestation::Owner)).unwrap();
    let described = describe(&Base::from_upload(data, approval, None).unwrap()).unwrap();
    assert_eq!((described.family.as_str(), described.basis), ("House Sans", "attestation"));
    assert!(described.style_class.is_none() && described.source_url.is_none() && described.measurements.is_none());
    // The names of its axes are missing, so their tags stand in.
    assert!(!described.axes.is_empty() && described.axes.iter().all(|axis| axis.name == axis.tag));
}

#[test]
fn edited_previews_show_what_the_export_contains() {
    let (base, previews) = (bundled("bitter"), Previews::default());
    for (weight, tracking) in [(400.0, 0.0), (400.0, 50.0), (700.0, 50.0), (400.0, 0.0)] {
        let location = BTreeMap::from([("wght".to_owned(), weight)]);
        let steps = vec![Step::SetAxes { location }, Step::Tracking { amount: tracking }];
        let recipe = recipe(&base, steps, "Preview", "Regular");
        let (preview, exported) = (previews.edited(&base, &recipe).unwrap(), edited_font(&base, &recipe).unwrap().data);
        for tag in [b"glyf", b"hmtx", b"GPOS"] {
            assert_eq!(table(&preview, tag), table(&exported, tag), "{weight} {tracking}");
        }
        assert_eq!(letter(&preview, 'R', &Location::default()), letter(&exported, 'R', &Location::default()));
    }
}

#[test]
fn previews_refuse_what_the_export_refuses() {
    let base = bundled("bitter");
    let mut wrong_file = recipe(&base, vec![], "Preview", "Regular");
    wrong_file.base.sha256 = "0".repeat(64);
    assert!(matches!(Previews::default().edited(&base, &wrong_file), Err(EditError::BaseMismatch)));
    let has_an_axis = recipe(&base, vec![Step::Weight { percent: 10.0 }], "Preview", "Regular");
    assert!(matches!(Previews::default().edited(&base, &has_an_axis), Err(EditError::CannotEdit(_))));
}
