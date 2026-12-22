//! Checks base matching and axis fitting.

mod common;

use std::collections::BTreeMap;

use common::picture::{draw, png};
use common::{font, for_each_font, recipe};
use fontripper_core::base::Base;
use fontripper_core::catalog::{self, Entry};
use fontripper_core::editing::clean_base;
use fontripper_core::fitting::{CannotFit, Fit, fit};
use fontripper_core::licensing::{Attestation, evaluate};
use fontripper_core::matching::{compare, font_value, rank};
use fontripper_core::measure::reference::analyze;
use fontripper_core::measure::style::{Measured, Property, ReferenceStyle, Unit, Value};
use fontripper_core::measure::{StyleMeasurements, measure_font};
use fontripper_core::recipe::Step;
use write_fonts::read::{FontRef, TableProvider};

const TEXT: &str = "Hannah dip\nQuick box";

fn entry(id: &str) -> &'static Entry {
    catalog::entry(id).unwrap()
}

/// A reference that has exactly these measurements.
fn style(measurements: &StyleMeasurements, unit: Unit) -> ReferenceStyle {
    let measured = |property| match property {
        Property::XHeightRatio if unit == Unit::XHeight => (property, Measured::missing("Needs a capital.")),
        property => (property, Measured::new(font_value(measurements, property, Some(unit)), 1.0)),
    };
    ReferenceStyle { normalized_by: Some(unit), measurements: Property::ALL.map(measured).into() }
}

fn style_of(id: &str) -> ReferenceStyle {
    style(&entry(id).measurements, Unit::CapHeight)
}

fn with_stem(id: &str, stem: f64, confidence: f64) -> ReferenceStyle {
    let mut style = style_of(id);
    style.measurements.insert(Property::VerticalStem, Measured::new(Value::Number(stem), confidence));
    style
}

fn unmeasured() -> ReferenceStyle {
    let missing = |property| (property, Measured::missing("Needs some letters."));
    ReferenceStyle { normalized_by: None, measurements: Property::ALL.map(missing).into() }
}

#[test]
fn a_font_matches_itself_exactly() {
    for entry in catalog::entries() {
        for unit in [Unit::CapHeight, Unit::XHeight] {
            let matches = rank(&style(&entry.measurements, unit));
            assert_eq!(matches.len(), 5);
            assert_eq!((matches[0].base_id.as_str(), matches[0].distance), (entry.id.as_str(), 0.0));
            assert!(matches.is_sorted_by_key(|found| found.distance));
        }
    }
}

#[test]
fn the_font_in_a_picture_ranks_first() {
    for_each_font(|entry| {
        let result = analyze(&png(draw(&entry.id, TEXT, 100.0, &[])), TEXT, None).unwrap();
        assert_eq!(rank(&result.style)[0].base_id, entry.id);
    });
}

#[test]
fn low_confidence_values_count_for_less() {
    let (sure, unsure) = (rank(&with_stem("inter", 0.4, 1.0)), rank(&with_stem("inter", 0.4, 0.05)));
    assert_eq!(unsure[0].base_id, "inter");
    assert!(unsure[0].distance < sure[0].distance);
}

#[test]
fn the_breakdown_explains_the_distance() {
    let differences = &rank(&style_of("inter"))[1].differences;
    assert!((differences.iter().map(|row| row.share).sum::<f64>() - 1.0).abs() <= 0.01);
    assert!(differences.is_sorted_by(|a, b| a.share >= b.share));
}

#[test]
fn nothing_measured_gives_no_matches() {
    assert_eq!(rank(&unmeasured()), []);
}

#[test]
fn saved_references_are_checked_when_they_are_read() {
    let good = style_of("bitter");
    let json = serde_json::to_string(&good).unwrap();
    assert_eq!(ReferenceStyle::from_json(&json), Ok(good));
    let broken = [
        json.replace("\"contrast\"", "\"outline\""),
        json.replace("\"has_serifs\":{\"value\":true", "\"has_serifs\":{\"value\":1.5"),
        json.replace("\"confidence\":1.0", "\"confidence\":2.0"),
        r#"{"normalized_by":null,"measurements":{}}"#.into(),
    ];
    for broken in broken {
        assert_ne!(broken, json);
        assert!(ReferenceStyle::from_json(&broken).is_err(), "{broken}");
    }
}

fn fitted(id: &str, style: &ReferenceStyle) -> Fit {
    fit(entry(id).font(), &entry(id).measured_at, style).unwrap()
}

fn ranges(entry: &Entry) -> BTreeMap<String, (f64, f64)> {
    let font = FontRef::new(entry.font()).unwrap();
    let axes = font.fvar().unwrap().axes().unwrap();
    let range = |axis: &write_fonts::read::tables::fvar::VariationAxisRecord| {
        (axis.axis_tag().to_string(), (axis.min_value().to_f64(), axis.max_value().to_f64()))
    };
    axes.iter().map(range).collect()
}

