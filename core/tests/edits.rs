//! Checks that each edit changes what it should and nothing else.

mod common;

use std::collections::BTreeSet;

use common::{font, for_each_font, letter, recipe, regular};
use fontripper_core::base::Base;
use fontripper_core::catalog;
use fontripper_core::checks::Severity;
use fontripper_core::editing::{clean_base, edit, edited_font};
use fontripper_core::export::{ExportError, build};
use fontripper_core::licensing::{Attestation, evaluate};
use fontripper_core::measure::{StyleMeasurements, measure_font};
use fontripper_core::recipe::Step;
use harfrust::{Buffer, Feature, Font, ShapeOptions, ShaperFont, shape};
use kurbo::{BezPath, Rect, Shape};
use skrifa::instance::{Location, LocationRef, Size};
use skrifa::{GlyphId, MetadataProvider};
use write_fonts::read::tables::glyf::Glyph;
use write_fonts::read::{FontRef, TableProvider};

const WEIGHT: fn(f64) -> Step = |percent| Step::Weight { percent };
const WIDTH: fn(f64) -> Step = |percent| Step::Width { percent };
const CONTRAST: fn(f64) -> Step = |percent| Step::Contrast { percent };
const X_HEIGHT: fn(f64) -> Step = |percent| Step::XHeight { percent };
const SLANT: fn(f64) -> Step = |degrees| Step::Slant { degrees };
const TRACKING: fn(f64) -> Step = |amount| Step::Tracking { amount };

fn round(corners: f64, terminals: f64) -> Step {
    Step::Round { corners, terminals }
}

/// A catalog font, and the step that puts it at its regular style.
fn variable(id: &str) -> (Base, Vec<Step>) {
    (Base::from_catalog(catalog::entry(id).unwrap()), vec![Step::SetAxes { location: regular(id).0 }])
}

/// The same font without axes, as an upload would be, so that every edit is available.
fn without_axes((base, steps): &(Base, Vec<Step>)) -> (Base, Vec<Step>) {
    let data = clean_base(base, &recipe(base, steps.clone(), "Quillmark", "Regular")).unwrap();
    (upload(data), Vec::new())
}

fn fixed(id: &str) -> (Base, Vec<Step>) {
    without_axes(&variable(id))
}

fn upload(data: Vec<u8>) -> Base {
    let approval = evaluate(&data, false, Some(Attestation::Owner)).unwrap();
    Base::from_upload(data, approval, None).unwrap()
}

fn edited((base, steps): &(Base, Vec<Step>), edits: &[Step]) -> Vec<u8> {
    let steps = [steps.as_slice(), edits].concat();
    edited_font(base, &recipe(base, steps, "Quillmark", "Regular")).unwrap().data
}

fn measured(start: &(Base, Vec<Step>), edits: &[Step]) -> StyleMeasurements {
    measure_font(&edited(start, edits), &Default::default()).unwrap()
}

#[track_caller]
fn assert_near(actual: f64, expected: f64, allowed: f64) {
    assert!((actual - expected).abs() <= allowed, "{actual} instead of {expected}, give or take {allowed}");
}

#[test]
fn measurements_match_the_python_version() {
    for_each_font(|entry| {
        let (location, expected) = regular(&entry.id);
        let measured = serde_json::to_value(measure_font(entry.font(), &location).unwrap()).unwrap();
        for (name, expected) in expected.as_object().unwrap() {
            match expected.as_f64() {
                // The catalog rounds to four decimals, and Rust reads widths in whole units.
                Some(expected) => {
                    let actual = measured[name].as_f64().unwrap();
                    assert!((actual - expected).abs() < 6e-4, "{} {name}: {actual} instead of {expected}", entry.id);
                }
                None => assert_eq!(&measured[name], expected, "{} {name}", entry.id),
            }
        }
    });
}

