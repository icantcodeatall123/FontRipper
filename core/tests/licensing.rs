mod common;

use common::named;
use fontripper_core::base::Base;
use fontripper_core::catalog;
use fontripper_core::licensing::{
    Attestation, Basis, License, check_export_name, evaluate, license_of_file, reserved_font_names, trademark_names,
};
use write_fonts::FontBuilder;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::types::Tag;

const COPYRIGHT: u16 = 0;
const FAMILY: u16 = 1;
const TRADEMARK: u16 = 7;
const LICENSE: u16 = 13;
const LICENSE_URL: u16 = 14;
const OFL: (u16, &str) = (LICENSE, "This Font Software is licensed under the SIL Open Font License, Version 1.1.");
const OFL_URL: (u16, &str) = (LICENSE_URL, "https://openfontlicense.org");
const PROPRIETARY: [(u16, &str); 2] = [
    (LICENSE, "This font is the property of Test Foundry. Modification is prohibited."),
    (LICENSE_URL, "https://example.com/eula"),
];

fn rejection(data: &[u8], confirmed: bool, attestation: Option<Attestation>) -> &'static str {
    let refusal = evaluate(data, confirmed, attestation).unwrap_err();
    assert!(!refusal.message.is_empty());
    refusal.code
}

fn upload(data: Vec<u8>, supplied: Option<&str>) -> Result<Base, fontripper_core::licensing::Refusal> {
    let approval = evaluate(&data, true, Some(Attestation::Owner)).unwrap();
    Base::from_upload(data, approval, supplied)
}

#[test]
fn unknown_proprietary_font_is_rejected() {
    for confirmed in [false, true] {
        assert_eq!(rejection(&named(&PROPRIETARY), confirmed, None), "no_permission");
        assert_eq!(rejection(&named(&[(FAMILY, "Test Face")]), confirmed, None), "no_permission");
    }
}

#[test]
fn catalog_font_is_accepted_by_its_hash_alone() {
    let mut data = catalog::entry("fredoka").unwrap().font().to_vec();
    assert_eq!(evaluate(&data, false, None).unwrap().basis, Basis::Catalog);
    data.push(0);
    assert_eq!(rejection(&data, false, None), "license_not_confirmed");
}

#[test]
fn declared_license_needs_confirmation() {
    let data = named(&[OFL, OFL_URL]);
    assert_eq!(rejection(&data, false, None), "license_not_confirmed");
    let approval = evaluate(&data, true, None).unwrap();
    assert_eq!((approval.basis, approval.license), (Basis::DeclaredLicense, License::Ofl));

    let apache = named(&[(LICENSE, "Licensed under the Apache License, Version 2.0")]);
    assert_eq!(evaluate(&apache, true, None).unwrap().license, License::Apache);
}

#[test]
fn misleading_declarations_are_not_accepted() {
    let cases: [&[(u16, &str)]; 4] = [
        &[(LICENSE, "This font is not licensed under the SIL Open Font License.")],
        &[(LICENSE, "All rights reserved."), OFL_URL],
        &[OFL, (LICENSE_URL, "http://www.apache.org/licenses/LICENSE-2.0")],
        &[(LICENSE_URL, "https://example.com/?next=https://openfontlicense.org")],
    ];
    for names in cases {
        assert_eq!(rejection(&named(names), true, None), "no_permission", "{names:?}");
    }
}

#[test]
fn attestation_is_accepted_and_recorded() {
    for attestation in [Attestation::Owner, Attestation::WrittenPermission] {
        let approval = evaluate(&named(&PROPRIETARY), false, Some(attestation)).unwrap();
        assert_eq!((approval.basis, approval.license), (Basis::Attestation(attestation), License::Other));
        let approval = evaluate(&named(&[OFL]), false, Some(attestation)).unwrap();
        assert_eq!(approval.license, License::Ofl, "attesting must not drop a declared license");
    }
}

