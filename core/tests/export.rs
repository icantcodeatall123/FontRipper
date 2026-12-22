//! Checks exports, including against files recorded from the Python version by `reference/make_exports.py`.

mod common;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use common::{Pen, Record, folder, font, for_each_font, letter, name_digest, names, shaped};
use fontripper_core::base::Base;
use fontripper_core::catalog::{self, Entry};
use fontripper_core::export::{ExportError, Package, build};
use fontripper_core::licensing::{Attestation, evaluate};
use fontripper_core::merge::merge_overlaps;
use fontripper_core::recipe::{Recipe, Step};
use kurbo::{ParamCurveArclen, Shape};
use linesweeper::{BinaryOp, FillRule, binary_op};
use skrifa::MetadataProvider;
use skrifa::instance::{Location, LocationRef, Size};
use skrifa::outline::DrawSettings;
use write_fonts::read::tables::glyf::Glyph;
use write_fonts::read::{FontRef, TableProvider};
use zip::ZipArchive;

fn recipe(base: &Base, location: BTreeMap<String, f64>, family: &str, style: &str) -> Recipe {
    let steps = if location.is_empty() { vec![] } else { vec![Step::SetAxes { location }] };
    common::recipe(base, steps, family, style)
}

fn build_package(base: &Base, recipe: &Recipe) -> Result<Package, ExportError> {
    build(base, recipe)?.into_package()
}

/// A third of the way from the default to the end of every axis.
fn off_default(entry: &Entry) -> BTreeMap<String, f64> {
    let font = FontRef::new(entry.font()).unwrap();
    let axes = font.fvar().unwrap().axes().unwrap();
    let position = |axis: &write_fonts::read::tables::fvar::VariationAxisRecord| {
        let (default, high) = (axis.default_value().to_f64(), axis.max_value().to_f64());
        (axis.axis_tag().to_string(), default + (high - default) / 3.0)
    };
    axes.iter().map(position).collect()
}

fn unzip(archive: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = ZipArchive::new(Cursor::new(archive)).unwrap();
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        files.push((file.name().unwrap().into_owned(), data));
    }
    files
}

fn header(font: &FontRef) -> String {
    let (os2, post, head) = (font.os2().unwrap(), font.post().unwrap(), font.head().unwrap());
    let mut record = Record::default();
    record.add(os2.us_weight_class());
    record.add(os2.us_width_class());
    record.add(os2.fs_selection().bits());
    record.add(os2.ach_vend_id());
    record.add(os2.x_avg_char_width());
    record.add(os2.us_win_ascent());
    record.add(os2.us_win_descent());
    record.add(os2.panose_10()[0]);
    record.add(os2.panose_10()[3]);
    record.add(post.is_fixed_pitch());
    record.add(head.mac_style().bits());
    record.add(head.font_revision().to_bits());
    record.0.join(" ")
}

#[test]
fn exports_match_the_python_version() {
    let reference = std::fs::read_to_string(folder("tests/reference/exports.json")).unwrap();
    let cases: Vec<serde_json::Value> = serde_json::from_str(&reference).unwrap();
    let texts = std::fs::read_to_string(folder("tests/reference/static_fonts.json")).unwrap();
    let texts: serde_json::Value = serde_json::from_str(&texts).unwrap();
    let texts: Vec<&str> = texts["texts"].as_array().unwrap().iter().map(|text| text.as_str().unwrap()).collect();
    assert_eq!(cases.len(), 3 * catalog::entries().len());
    std::thread::scope(|scope| {
        for case in &cases {
            let texts = &texts;
            scope.spawn(move || {
                let recipe = Recipe::from_json(case["recipe"].as_str().unwrap()).unwrap();
                let entry = catalog::entry(&recipe.base.id).unwrap();
                let package = build_package(&Base::from_catalog(entry), &recipe).unwrap();
                let files = unzip(&package.archive);
                let about = format!("{} {}", entry.id, recipe.output.style);

                let listed: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
                assert_eq!(case["files"], serde_json::json!(listed), "{about}");
                let text = |wanted: &str| {
                    let (_, data) = files.iter().find(|(name, _)| name == wanted).unwrap();
                    String::from_utf8(data.clone()).unwrap()
                };
                assert_eq!(case["recipe"], text("recipe.json"), "{about}");
                assert_eq!(case["fontlog"], text("FONTLOG.txt"), "{about}");
                assert_eq!(text(&entry.license_file).as_bytes(), entry.license_text(), "{about}");
                assert_eq!(files[0].1, package.ttf);

                let made = FontRef::new(&package.ttf).unwrap();
                assert_eq!(case["header"], header(&made), "{about}");
                assert_eq!(case["names"], name_digest(&made), "names of {about}");
                assert_eq!(case["shaped"], shaped(&package.ttf, texts), "shaped text of {about}");
            });
        }
    });
}

