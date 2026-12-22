//! Checks what is stored on the PC.

mod common;

use std::fs;
use std::path::Path;

use common::{named, recipe};
use fontripper_core::base::Base;
use fontripper_core::catalog;
use fontripper_core::export::{ExportError, build};
use fontripper_core::library::{FontStore, LibraryError, MAX_FONT_BYTES, ProjectDraft, ProjectStore, Statement};
use fontripper_core::licensing::{Attestation, License};
use fontripper_core::measure::style::ReferenceStyle;
use fontripper_core::recipe::Step;
use tempfile::TempDir;

const OFL: (u16, &str) = (13, "This Font Software is licensed under the SIL Open Font License, Version 1.1.");
const RESERVED: (u16, &str) = (0, "Copyright 2024 Test Foundry, with Reserved Font Name \"Testface\".");

fn folder() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn fonts(folder: &TempDir) -> FontStore {
    FontStore::open(folder.path().join("fonts")).unwrap()
}

fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        fs::read_dir(folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn confirmed() -> Statement {
    Statement { license_confirmed: true, attestation: None }
}

fn owned() -> Statement {
    Statement { license_confirmed: false, attestation: Some(Attestation::Owner) }
}

#[track_caller]
fn refusal<T>(result: Result<T, LibraryError>) -> &'static str {
    match result {
        Err(LibraryError::Refused(refusal)) => refusal.code,
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("it was accepted"),
    }
}

#[test]
fn a_rejected_font_is_not_stored() {
    let folder = folder();
    let store = fonts(&folder);
    let proprietary = named(&[(13, "All rights reserved.")]);
    assert_eq!(refusal(store.add(proprietary.clone(), confirmed(), None)), "no_permission");
    assert_eq!(refusal(store.add(named(&[OFL]), Statement::default(), None)), "license_not_confirmed");
    assert_eq!(refusal(store.add(named(&[OFL]), confirmed(), Some("Do whatever.".into()))), "license_file_mismatch");
    assert_eq!(refusal(store.add(vec![0; MAX_FONT_BYTES + 1], owned(), None)), "too_large");
    assert_eq!(files(&folder.path().join("fonts")), Vec::<String>::new());
    assert_eq!(store.list().items.len(), catalog::entries().len());
}

#[test]
fn added_fonts_keep_their_license_terms_after_a_restart() {
    let folder = folder();
    let data = named(&[RESERVED, (1, "Testface"), OFL]);
    let added = fonts(&folder).add(data.clone(), confirmed(), None).unwrap();

    let store = fonts(&folder);
    let listing = store.list();
    assert_eq!((listing.items.len(), listing.problems.len()), (catalog::entries().len() + 1, 0));
    let found = store.find(&added.id).unwrap();
    assert_eq!((found.data.as_ref(), found.license), (data.as_slice(), License::Ofl));
    assert_eq!(found.reserved_font_names, ["Testface"]);
    assert_eq!((&found.license_text, found.basis), (&added.license_text, added.basis));
    assert!(matches!(build(&found, &recipe(&found, vec![], "Testface Two", "Regular")), Err(ExportError::Name(_))));
}

#[test]
fn names_reserved_only_in_the_license_file_are_kept() {
    let folder = folder();
    let license = String::from_utf8(catalog::entry("bitter").unwrap().license_text().to_vec()).unwrap();
    let added = fonts(&folder).add(named(&[(1, "Other"), OFL]), confirmed(), Some(license)).unwrap();
    assert_eq!(fonts(&folder).find(&added.id).unwrap().reserved_font_names, ["Bitter Pro"]);
}

#[test]
fn a_bundled_font_is_recognized_and_not_stored_again() {
    let folder = folder();
    let entry = catalog::entry("fredoka").unwrap();
    let added = fonts(&folder).add(entry.font().to_vec(), Statement::default(), None).unwrap();
    assert_eq!(added.id, "fredoka");
    assert_eq!(files(&folder.path().join("fonts")), Vec::<String>::new());
}

#[test]
fn a_font_file_swapped_on_disk_is_refused() {
    let folder = folder();
    let added = fonts(&folder).add(named(&[(1, "Mine")]), owned(), None).unwrap();
    let other = fonts(&folder).add(named(&[(1, "Also mine")]), owned(), None).unwrap();
    let path = |base: &Base| folder.path().join("fonts").join(format!("{}.ttf", base.sha256));
    fs::copy(path(&other), path(&added)).unwrap();

    let store = fonts(&folder);
    assert!(store.find(&added.id).is_none() && store.find(&other.id).is_some());
    let problems = store.list().problems;
    assert!(problems.len() == 1 && problems[0].contains("has changed since you added it"), "{problems:?}");
}

