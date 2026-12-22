//! Checks that reference images are read and measured correctly.

mod common;

use common::picture::{SPECIMEN, draw, png};
use common::{folder, for_each_font};
use fontripper_core::catalog;
use fontripper_core::fitting::fit;
use fontripper_core::matching::rank;
use fontripper_core::measure::reference::{Analysis, Correction, ReferenceError, Segment, analyze};
use fontripper_core::measure::style::{Property, Unit, Value};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GrayImage, ImageEncoder, Luma, Rgba, RgbaImage, imageops};

fn read(image: &GrayImage, text: &str) -> Analysis {
    analyze(&png(image.clone()), text, None).unwrap()
}

fn number(result: &Analysis, property: Property) -> f64 {
    match result.style.measurements[&property].value {
        Some(Value::Number(value)) => value,
        other => panic!("{property:?} is {other:?}"),
    }
}

fn known(id: &str, property: Property) -> f64 {
    match catalog::entry(id).unwrap().measurements.get(property) {
        Value::Number(value) => value,
        Value::Flag(_) => panic!("{property:?} is not a number"),
    }
}

/// Allows the 5% error that the project aims for.
#[track_caller]
fn assert_known(result: &Analysis, id: &str, properties: &[Property]) {
    for &property in properties {
        let (actual, expected) = (number(result, property), known(id, property));
        assert!((actual / expected - 1.0).abs() <= 0.05, "{id} {property:?}: {actual} instead of {expected}");
    }
}

#[track_caller]
fn assert_same(a: &Analysis, b: &Analysis) {
    for property in Property::ALL {
        match (a.style.measurements[&property].value, b.style.measurements[&property].value) {
            (Some(Value::Number(a)), Some(Value::Number(b))) => {
                assert!((a - b).abs() <= 1e-3, "{property:?}: {a} and {b}");
            }
            (a, b) => assert_eq!(a, b, "{property:?}"),
        }
    }
}

fn texts(result: &Analysis) -> Vec<&str> {
    result.segments.iter().map(|segment| segment.text.as_str()).collect()
}

/// Every letter with the boxes of its marks. The versions number the marks in a different order.
fn boxed_letters(analysis: &serde_json::Value) -> Vec<(String, String)> {
    let marks = analysis["marks"].as_array().unwrap();
    let edges = |id: &serde_json::Value| marks.iter().find(|mark| mark["id"] == *id).unwrap()["box"].to_string();
    let boxed = |segment: &serde_json::Value| {
        let mut boxes: Vec<String> = segment["marks"].as_array().unwrap().iter().map(edges).collect();
        boxes.sort();
        (format!("{} on line {}", segment["text"], segment["line"]), boxes.join(" "))
    };
    analysis["segments"].as_array().unwrap().iter().map(boxed).collect()
}

#[test]
fn images_measure_and_fit_like_the_python_version() {
    let cases = std::fs::read_to_string(folder("tests/reference/images.json")).unwrap();
    let cases: Vec<serde_json::Value> = serde_json::from_str(&cases).unwrap();
    assert_eq!(cases.len(), 4);
    for case in &cases {
        let (file, expected) = (case["file"].as_str().unwrap(), &case["analysis"]);
        let data = std::fs::read(folder("tests/reference").join(file)).unwrap();
        let result = analyze(&data, case["text"].as_str().unwrap(), None).unwrap();
        let found = serde_json::to_value(&result).unwrap();
        for part in ["width", "height", "angle", "warnings", "normalized_by"] {
            assert_eq!(found[part], expected[part], "{file} {part}");
        }
        assert_eq!(boxed_letters(&found), boxed_letters(expected), "{file}");
        for (name, expected) in expected["measurements"].as_object().unwrap() {
            let found = &found["measurements"][name];
            assert_eq!(found["missing"], expected["missing"], "{file} {name}");
            let near = |key: &str, allowed: f64| match (found[key].as_f64(), expected[key].as_f64()) {
                (Some(found), Some(expected)) => (found - expected).abs() <= allowed,
                _ => found[key] == expected[key],
            };
            // Decoders and rotation round pixels slightly differently.
            assert!(near("value", 1e-3) && near("confidence", 0.011), "{file} {name}: {found} instead of {expected}");
        }
        let ranked: Vec<String> = rank(&result.style).into_iter().map(|found| found.base_id).collect();
        assert_eq!(serde_json::json!(ranked), case["ranked"], "{file}");
        let entry = catalog::entry(case["font"].as_str().unwrap()).unwrap();
        let fitted = fit(entry.font(), &entry.measured_at, &result.style).unwrap();
        let expected = case["fit"]["distance"].as_f64().unwrap();
        assert!(fitted.distance <= expected + 0.002, "{file}: {} instead of {expected}", fitted.distance);
    }
}