#[test]
fn a_fit_recovers_a_known_style() {
    for_each_font(|entry| {
        let ranges = ranges(entry);
        for round in 1..=3 {
            // Settings away from the start that a fit should find its way back to, different for every axis.
            let mut hidden = entry.measured_at.clone();
            for (index, (tag, (low, high))) in ranges.iter().filter(|(tag, _)| *tag != "MONO").enumerate() {
                let share = 0.15 + 0.7 * (f64::from(round) * 0.618 + index as f64 * 0.414).fract();
                hidden.insert(tag.clone(), low + (high - low) * share);
            }
            let style = style(&measure_font(entry.font(), &hidden).unwrap(), Unit::CapHeight);
            let found = fitted(&entry.id, &style);
            assert!(found.distance <= 0.05 && found.distance < found.start_distance, "{} {}", entry.id, found.distance);
            for (tag, value) in &found.location {
                assert!((ranges[tag].0..=ranges[tag].1).contains(value), "{} {tag}: {value}", entry.id);
            }

            // What the exporter builds must have the style that the fit promised. Font files store whole units, and
            // rounding a thin stroke by half a unit changes the distance by up to about 0.025.
            let base = Base::from_catalog(entry);
            let mut location = entry.measured_at.clone();
            location.extend(found.location.clone());
            let recipe = recipe(&base, vec![Step::SetAxes { location }], "Quillmark", "Regular");
            let exported = measure_font(&clean_base(&base, &recipe).unwrap(), &BTreeMap::new()).unwrap();
            let distance = compare(&style, &exported).unwrap().0;
            assert!((distance - found.distance).abs() <= 0.03, "{}: {distance} not {}", entry.id, found.distance);
        }
    });
}

#[test]
fn the_same_inputs_give_the_same_axis_values() {
    for id in ["roboto-serif", "recursive"] {
        assert_eq!(fitted(id, &style_of("bitter")), fitted(id, &style_of("bitter")));
    }
}

#[test]
fn a_fit_to_its_own_start_changes_nothing() {
    let found = fitted("open-sans", &style_of("open-sans"));
    assert_eq!(found.location, entry("open-sans").measured_at);
    assert!(found.distance <= 0.001);
}

#[test]
fn axes_without_a_measured_effect_are_left_out() {
    let location = fitted("fraunces", &style_of("newsreader")).location;
    assert!(!location.contains_key("WONK") && location.contains_key("wght"));
    assert!(!fitted("recursive", &style_of("inter")).location.contains_key("MONO"));
}

#[test]
fn unsure_measurements_pull_less() {
    let heavy = entry("bitter").measurements.vertical_stem * 1.8;
    let weight = |confidence| fitted("bitter", &with_stem("bitter", heavy, confidence)).location["wght"];
    assert!(entry("bitter").measured_at["wght"] <= weight(0.02) && weight(0.02) < weight(1.0));
}

#[test]
fn a_picture_leads_to_a_fitted_font() {
    let image = draw("open-sans", TEXT, 120.0, &[("wght", 640.0), ("wdth", 85.0)]);
    let location = fitted("open-sans", &analyze(&png(image), TEXT, None).unwrap().style).location;
    assert!((location["wght"] - 640.0).abs() <= 25.0 && (location["wdth"] - 85.0).abs() <= 3.0, "{location:?}");
}

#[test]
fn fonts_and_references_that_cannot_be_fitted_are_explained() {
    let (variable, start) = (entry("inter").font(), &entry("inter").measured_at);
    assert!(matches!(fit(variable, start, &unmeasured()), Err(CannotFit::NothingMeasured)));
    let few_letters = fit(&font("vertical.ttf"), &BTreeMap::new(), &style_of("inter"));
    assert!(matches!(few_letters, Err(CannotFit::MissingLetters)), "{few_letters:?}");
    let base = Base::from_catalog(entry("inter"));
    let still = clean_base(&base, &recipe(&base, vec![], "Quillmark", "Regular")).unwrap();
    assert!(matches!(fit(&still, start, &style_of("inter")), Err(CannotFit::NoAxes)));
}

#[test]
fn uploads_start_at_their_regular_weight() {
    let data = font("vertical.ttf");
    let approval = evaluate(&data, false, Some(Attestation::Owner)).unwrap();
    let base = Base::from_upload(data, approval, None).unwrap();
    let start = base.start_location().unwrap();
    assert_eq!(start["wght"], 400.0);
    let inter = Base::from_catalog(entry("inter"));
    assert_eq!(inter.start_location().unwrap(), entry("inter").measured_at);
}