#[test]
fn unusable_files_are_rejected() {
    let truetype = [0, 1, 0, 0];
    let source = named(&[OFL]);
    let mut without_outlines = FontBuilder::new();
    for record in FontRef::new(&source).unwrap().table_directory().table_records() {
        if record.tag() != Tag::new(b"glyf") {
            let table = FontRef::new(&source).unwrap().table_data(record.tag()).unwrap().as_bytes().to_vec();
            without_outlines.add_raw(record.tag(), table);
        }
    }
    let cases: [(Vec<u8>, &str); 7] = [
        ([b"OTTO".as_slice(), &[0; 100]].concat(), "unsupported_format"),
        (b"\x89PNG".to_vec(), "unsupported_format"),
        (Vec::new(), "unsupported_format"),
        ([truetype.as_slice(), &[0xFF; 100]].concat(), "invalid_font"),
        (truetype.to_vec(), "invalid_font"),
        (source[..source.len() / 2].to_vec(), "invalid_font"),
        (without_outlines.build(), "invalid_font"),
    ];
    for (data, code) in cases {
        assert_eq!(rejection(&data, true, Some(Attestation::Owner)), code);
    }
}

#[test]
fn reserved_names_are_parsed() {
    let cases: [(&str, &[&str]); 7] = [
        (
            "Copyright 2011 X (http://x.com)\nwith Reserved Font Name \"Bitter Pro\".\n\nThis Font Software",
            &["Bitter Pro"],
        ),
        ("(http://www.adobe.com/), with Reserved Font Name 'Source'. All Rights Reserved. Source is", &["Source"]),
        ("with Reserved Font Names \"Foo\", \"Foo Sans\" and \"Bar\".", &["Foo", "Foo Sans", "Bar"]),
        ("Copyright (c) 2010, Someone, with Reserved Font Name Lobster.", &["Lobster"]),
        ("with Reserved Font Names Alpha and Beta.\nThis Font Software is licensed", &["Alpha", "Beta"]),
        ("the foundry's fonts, with Reserved Font Name Foundry's Own.", &["Foundry's Own"]),
        ("Copyright 2020 The Inter Project Authors", &[]),
    ];
    for (text, expected) in cases {
        assert_eq!(reserved_font_names([text]), expected, "{text}");
    }
    let body = std::str::from_utf8(catalog::entry("inter").unwrap().license_text()).unwrap();
    assert!(reserved_font_names([body]).is_empty(), "the license itself reserves nothing");
}

#[test]
fn trademarks_are_parsed() {
    let cases: [(&str, &[&str]); 3] = [
        ("Inter UI and Inter is a trademark of rsms.", &["Inter UI", "Inter"]),
        ("Roboto is a registered trademark of Google, Inc.", &["Roboto"]),
        ("All rights reserved. \"Foo Sans\" is a trademark of Foo.", &["Foo Sans"]),
    ];
    for (text, expected) in cases {
        assert_eq!(trademark_names([text]), expected, "{text}");
    }
}

fn name_refusal(family: &str, style: &str, reserved: &[&str], protected: &[&str]) -> Option<&'static str> {
    let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    check_export_name(family, style, &owned(reserved), &owned(protected)).err().map(|refusal| refusal.code)
}

#[test]
fn reserved_names_are_blocked_anywhere() {
    for family in ["Bitter Pro", "My BitterPro Two", "bitter-pro", "BITTERPROX"] {
        assert_eq!(name_refusal(family, "Regular", &["Bitter Pro"], &[]), Some("reserved_font_name"), "{family}");
    }
    assert_eq!(name_refusal("Foo Bitter", "Pro", &["Bitter Pro"], &[]), Some("reserved_font_name"));
    assert_eq!(name_refusal("Strasse Sans", "Regular", &["Straße"], &[]), Some("reserved_font_name"));
    assert_eq!(name_refusal("Ed Sans", "Regular", &["Ed"], &[]), Some("reserved_font_name"));
    assert_eq!(name_refusal("Medium Rare", "Regular", &["Ed"], &[]), None);
}