#[test]
fn measurements_match_known_values_at_200_px() {
    for_each_font(|entry| {
        let result = read(&draw(&entry.id, SPECIMEN, 200.0, &[]), SPECIMEN);
        let others = [Property::SlantDegrees, Property::CornerRoundness, Property::HasSerifs];
        let ratios: Vec<Property> = Property::ALL.into_iter().filter(|property| !others.contains(property)).collect();
        assert_known(&result, &entry.id, &ratios);
        let off = |property| (number(&result, property) - known(&entry.id, property)).abs();
        assert!(off(Property::SlantDegrees) <= 0.5, "{}", entry.id);
        // A percentage has no meaning for the many fonts whose corners are perfectly square.
        assert!(off(Property::CornerRoundness) <= 0.05, "{}", entry.id);
        let serifs = result.style.measurements[&Property::HasSerifs].value;
        assert_eq!(serifs, Some(Value::Flag(entry.measurements.has_serifs)), "{}", entry.id);
    });
}

#[test]
fn slant_is_measured_and_does_not_disturb_widths() {
    let at = |slant: f64| read(&draw("roboto-flex", "Hann box dip", 150.0, &[("slnt", slant)]), "Hann box dip");
    let upright = at(0.0);
    for slant in [-4.0, -10.0] {
        let leaning = at(slant);
        assert!((number(&leaning, Property::SlantDegrees) + slant).abs() <= 0.5);
        for property in [Property::VerticalStem, Property::Spacing, Property::XHeightRatio] {
            let ratio = number(&leaning, property) / number(&upright, property);
            assert!((ratio - 1.0).abs() <= 0.05, "{slant} {property:?}: {ratio}");
        }
    }
}

/// Dark text on a page of any color.
fn colored(image: &GrayImage, page: [u8; 3], ink: [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        let light = f32::from(image.get_pixel(x, y).0[0]) / 255.0;
        let blend = |channel: usize| (f32::from(ink[channel]) * (1.0 - light) + f32::from(page[channel]) * light) as u8;
        Rgba([blend(0), blend(1), blend(2), 255])
    })
}

#[test]
fn colors_and_transparency_do_not_change_the_result() {
    let image = draw("open-sans", "Hann box", 100.0, &[]);
    let expected = read(&image, "Hann box");
    let negative = GrayImage::from_fn(image.width(), image.height(), |x, y| Luma([255 - image.get_pixel(x, y).0[0]]));
    assert_same(&read(&negative, "Hann box"), &expected);
    for shade in [0, 255] {
        let clear = RgbaImage::from_fn(image.width(), image.height(), |x, y| {
            Rgba([shade, shade, shade, 255 - image.get_pixel(x, y).0[0]])
        });
        assert_same(&analyze(&png(clear), "Hann box", None).unwrap(), &expected);
    }
    let result = analyze(&png(colored(&image, [250, 230, 180], [120, 20, 60])), "Hann box", None).unwrap();
    assert_known(&result, "open-sans", &[Property::XHeightRatio, Property::AscenderRatio, Property::VerticalStem]);
}

#[test]
fn pure_black_and_white_images_can_be_read() {
    let mut image = draw("open-sans", "Hann box", 200.0, &[]);
    image.pixels_mut().for_each(|pixel| pixel.0[0] = if pixel.0[0] < 128 { 0 } else { 255 });
    assert_known(&read(&image, "Hann box"), "open-sans", &[Property::XHeightRatio, Property::VerticalStem]);
}

#[test]
fn sideways_phone_photos_are_turned_upright() {
    let image = draw("open-sans", "Hann box", 120.0, &[]);
    let sideways = imageops::rotate270(&image);
    let mut data = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut data, 90);
    // A minimal EXIF block that says "rotate 90 degrees clockwise to view".
    encoder.set_exif_metadata(b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec()).unwrap();
    encoder.write_image(&sideways, sideways.width(), sideways.height(), image::ExtendedColorType::L8).unwrap();
    let result = analyze(&data, "Hann box", None).unwrap();
    assert_eq!((result.image_width as u32, result.image_height as u32), image.dimensions());
    assert_eq!(result.warnings, Vec::<String>::new());
}

#[test]
fn large_images_are_reduced_without_losing_accuracy() {
    let image = draw("open-sans", "Hann box", 700.0, &[]);
    assert!(image.width() > 3000);
    let result = read(&image, "Hann box");
    assert_eq!(result.image_width, 3000);
    let measured = [Property::XHeightRatio, Property::VerticalStem, Property::HorizontalStem, Property::Contrast];
    assert_known(&result, "open-sans", &measured);
}