/// Every edit that a font offers, near the end of its range.
fn strong_edits(base: &Base, opposite: bool) -> Vec<Step> {
    let edits = if opposite {
        vec![WIDTH(125.0), CONTRAST(-40.0), X_HEIGHT(88.0), round(100.0, 0.0), TRACKING(-40.0)]
    } else {
        vec![WIDTH(80.0), CONTRAST(40.0), X_HEIGHT(112.0), SLANT(-12.0), round(60.0, 100.0), TRACKING(40.0)]
    };
    let offered = |step: &Step| edited_font(base, &recipe(base, vec![step.clone()], "Quillmark", "Regular")).is_ok();
    edits.into_iter().filter(offered).collect()
}

#[test]
fn strongly_edited_catalog_fonts_pass_every_check() {
    for_each_font(|entry| {
        for opposite in [false, true] {
            let (base, mut steps) = variable(&entry.id);
            let edits = strong_edits(&base, opposite);
            assert!(edits.len() >= 2, "{}", entry.id);
            let style = if edits.contains(&SLANT(-12.0)) { "Italic" } else { "Regular" };
            steps.extend(edits);
            let checked = build(&base, &recipe(&base, steps, "Quillmark", style)).unwrap();
            let errors: Vec<_> = checked.findings().iter().filter(|found| found.severity == Severity::Error).collect();
            assert!(errors.is_empty(), "{}: {errors:?}", entry.id);
            assert!(checked.findings().iter().any(|finding| finding.source == "Fontspector"));

            let package = checked.into_package().unwrap();
            assert_eq!(package.filename, format!("Quillmark-{style}.zip"));
            let characters = |data: &[u8]| {
                skrifa::FontRef::new(data).unwrap().charmap().mappings().map(|(code, _)| code).collect::<BTreeSet<_>>()
            };
            assert_eq!(characters(&package.ttf), characters(entry.font()), "{}", entry.id);
        }
    });
}

#[test]
fn weight_changes_strokes_and_keeps_heights() {
    let start = fixed("open-sans");
    let before = measured(&start, &[]);
    for percent in [-30.0, 40.0] {
        let after = measured(&start, &[WEIGHT(percent)]);
        let factor = 1.0 + percent / 100.0;
        assert_near(after.vertical_stem / before.vertical_stem, factor, 0.03 * factor);
        assert_near(after.horizontal_stem / before.horizontal_stem, factor, 0.05 * factor);
        assert_near(after.x_height_ratio, before.x_height_ratio, 0.004);
        assert_near(after.ascender_ratio, before.ascender_ratio, 0.004);
        assert_near(after.descender_ratio, before.descender_ratio, 0.004);
        assert_near(after.spacing, before.spacing, 0.01);
    }
}

#[test]
fn letters_that_join_at_a_point_get_the_same_weight() {
    // The arms of these letters touch the stem over 12 units, which is less than the weight that is removed.
    let start = fixed("open-sans");
    let edits = [WEIGHT(-30.0)];
    let recipe = recipe(&start.0, edits.to_vec(), "Quillmark", "Regular");
    let made = edited_font(&start.0, &recipe).unwrap();
    assert_eq!(made.notes, Vec::<String>::new());
    let stem = |c: char| {
        let glyph = outline(&made.data, c);
        let middle = glyph.bounding_box();
        let across = (0..4000).map(|step| (middle.x0 + f64::from(step) * 0.25, middle.y0 + middle.height() * 0.15));
        across.take_while(|&at| glyph.contains(at.into()) || at.0 < middle.x0 + 5.0).count() as f64 * 0.25
    };
    for c in ['\u{41a}', '\u{43a}'] {
        assert_near(stem(c), stem('H'), 0.15 * stem('H'));
    }
}