#[test]
fn a_stored_record_cannot_skip_the_license_gate() {
    let folder = folder();
    let added = fonts(&folder).add(named(&[(1, "Mine")]), owned(), None).unwrap();
    let record = folder.path().join("fonts").join(format!("{}.json", added.sha256));
    let json = fs::read_to_string(&record).unwrap();
    assert!(json.contains("\"owner\""));
    fs::write(&record, json.replace("\"owner\"", "null")).unwrap();
    let store = fonts(&folder);
    assert!(store.find(&added.id).is_none());
    assert!(store.list().problems[0].contains("not in the open-font catalog"));
}

fn draft(name: &str) -> ProjectDraft {
    let base = Base::from_catalog(catalog::entry("bitter").unwrap());
    let reference = r#"{"normalized_by":"cap_height","measurements":{MEASURED}}"#;
    let measured = serde_json::to_value(catalog::entry("bitter").unwrap().measurements).unwrap();
    let measured = measured.as_object().unwrap().iter();
    let measured: Vec<String> = measured
        .map(|(name, value)| format!(r#""{name}":{{"value":{value},"confidence":0.9,"missing":null}}"#))
        .collect();
    ProjectDraft {
        name: name.into(),
        recipe: recipe(
            &base,
            vec![Step::Slant { degrees: -7.1 }, Step::Tracking { amount: 12.5 }],
            "Quillmark",
            "Bold",
        ),
        reference: Some(ReferenceStyle::from_json(&reference.replace("MEASURED", &measured.join(","))).unwrap()),
    }
}

#[test]
fn projects_survive_a_restart_and_can_be_changed_and_deleted() {
    let folder = folder();
    let open = || ProjectStore::open(folder.path().join("projects")).unwrap();
    let first = open().save(draft("Poster"), None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let second = open().save(ProjectDraft { reference: None, ..draft("Größe 😀") }, None).unwrap();
    assert_eq!(open().list().unwrap().items, [second.clone(), first.clone()]);

    std::thread::sleep(std::time::Duration::from_millis(5));
    let renamed = open().save(draft("Renamed"), Some(first.id)).unwrap();
    assert_eq!((renamed.id, renamed.draft.name.as_str()), (first.id, "Renamed"));
    assert_eq!(open().list().unwrap().items, [renamed, second.clone()]);

    open().delete(first.id).unwrap();
    assert_eq!(open().list().unwrap().items, [second]);
    assert!(matches!(open().delete(first.id), Err(LibraryError::NoSuchProject)));
    assert!(matches!(open().save(draft("Gone"), Some(first.id)), Err(LibraryError::NoSuchProject)));
    // Nothing is left over from writing.
    assert_eq!(files(&folder.path().join("projects")).len(), 1);
}

#[test]
fn unusable_projects_are_not_saved() {
    let folder = folder();
    let store = ProjectStore::open(folder.path().to_owned()).unwrap();
    let mut out_of_range = draft("Poster");
    out_of_range.recipe.steps = vec![Step::Slant { degrees: 80.0 }];
    for draft in [draft(""), draft("  "), draft(&"a".repeat(81)), out_of_range] {
        assert!(matches!(store.save(draft, None), Err(LibraryError::Invalid(_))));
    }
    assert_eq!(files(folder.path()), Vec::<String>::new());
}

#[test]
fn a_damaged_project_is_reported_and_the_others_still_open() {
    let folder = folder();
    let store = ProjectStore::open(folder.path().to_owned()).unwrap();
    let (good, bad) = (store.save(draft("Good"), None).unwrap(), store.save(draft("Bad"), None).unwrap());
    let path = folder.path().join(format!("{}.json", bad.id.simple()));
    fs::write(&path, &fs::read(&path).unwrap()[..100]).unwrap();
    fs::write(folder.path().join("notes.json"), "{}").unwrap();

    let listing = store.list().unwrap();
    assert_eq!(listing.items, [good]);
    assert_eq!(listing.problems.len(), 2);
    assert!(listing.problems.iter().any(|problem| problem.contains(&bad.id.simple().to_string())));
}

#[test]
fn saved_projects_hold_no_image_and_no_letter_shapes() {
    let folder = folder();
    let store = ProjectStore::open(folder.path().to_owned()).unwrap();
    let project = store.save(draft("Poster"), None).unwrap();
    let json = fs::read_to_string(folder.path().join(format!("{}.json", project.id.simple()))).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&json).unwrap();
    let keys = |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&saved), ["name", "recipe", "reference", "updated_at"]);
    assert_eq!(keys(&saved["reference"]), ["measurements", "normalized_by"]);
}