#[test]
fn letters_match_the_base_font_at_the_chosen_axes() {
    for_each_font(|entry| {
        let base = Base::from_catalog(entry);
        let axes = off_default(entry);
        let made = build_package(&base, &recipe(&base, axes.clone(), "Quillmark", "Regular")).unwrap().ttf;
        let source = skrifa::FontRef::new(entry.font()).unwrap();
        let settings = axes.iter().map(|(tag, value)| (tag.as_str(), *value as f32));
        let location = source.axes().location(settings);
        for c in "HOag&\u{e9}8".chars() {
            let expected = letter(entry.font(), c, &location);
            let actual = letter(&made, c, &Location::default());
            let changed: f64 = binary_op(&expected, &actual, FillRule::NonZero, BinaryOp::Xor)
                .unwrap()
                .contours()
                .map(|contour| contour.path.area().abs())
                .sum();
            // Moving every edge by one unit changes about this much, and points and components round separately.
            let outline: f64 = expected.segments().map(|edge| edge.arclen(0.1)).sum();
            assert!(changed <= outline, "{} {c}: {changed} of {outline}", entry.id);
        }
    });
}

#[test]
fn overlaps_are_gone_and_accented_letters_keep_their_parts() {
    for_each_font(|entry| {
        let base = Base::from_catalog(entry);
        let made = build_package(&base, &recipe(&base, off_default(entry), "Quillmark", "Regular")).unwrap().ttf;
        let font = skrifa::FontRef::new(&made).unwrap();
        for (_, glyph) in font.charmap().mappings() {
            let mut pen = Pen::default();
            let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
            font.outline_glyphs().get(glyph).unwrap().draw(settings, &mut pen).unwrap();
            // A mirrored part, such as the slash in some backslashes, runs the other way around and has a negative area.
            let overlap = (merge_overlaps(&pen.0).unwrap().area().abs() - pen.0.area().abs()).abs();
            // Rounding to whole units can make edges that touch cross by a fraction of a unit.
            assert!(overlap <= pen.0.segments().count() as f64, "{} {glyph}: {overlap}", entry.id);
        }

        let is_composite = |data: &[u8]| {
            let font = FontRef::new(data).unwrap();
            let glyph = font.cmap().unwrap().map_codepoint('\u{e9}').unwrap();
            let glyf = font.glyf().unwrap();
            matches!(font.loca(None).unwrap().get_glyf(glyph, &glyf), Ok(Some(Glyph::Composite(_))))
        };
        assert_eq!(is_composite(&made), is_composite(entry.font()), "{}", entry.id);
    });
}

#[test]
fn woff2_holds_the_same_font() {
    for_each_font(|entry| {
        let base = Base::from_catalog(entry);
        let package = build_package(&base, &recipe(&base, off_default(entry), "Quillmark", "Regular")).unwrap();
        let files = unzip(&package.archive);
        let (name, packed) = &files[1];
        assert_eq!(name, "Quillmark-Regular.woff2");
        assert!(packed.len() * 3 < package.ttf.len() * 2);
        let unpacked = woff2_patched::convert_woff2_to_ttf(&mut packed.as_slice()).unwrap();
        for c in "HOag&\u{e9}".chars() {
            let location = Location::default();
            assert_eq!(letter(&unpacked, c, &location), letter(&package.ttf, c, &location), "{} {c}", entry.id);
        }
        let texts = ["Hamburgefonstiv AVATAR 0123"];
        assert_eq!(shaped(&unpacked, &texts), shaped(&package.ttf, &texts), "{}", entry.id);
    });
}