#[test]
fn width_keeps_stem_thickness() {
    for id in ["bitter", "newsreader", "inter"] {
        let start = variable(id);
        let before = measured(&start, &[]);
        for percent in [80.0, 125.0] {
            let after = measured(&start, &[WIDTH(percent)]);
            assert_near(after.vertical_stem / before.vertical_stem, 1.0, 0.03);
            assert_near(after.horizontal_stem / before.horizontal_stem, 1.0, 0.03);
            // Stems do not scale, so letters change by a little less than the slider says.
            let changed = (after.average_width / before.average_width - 1.0) / (percent / 100.0 - 1.0);
            assert!((0.65..1.0).contains(&changed), "{id} {percent}: {changed}");
        }
    }
}

#[test]
fn contrast_changes_only_horizontal_strokes() {
    let start = fixed("open-sans");
    let before = measured(&start, &[]);
    for percent in [-50.0, 50.0] {
        let after = measured(&start, &[CONTRAST(percent)]);
        assert_near(after.horizontal_stem, before.horizontal_stem * (1.0 - percent / 100.0), 0.004);
        assert_near(after.vertical_stem / before.vertical_stem, 1.0, 0.01);
        assert_near(after.x_height_ratio, before.x_height_ratio, 0.004);
    }
}

#[test]
fn x_height_moves_lowercase_only() {
    for id in ["open-sans", "roboto-slab", "nunito"] {
        let start = variable(id);
        let before = measured(&start, &[]);
        for percent in [88.0, 112.0] {
            let after = measured(&start, &[X_HEIGHT(percent)]);
            assert_near(after.x_height_ratio / before.x_height_ratio, percent / 100.0, 0.01);
            assert_near(after.ascender_ratio / before.ascender_ratio, 1.0, 0.01);
            assert_near(after.descender_ratio / before.descender_ratio, 1.0, 0.01);
            assert_near(after.vertical_stem / before.vertical_stem, 1.0, 0.01);
            assert_near(after.horizontal_stem / before.horizontal_stem, 1.0, 0.01);
            assert_near(after.contrast / before.contrast, 1.0, 0.05);
        }
    }
}

#[test]
fn slant_leans_the_letters_and_declares_the_angle() {
    let start = fixed("open-sans");
    assert_near(measured(&start, &[SLANT(-12.0)]).slant_degrees, 12.0, 0.3);
    let made = edited(&start, &[SLANT(-12.0)]);
    let font = FontRef::new(&made).unwrap();
    assert_eq!(font.post().unwrap().italic_angle().to_f64(), -12.0);
    let hhea = font.hhea().unwrap();
    assert_near(f64::from(hhea.caret_slope_run()) / f64::from(hhea.caret_slope_rise()), 0.2126, 0.001);
}

#[test]
fn rounding_reaches_a_half_circle() {
    for id in ["open-sans", "roboto-flex", "recursive", "inter"] {
        let start = variable(id);
        let [square, half, full] =
            [0.0, 50.0, 100.0].map(|corners| measured(&start, &[round(corners, 0.0)]).corner_roundness);
        assert!(square <= half && half <= full && full > 0.9, "{id}: {square} {half} {full}");
        assert_near(half, 0.5, 0.1);
        assert!(measured(&start, &[round(0.0, 100.0)]).corner_roundness > 0.9, "{id}");
    }
}

#[test]
fn rounding_never_sharpens_a_rounded_font() {
    let start = variable("nunito");
    let before = measured(&start, &[]).corner_roundness;
    assert!(measured(&start, &[round(10.0, 0.0)]).corner_roundness >= before - 0.02);
}

fn advances(data: &[u8]) -> Vec<f64> {
    let font = skrifa::FontRef::new(data).unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    (0..metrics.glyph_count()).map(|glyph| metrics.advance_width(GlyphId::new(glyph)).unwrap().into()).collect()
}