#[test]
fn base_names_and_trademarks_are_blocked_as_words() {
    for family in ["Roboto", "Roboto Remix", "RobotoRemix", "New ROBOTO", "MYRoboto", "Roboto2"] {
        assert_eq!(
            name_refusal(family, "Regular", &[], &["Roboto Flex", "Roboto"]),
            Some("base_font_name"),
            "{family}"
        );
    }
    assert_eq!(name_refusal("Winter Light", "Regular", &[], &["Inter"]), None);
}

#[test]
fn malformed_names_are_blocked() {
    for family in ["", " Foo", "Foo ", "9Lives", "Foo  Bar", "Föo", "Fоo", "Foo/../Bar", "Foo\"", "-Foo", "Foo\n"] {
        assert_eq!(name_refusal(family, "Regular", &[], &[]), Some("invalid_name"), "{family:?}");
    }
    assert_eq!(name_refusal("Foo", "", &[], &[]), Some("invalid_name"));
}

#[test]
fn uploads_keep_every_notice() {
    let copyright = (COPYRIGHT, "Copyright 2024 Test Foundry, with Reserved Font Name \"Quarto\"");
    let trademark = (TRADEMARK, "Quartz is a trademark of Test Foundry.");
    let base = upload(named(&[copyright, (FAMILY, "Quarto Sans"), trademark, OFL]), None).unwrap();
    assert_eq!((base.family.as_str(), base.license_file.as_str()), ("Quarto Sans", "OFL.txt"));
    assert_eq!((base.reserved_font_names, base.trademarks), (vec!["Quarto".to_owned()], vec!["Quartz".to_owned()]));
    let text = String::from_utf8(base.license_text).unwrap();
    assert!(text.starts_with(copyright.1) && license_of_file(&text) == License::Ofl);

    let base = upload(named(&[copyright, trademark, PROPRIETARY[0], PROPRIETARY[1]]), Some("My permission")).unwrap();
    let text = String::from_utf8(base.license_text).unwrap();
    for notice in [copyright.1, trademark.1, PROPRIETARY[0].1, PROPRIETARY[1].1, "My permission"] {
        assert!(text.contains(notice), "{notice}");
    }
}

#[test]
fn an_upload_inherits_what_the_catalog_knows_is_reserved() {
    let entry = catalog::entry("bitter").unwrap();
    assert!(!entry.reserved_font_names.is_empty());
    let base = upload(named(&[(FAMILY, "Bitter"), OFL]), None).unwrap();
    assert_eq!(base.reserved_font_names, entry.reserved_font_names);
}

#[test]
fn a_license_file_must_match_the_declared_license() {
    let apache = std::str::from_utf8(catalog::entry("roboto-slab").unwrap().license_text()).unwrap();
    assert_eq!(upload(named(&[OFL]), Some(apache)).unwrap_err().code, "license_file_mismatch");
}

#[test]
fn catalog_files_match_their_entries() {
    let entries = catalog::entries();
    assert!((8..=12).contains(&entries.len()) && catalog::entry("roboto-flex").is_some());
    for style in ["sans", "serif", "slab", "mono", "rounded"] {
        assert!(entries.iter().any(|entry| entry.style_class == style), "{style}");
    }
    for entry in entries {
        assert_eq!(catalog::sha256(entry.font()), entry.sha256, "{}", entry.id);
        assert!(FontRef::new(entry.font()).unwrap().fvar().is_ok());
        assert!(entry.source_url.starts_with("https://github.com/"));
        let declared = evaluate(entry.font(), false, None).unwrap().license;
        assert_eq!(declared, entry.license, "{}", entry.id);
        assert_eq!(license_of_file(std::str::from_utf8(entry.license_text()).unwrap()), entry.license, "{}", entry.id);
    }
}