#[test]
fn multi_part_characters_are_grouped() {
    for text in ["Lijst: jij!", "He said \"no\"?", "\u{dc}ber fa\u{e7}ade", "Two\nlines ij", "a=b; 50%\u{2026}"] {
        let result = read(&draw("open-sans", text, 120.0, &[]), text);
        let expected: Vec<String> = text.chars().filter(|c| !c.is_whitespace()).map(String::from).collect();
        assert_eq!(texts(&result), expected);
        assert_eq!(result.warnings, Vec::<String>::new());
    }
}

/// The first and last inked column of every letter that stands apart from its neighbors.
fn inked_columns(image: &GrayImage) -> Vec<(u32, u32)> {
    let mut found: Vec<(u32, u32)> = Vec::new();
    for x in (0..image.width()).filter(|&x| (0..image.height()).any(|y| image.get_pixel(x, y).0[0] < 128)) {
        match found.last_mut() {
            Some(last) if last.1 + 1 == x => last.1 = x,
            _ => found.push((x, x)),
        }
    }
    found
}

fn fill(image: &mut GrayImage, columns: std::ops::Range<u32>, rows: std::ops::Range<u32>, shade: u8) {
    for y in rows {
        columns.clone().for_each(|x| image.put_pixel(x, y, Luma([shade])));
    }
}

#[test]
fn touching_letters_are_reported_and_skipped() {
    let mut image = draw("open-sans", "Hnx", 120.0, &[]);
    let letters = inked_columns(&image);
    // Joins the H and n with a bar above the baseline, which sits at 180.
    fill(&mut image, letters[0].1 - 5..letters[1].0 + 5, 150..156, 0);
    let result = read(&image, "Hnx");
    assert_eq!(texts(&result), ["Hn", "x"]);
    assert_eq!(result.warnings, ["These letters touch, so they are not measured: Hn."]);
    assert_eq!(result.style.measurements[&Property::VerticalStem].value, None);
}

#[test]
fn letters_in_an_unusual_number_of_parts_are_reported() {
    let mut image = draw("open-sans", "Hno", 120.0, &[]);
    let (start, end) = inked_columns(&image)[2];
    // Cuts the o in half.
    fill(&mut image, start..end + 1, 130..136, 255);
    let warnings = read(&image, "Hno").warnings;
    assert_eq!(warnings, ["These letters have an unusual number of parts, so check their boxes: o."]);
}

#[test]
fn wrong_text_is_reported() {
    let image = draw("roboto-serif", "Hannah dip", 90.0, &[]);
    let result = read(&image, "Hamah dip");
    assert_eq!(texts(&result).iter().filter(|text| text.is_empty()).count(), 1);
    assert_eq!(result.warnings, ["1 mark could not be matched to a letter."]);
}

#[test]
fn missing_letters_give_no_value_instead_of_a_guess() {
    let result = read(&draw("open-sans", "vvv", 120.0, &[]), "vvv");
    let absent = [
        Property::XHeightRatio,
        Property::AscenderRatio,
        Property::DescenderRatio,
        Property::Contrast,
        Property::Spacing,
        Property::HasSerifs,
    ];
    for property in absent {
        let measured = &result.style.measurements[&property];
        assert_eq!((measured.value, measured.confidence), (None, 0.0), "{property:?}");
        assert!(measured.missing.is_some());
    }
}

#[test]
fn without_capitals_values_use_x_height_with_lower_confidence() {
    let at = |text: &str| read(&draw("open-sans", text, 150.0, &[]), text);
    let (lower, mixed) = (at("hannah dip"), at("Hannah dip"));
    assert_eq!((lower.style.normalized_by, mixed.style.normalized_by), (Some(Unit::XHeight), Some(Unit::CapHeight)));
    assert_eq!(lower.style.measurements[&Property::XHeightRatio].value, None);
    let expected = known("open-sans", Property::AscenderRatio) / known("open-sans", Property::XHeightRatio);
    assert!((number(&lower, Property::AscenderRatio) / expected - 1.0).abs() <= 0.05);
    for property in [Property::AscenderRatio, Property::Spacing, Property::VerticalStem] {
        let confidence = |result: &Analysis| result.style.measurements[&property].confidence;
        assert!(confidence(&lower) < confidence(&mixed), "{property:?}");
    }
}

#[test]
fn confidence_falls_with_image_size() {
    let [small, large] = [20.0, 200.0].map(|size| {
        let result = read(&draw("open-sans", "Hann box", size, &[]), "Hann box");
        result.style.measurements[&Property::VerticalStem].confidence
    });
    assert!(small < 0.5 && 0.5 < large, "{small} {large}");
}

