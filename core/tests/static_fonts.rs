//! Checks static fonts against results recorded from fontTools by `reference/make_reference.py`.

mod common;

use std::collections::BTreeMap;

use common::{Name, Record, folder, font, name_digest, names, shaped};
use fontripper_core::error::FontError;
use fontripper_core::instance::{Location, instantiate};
use write_fonts::read::tables::glyf::{Anchor, Glyph};
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::types::{GlyphId, Tag};

fn glyphs(font: &FontRef) -> String {
    let (glyf, loca) = (font.glyf().unwrap(), font.loca(None).unwrap());
    let mut record = Record::default();
    for id in 0..font.maxp().unwrap().num_glyphs() {
        match loca.get_glyf(GlyphId::from(id), &glyf).unwrap() {
            None => record.add("e"),
            Some(Glyph::Composite(glyph)) => {
                record.add("c");
                for part in glyph.components() {
                    record.add(part.glyph.to_u32());
                    match part.anchor {
                        Anchor::Offset { x, y } => [x, y].map(|value| record.add(value)),
                        Anchor::Point { base, component } => [base, component].map(|value| record.add(value)),
                    };
                }
            }
            Some(Glyph::Simple(glyph)) => {
                record.add("s");
                glyph.end_pts_of_contours().iter().for_each(|end| record.add(end.get()));
                for point in glyph.points() {
                    record.add(point.x);
                    record.add(point.y);
                    record.add(u8::from(point.on_curve));
                }
            }
        }
    }
    record.digest()
}

fn metrics(font: &FontRef) -> String {
    let mut record = Record::default();
    let ids = || (0..font.maxp().unwrap().num_glyphs()).map(GlyphId::from);
    let hmtx = font.hmtx().unwrap();
    for id in ids() {
        record.add(hmtx.advance(id).unwrap());
        record.add(hmtx.side_bearing(id).unwrap());
    }
    if let Ok(vmtx) = font.vmtx() {
        for id in ids() {
            record.add(vmtx.advance(id).unwrap());
            record.add(vmtx.side_bearing(id).unwrap());
        }
    }
    let (os2, hhea, post, head) =
        (font.os2().unwrap(), font.hhea().unwrap(), font.post().unwrap(), font.head().unwrap());
    let values = [
        i32::from(os2.x_avg_char_width()),
        i32::from(os2.us_weight_class()),
        i32::from(os2.us_width_class()),
        i32::from(os2.y_strikeout_size()),
        i32::from(os2.y_strikeout_position()),
        i32::from(os2.s_typo_ascender()),
        i32::from(os2.s_typo_descender()),
        i32::from(os2.s_typo_line_gap()),
        i32::from(os2.us_win_ascent()),
        i32::from(os2.us_win_descent()),
        i32::from(os2.sx_height().unwrap()),
        i32::from(os2.s_cap_height().unwrap()),
        i32::from(hhea.ascender().to_i16()),
        i32::from(hhea.descender().to_i16()),
        i32::from(hhea.line_gap().to_i16()),
        i32::from(hhea.advance_width_max().to_u16()),
        i32::from(hhea.min_left_side_bearing().to_i16()),
        i32::from(hhea.min_right_side_bearing().to_i16()),
        i32::from(hhea.x_max_extent().to_i16()),
        i32::from(post.underline_position().to_i16()),
        i32::from(post.underline_thickness().to_i16()),
        post.italic_angle().to_bits(),
        i32::from(head.x_min()),
        i32::from(head.y_min()),
        i32::from(head.x_max()),
        i32::from(head.y_max()),
        i32::from(head.flags().bits()),
    ];
    values.iter().for_each(|value| record.add(value));
    record.digest()
}