#[test]
fn tracking_adds_the_same_space_to_every_letter_but_none_to_marks() {
    let start = fixed("open-sans");
    let (before, after) = (advances(&start.0.data), advances(&edited(&start, &[TRACKING(50.0)])));
    // The first glyph is the box for missing characters, which edits leave alone.
    assert_eq!(before[0], after[0]);
    for (old, new) in before.iter().zip(&after).skip(1) {
        let extra = if *old == 0.0 { 0.0 } else { 2048.0 * 0.05 };
        assert_near(*new, old + extra, 1.0);
    }
}

/// The advance and offset of every glyph in a line of text.
fn positions(data: &[u8], text: &str, features: &[Feature]) -> Vec<(f64, f64, f64)> {
    let font = Font::new(data.to_vec(), 0).unwrap();
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    shape(&ShaperFont::new(&font), &mut buffer, ShapeOptions::new().features(features)).unwrap();
    let positions = buffer.glyph_positions().iter();
    positions.map(|at| (at.x_advance.into(), at.x_offset.into(), at.y_offset.into())).collect()
}

#[test]
fn kerning_scales_with_width() {
    let start = fixed("bitter");
    let kerning = |edits: &[Step]| {
        let data = edited(&start, edits);
        let width = |features: &[Feature]| positions(&data, "AV", features).iter().map(|at| at.0).sum::<f64>();
        width(&[]) - width(&["-kern".parse().unwrap()])
    };
    let before = kerning(&[]);
    assert!(before < 0.0);
    assert_near(kerning(&[WIDTH(80.0)]), before * 0.8, 2.0);
}

fn outline(data: &[u8], c: char) -> BezPath {
    letter(data, c, &Location::default())
}

fn letter_box(data: &[u8], c: char) -> Rect {
    outline(data, c).bounding_box()
}

#[test]
fn marks_stay_attached_to_their_letters() {
    let start = fixed("roboto-slab");
    // How far an accent added by layout is from the middle and top of its letter.
    let gap = |edits: &[Step], slant: f64| {
        let data = edited(&start, edits);
        let (mark, letter) = (letter_box(&data, '\u{301}'), letter_box(&data, 'x'));
        let [first, second] = positions(&data, "x\u{301}", &[])[..] else { panic!("the accent was not separate") };
        let across = first.0 + second.1 + mark.center().x - letter.center().x;
        let up = second.2 + mark.center().y - letter.center().y;
        (across - up * slant.to_radians().tan(), second.2 + mark.y0 - letter.y1)
    };
    let before = gap(&[], 0.0);
    let after = gap(&[WEIGHT(30.0), WIDTH(85.0), X_HEIGHT(112.0), SLANT(-10.0), TRACKING(40.0)], 10.0);
    assert_near(after.0, before.0, 20.0);
    assert_near(after.1, before.1, 20.0);
}

#[test]
fn accents_follow_the_x_height() {
    let start = variable("open-sans");
    let (before, after) = (edited(&start, &[]), edited(&start, &[X_HEIGHT(112.0)]));
    let clearance = |data: &[u8], c| letter_box(data, c).y1 - letter_box(data, 'x').y1;
    for c in "\u{e1}\u{f1}\u{fc}".chars() {
        // Curved tops overshoot the x by a few units more or less after the change.
        assert_near(clearance(&after, c), clearance(&before, c), 0.004 * 2048.0);
    }
    assert!(clearance(&after, 'd') < clearance(&before, 'd'));
}

#[test]
fn edits_keep_components() {
    let start = variable("bitter");
    let parts = |data: &[u8]| {
        let font = FontRef::new(data).unwrap();
        let glyph = font.cmap().unwrap().map_codepoint('\u{c1}').unwrap();
        let glyf = font.glyf().unwrap();
        match font.loca(None).unwrap().get_glyf(glyph, &glyf) {
            Ok(Some(Glyph::Composite(glyph))) => glyph.components().map(|part| part.glyph).collect::<Vec<_>>(),
            _ => panic!("the accented letter is not made of parts"),
        }
    };
    assert_eq!(parts(&edited(&start, &[WIDTH(90.0), TRACKING(20.0)])), parts(&edited(&start, &[])));
}