#[test]
fn a_corrected_mapping_replaces_the_automatic_one() {
    let data = png(draw("open-sans", "Hann box", 120.0, &[]));
    let (wrong, right) = (analyze(&data, "Hamm box", None).unwrap(), analyze(&data, "Hann box", None).unwrap());
    let renamed = |(segment, good): (&Segment, &Segment)| Segment { text: good.text.clone(), ..segment.clone() };
    let segments = wrong.segments.iter().zip(&right.segments).map(renamed).collect();
    let fixed = analyze(&data, "Hamm box", Some(&Correction { angle: wrong.angle, segments })).unwrap();
    assert_same(&fixed, &right);

    let only_first = Correction { angle: right.angle, segments: vec![right.segments[0].clone()] };
    let ignored = analyze(&data, "Hann box", Some(&only_first)).unwrap();
    assert_eq!(ignored.style.measurements[&Property::Contrast].value, None);
}

#[test]
fn impossible_corrections_are_refused() {
    let data = png(draw("open-sans", "Hann", 60.0, &[]));
    let refused = |angle: f64, marks: &[&[u32]]| {
        let segments = marks.iter().map(|marks| Segment { text: "H".into(), marks: marks.to_vec(), line: 0 }).collect();
        analyze(&data, "Hann", Some(&Correction { angle, segments })).err()
    };
    let marks: [&[&[u32]]; 3] = [&[&[999]], &[&[1], &[1]], &[&[]]];
    for marks in marks {
        assert_eq!(refused(0.0, marks), Some(ReferenceError::WrongCorrection), "{marks:?}");
    }
    for angle in [f64::NAN, 90.0, f64::INFINITY] {
        assert_eq!(refused(angle, &[&[1]]), Some(ReferenceError::WrongCorrection), "{angle}");
    }
}

#[test]
fn unusable_images_are_explained() {
    let plain = |side: u32, shade: u8| png(GrayImage::from_pixel(side, side, Luma([shade])));
    let good = png(draw("open-sans", "Hann", 60.0, &[]));
    // Claims to be 60,000 pixels wide and tall, which must be refused before any memory is set aside for it.
    let mut huge = good.clone();
    huge[16..24].copy_from_slice(&[0, 0, 0xEA, 0x60, 0, 0, 0xEA, 0x60]);
    let specks = GrayImage::from_fn(400, 400, |x, y| Luma([if x % 10 < 4 && y % 10 < 4 { 0 } else { 255 }]));
    let faint = GrayImage::from_fn(200, 200, |x, _| Luma([if x > 90 && x < 110 { 240 } else { 250 }]));
    let cases = [
        (b"GIF89a".to_vec(), "Hann", "Choose a PNG or JPG image."),
        (b"\x89PNG\r\n\x1a\n broken".to_vec(), "Hann", "damaged"),
        (good[..good.len() / 2].to_vec(), "Hann", "damaged"),
        (huge, "Hann", "damaged"),
        (plain(4, 0), "Hann", "too small"),
        (plain(100, 255), "Hann", "No text was found"),
        (png(specks), "Hann", "too much detail"),
        (png(faint), "Hann", "too similar"),
        (good.clone(), " \n", "Type the text"),
        (good, &"Hann ".repeat(41), "at most 200 characters"),
    ];
    for (data, text, reason) in cases {
        let error = analyze(&data, text, None).err().unwrap().to_string();
        assert!(error.contains(reason), "{error} instead of {reason}");
    }
}

#[test]
fn damaged_images_never_crash() {
    let image = draw("open-sans", "Hann box", 24.0, &[]);
    let mut photo = Vec::new();
    DynamicImage::from(image.clone()).write_with_encoder(JpegEncoder::new_with_quality(&mut photo, 80)).unwrap();
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut read = 0;
    for round in 0..300 {
        let mut damaged = if round % 2 == 0 { photo.clone() } else { png(image.clone()) };
        for _ in 0..=random(3) {
            let at = random(damaged.len());
            damaged[at] = random(256) as u8;
        }
        // Either result is fine. A panic would fail the test.
        read += usize::from(analyze(&damaged, "Hann box", None).is_ok());
    }
    assert!(read > 30, "only {read} could be read");
}

#[test]
fn the_result_contains_no_letter_shapes() {
    let result = serde_json::to_value(read(&draw("open-sans", "Hann", 60.0, &[]), "Hann")).unwrap();
    let keys = |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    let page = ["angle", "height", "image_height", "image_width", "marks", "measurements", "normalized_by", "segments"];
    assert_eq!(keys(&result), [page.as_slice(), &["warnings", "width"]].concat());
    for mark in result["marks"].as_array().unwrap() {
        assert_eq!(keys(mark), ["box", "id"]);
        assert_eq!(mark["box"].as_array().unwrap().len(), 4);
    }
    assert!(result["segments"].as_array().unwrap().iter().all(|segment| keys(segment) == ["line", "marks", "text"]));
    let measurements = result["measurements"].as_object().unwrap();
    assert_eq!(measurements.len(), Property::ALL.len());
    assert!(measurements.values().all(|measured| keys(measured) == ["confidence", "missing", "value"]));
}
