use fontripper_core::recipe::{Recipe, Step};

fn parse(steps: &str, output: &str) -> Result<Recipe, String> {
    let json = format!(r#"{{"base": {{"id": "x", "sha256": "{:064}"}}, "steps": [{steps}], "output": {output}}}"#, 0);
    Recipe::from_json(&json).map_err(|error| error.to_string())
}

const NAME: &str = r#"{"family": "Quillmark"}"#;

#[test]
fn a_recipe_survives_saving() {
    let steps = r#"{"op": "set_axes", "location": {"wght": 433.33333333333337, "opsz": 12}},
        {"op": "weight", "percent": 10}, {"op": "x_height", "percent": 104.5}, {"op": "slant", "degrees": -8},
        {"op": "round", "corners": 20}, {"op": "tracking", "amount": 12}"#;
    let recipe = parse(steps, NAME).unwrap();
    assert_eq!(recipe.steps[4], Step::Round { corners: 20.0, terminals: 0.0 });
    assert_eq!((recipe.output.style.as_str(), recipe.output.version.as_str()), ("Regular", "1.000"));
    for step in &recipe.steps {
        assert_eq!(serde_json::to_value(step).unwrap()["op"], step.name());
    }
    let saved = recipe.to_json().unwrap();
    assert!(saved.contains("433.33333333333337"));
    let loaded = Recipe::from_json(&saved).unwrap();
    assert_eq!((&loaded, loaded.digest()), (&recipe, recipe.digest()));
}

#[test]
fn later_axis_settings_win() {
    let steps =
        r#"{"op": "set_axes", "location": {"wght": 400, "wdth": 90}}, {"op": "set_axes", "location": {"wght": 500}}"#;
    let location = parse(steps, NAME).unwrap().location();
    assert_eq!(location.into_iter().collect::<Vec<_>>(), [("wdth".to_owned(), 90.0), ("wght".to_owned(), 500.0)]);
}

#[test]
fn bad_recipes_are_explained() {
    let long_name = format!(r#"{{"family": "{}"}}"#, "A".repeat(41));
    let many = vec![r#"{"op": "tracking", "amount": 1}"#; 21].join(",");
    let cases = [
        (r#"{"op": "weight", "percent": 61}"#, NAME, "Weight must be between -40 and 60."),
        (r#"{"op": "round", "terminals": 101}"#, NAME, "Stroke end rounding must be between 0 and 100."),
        (
            r#"{"op": "slant", "degrees": 5}, {"op": "set_axes", "location": {}}"#,
            NAME,
            "Axis settings must come before outline edits.",
        ),
        (&many, NAME, "A recipe can have at most 20 steps."),
        ("", &long_name, "The family name can have at most 40 characters, and the style at most 20."),
        ("", r#"{"family": "A", "version": "1.0"}"#, "The version must look like 1.000."),
        (r#"{"op": "trace"}"#, NAME, "unknown variant"),
        (r#"{"op": "weight", "percent": 1, "extra": 1}"#, NAME, "unknown field"),
    ];
    for (steps, output, message) in cases {
        let error = parse(steps, output).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
}