#[test]
fn static_fonts_match_fonttools() {
    let reference = std::fs::read_to_string(folder("tests/reference/static_fonts.json")).unwrap();
    let reference: serde_json::Value = serde_json::from_str(&reference).unwrap();
    let texts: Vec<&str> = reference["texts"].as_array().unwrap().iter().map(|text| text.as_str().unwrap()).collect();
    let cases = reference["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    std::thread::scope(|scope| {
        for case in cases {
            let texts = &texts;
            scope.spawn(move || {
                let axes = case["location"].as_object().unwrap();
                let location: Location =
                    axes.iter().map(|(tag, value)| (tag.parse().unwrap(), value.as_f64().unwrap())).collect();
                let data = instantiate(&font(case["font"].as_str().unwrap()), &location).unwrap();
                let made = FontRef::new(&data).unwrap();
                let about = format!("{} at {}", case["font"], case["location"]);
                assert_eq!(case["glyphs"], glyphs(&made), "glyphs of {about}");
                assert_eq!(case["metrics"], metrics(&made), "metrics of {about}");
                assert_eq!(case["names"], name_digest(&made), "names of {about}");
                assert_eq!(case["shaped"], shaped(&data, texts), "shaped text of {about}");
            });
        }
    });
}

#[test]
fn nothing_variable_or_hinted_is_left() {
    let source = font("open-sans.ttf");
    let data = instantiate(&source, &Location::new()).unwrap();
    let made = FontRef::new(&data).unwrap();
    for tag in ["fvar", "avar", "gvar", "cvar", "HVAR", "MVAR", "DSIG", "fpgm", "cvt "] {
        assert!(made.table_data(tag.parse().unwrap_or(Tag::new(b"cvt "))).is_none(), "{tag}");
    }
    assert!(made.gdef().unwrap().item_var_store().is_none());
    assert!(made.maxp().unwrap().num_glyphs() == FontRef::new(&source).unwrap().maxp().unwrap().num_glyphs());
}

#[test]
fn copyright_and_license_text_is_unchanged() {
    for name in ["open-sans.ttf", "roboto-flex.ttf", "recursive.ttf"] {
        let source = font(name);
        let data = instantiate(&source, &Location::new()).unwrap();
        let notices = |data: &[u8]| -> Vec<Name> {
            let kept = names(&FontRef::new(data).unwrap()).into_iter();
            kept.filter(|record| [0, 7, 13, 14].contains(&record.3)).collect()
        };
        assert!(!notices(&source).is_empty());
        assert_eq!(notices(&source), notices(&data), "{name}");
    }
}

#[test]
fn the_same_location_gives_the_same_file() {
    let source = font("fraunces.ttf");
    let location = BTreeMap::from([(Tag::new(b"wght"), 612.5), (Tag::new(b"SOFT"), 40.0)]);
    assert_eq!(instantiate(&source, &location).unwrap(), instantiate(&source, &location).unwrap());
}

#[test]
fn impossible_locations_are_rejected() {
    let source = font("fredoka.ttf");
    let at = |tag: &[u8; 4], value| instantiate(&source, &Location::from([(Tag::new(tag), value)]));
    assert!(matches!(at(b"slnt", 0.0), Err(FontError::UnknownAxis(_))));
    for value in [299.0, 701.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(at(b"wght", value), Err(FontError::OutOfRange { .. })), "{value}");
    }
    assert_eq!(at(b"wght", 900.0).unwrap_err().to_string(), "\"wght\" must be between 300 and 700.");
}

#[test]
fn a_font_without_axes_passes_through() {
    let fixed = instantiate(&font("fredoka.ttf"), &Location::new()).unwrap();
    assert_eq!(instantiate(&fixed, &Location::new()).unwrap(), fixed);
    let moved = instantiate(&fixed, &Location::from([(Tag::new(b"wght"), 400.0)]));
    assert!(matches!(moved, Err(FontError::UnknownAxis(_))));
}

#[test]
fn damaged_files_give_an_error() {
    let source = font("fredoka.ttf");
    assert!(instantiate(&[], &Location::new()).is_err());
    assert!(instantiate(b"not a font", &Location::new()).is_err());
    assert!(instantiate(&source[..source.len() / 3], &Location::new()).is_err());
}

#[test]
fn corrupted_uploads_never_crash() {
    for name in ["vertical.ttf", "linked_axes.ttf"] {
        let source = font(name);
        let axes = FontRef::new(&source).unwrap().fvar().unwrap().axes().unwrap();
        let location: Location = axes.iter().map(|axis| (axis.axis_tag(), axis.max_value().to_f64())).collect();
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut random = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        for _ in 0..3000 {
            let mut damaged = source.clone();
            for _ in 0..=random(4) {
                let at = random(damaged.len());
                damaged[at] = random(256) as u8;
            }
            // Either result is fine. A panic would fail the test.
            let _ = instantiate(&damaged, &location);
        }
    }
}