#[test]
fn only_the_notices_keep_the_base_font_name() {
    for_each_font(|entry| {
        let base = Base::from_catalog(entry);
        let made = build_package(&base, &recipe(&base, BTreeMap::new(), "Quillmark", "Regular")).unwrap().ttf;
        let source = names(&FontRef::new(entry.font()).unwrap());
        let text = |bytes: &[u8]| {
            let units: Vec<u16> = bytes.chunks(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect();
            String::from_utf16(&units).unwrap()
        };
        let made = names(&FontRef::new(&made).unwrap());
        for (platform, _, _, id, bytes) in &made {
            assert_eq!(*platform, 3);
            if [1, 2, 3, 4, 6, 16, 17, 18, 20, 21, 22, 25].contains(id) {
                let value = text(bytes).replace(' ', "");
                assert!(!value.contains(&entry.family.replace(' ', "")), "{} name {id}: {value}", entry.id);
            }
        }
        for notice in source.iter().filter(|name| name.0 == 3 && [0, 7, 13, 14].contains(&name.3)) {
            assert!(made.contains(notice), "{} name {}", entry.id, notice.3);
        }
    });
}

#[test]
fn the_same_recipe_gives_the_same_bytes() {
    for id in ["roboto-flex", "roboto-slab", "newsreader"] {
        let entry = catalog::entry(id).unwrap();
        let base = Base::from_catalog(entry);
        let recipe = recipe(&base, off_default(entry), "Quillmark", "Regular");
        assert!(
            build_package(&base, &recipe).unwrap().archive == build_package(&base, &recipe).unwrap().archive,
            "{id}"
        );
    }
}

#[test]
fn protected_names_cannot_be_exported() {
    let cases = [
        ("bitter", "My BitterPro Two", "reserved_font_name"),
        ("roboto-flex", "Roboto Remix", "base_font_name"),
        ("inter", "Inter Two", "base_font_name"),
    ];
    for (id, family, code) in cases {
        let base = Base::from_catalog(catalog::entry(id).unwrap());
        match build_package(&base, &recipe(&base, BTreeMap::new(), family, "Regular")) {
            Err(ExportError::Name(refusal)) => assert_eq!(refusal.code, code),
            _ => panic!("{family} was allowed"),
        }
    }
}

#[test]
fn recipes_are_checked_before_export() {
    let base = Base::from_catalog(catalog::entry("fredoka").unwrap());
    let refused = |recipe: Recipe| build_package(&base, &recipe).err().unwrap().to_string();
    let at = |tag: &str, value| recipe(&base, BTreeMap::from([(tag.to_owned(), value)]), "Quillmark", "Regular");
    assert_eq!(refused(at("wght", 5000.0)), "\"wght\" must be between 300 and 700.");
    assert_eq!(refused(at("wght", f64::NAN)), "\"wght\" must be between 300 and 700.");
    assert_eq!(refused(at("nope", 1.0)), "The base font has no \"nope\" axis.");
    assert_eq!(refused(at("too long", 1.0)), "The base font has no \"too long\" axis.");

    let mut other = at("wght", 500.0);
    other.base.sha256 = "0".repeat(64);
    assert_eq!(refused(other), "This recipe was made for a different version of the base font.");
    let mut heavy = at("wght", 500.0);
    heavy.steps.push(Step::Weight { percent: 90.0 });
    assert_eq!(refused(heavy), "Weight must be between -40 and 60.");
}

#[test]
fn uploads_that_a_user_attests_to_can_be_exported() {
    let data = font("vertical.ttf");
    let approval = evaluate(&data, false, Some(Attestation::WrittenPermission)).unwrap();
    let base = Base::from_upload(data, approval, None).unwrap();
    let files = unzip(&build_package(&base, &recipe(&base, BTreeMap::new(), "Quillmark", "Light")).unwrap().archive);
    let fontlog = String::from_utf8(files[3].1.clone()).unwrap();
    assert!(fontlog.contains("user stated that they have written permission to modify it"), "{fontlog}");
    assert!(FontRef::new(&files[0].1).unwrap().vmtx().is_ok());
}

#[test]
fn corrupted_uploads_never_crash() {
    let source = font("vertical.ttf");
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut exported = 0;
    for _ in 0..1500 {
        let mut damaged = source.clone();
        for _ in 0..=random(3) {
            let at = random(damaged.len());
            damaged[at] = random(256) as u8;
        }
        let Ok(approval) = evaluate(&damaged, false, Some(Attestation::Owner)) else {
            continue;
        };
        // Either result is fine. A panic would fail the test.
        if let Ok(base) = Base::from_upload(damaged, approval, None) {
            let recipe = recipe(&base, BTreeMap::new(), "Quillmark", "Regular");
            exported += usize::from(build_package(&base, &recipe).is_ok());
        }
    }
    assert!(exported > 100, "only {exported} got as far as an export");
}