#[test]
fn edited_letters_are_drawn_clockwise() {
    // Roboto Flex draws its letters the other way around, which rasterizers accept but the TrueType format advises
    // against.
    for id in ["roboto-flex", "open-sans"] {
        let made = edited(&variable(id), &[round(50.0, 0.0)]);
        for c in "HRo\u{e9}".chars() {
            assert!(outline(&made, c).area() < 0.0, "{id} {c}");
        }
    }
}

#[test]
fn monospaced_fonts_stay_monospaced() {
    let made = edited(&variable("jetbrains-mono"), &[WIDTH(83.0), CONTRAST(20.0), TRACKING(33.0)]);
    let font = FontRef::new(&made).unwrap();
    let (cmap, hmtx) = (font.cmap().unwrap(), font.hmtx().unwrap());
    let text = ('a'..='z').chain('A'..='Z').chain('0'..='9');
    let widths: BTreeSet<_> = text.map(|c| hmtx.advance(cmap.map_codepoint(c).unwrap())).collect();
    assert_eq!(widths.len(), 1);
    assert_ne!(font.post().unwrap().is_fixed_pitch(), 0);
    assert_eq!(font.os2().unwrap().panose_10()[3], 9);
}

#[test]
fn edits_run_in_recipe_order() {
    let start = fixed("open-sans");
    let steps = [WEIGHT(40.0), round(100.0, 0.0)];
    let reversed = [steps[1].clone(), steps[0].clone()];
    assert_ne!(outline(&edited(&start, &steps), 'n'), outline(&edited(&start, &reversed), 'n'));
}

#[test]
fn the_same_edits_give_the_same_font() {
    // Glyphs are edited in parallel, which must not affect the result or the order of the notes.
    let (base, mut steps) = variable("inter");
    steps.extend(strong_edits(&base, true));
    let recipe = recipe(&base, steps, "Quillmark", "Regular");
    let clean = clean_base(&base, &recipe).unwrap();
    let (first, second) = (edit(&clean, &recipe).unwrap(), edit(&clean, &recipe).unwrap());
    assert!(first.data == second.data && first.notes == second.notes && !first.notes.is_empty());
}

fn refusal(base: &Base, step: Step) -> String {
    edited_font(base, &recipe(base, vec![step], "Quillmark", "Regular")).err().unwrap().to_string()
}

#[test]
fn an_edit_is_refused_when_the_font_has_an_axis_for_it() {
    let base = variable("open-sans").0;
    let message = "Open Sans has a \"wght\" axis. Set that instead of editing its outlines.";
    assert_eq!(refusal(&base, WEIGHT(20.0)), message);
}

#[test]
fn a_font_without_basic_letters_explains_why() {
    let base = without_axes(&(upload(font("vertical.ttf")), Vec::new())).0;
    let refusal = refusal(&base, WEIGHT(20.0));
    assert!(refusal.contains("letters H, x, d, and p"), "{refusal}");
}

#[test]
fn slanted_fonts_need_an_italic_style_name() {
    let (base, _) = variable("fredoka");
    let blocked = |edits: &[Step], style: &str| {
        let result = build(&base, &recipe(&base, edits.to_vec(), "Quillmark", style)).unwrap().into_package();
        match result {
            Ok(_) => false,
            Err(ExportError::ChecksFailed(problems)) => {
                assert!(problems.starts_with("Slant and style name disagree"), "{problems}");
                true
            }
            Err(error) => panic!("{error}"),
        }
    };
    let slanted = [SLANT(-10.0)];
    assert!(blocked(&slanted, "Regular") && blocked(&[], "Italic"));
    assert!(!blocked(&slanted, "bolditalic") && !blocked(&slanted, "SemiBold Italic") && !blocked(&[], "Regular"));
}
