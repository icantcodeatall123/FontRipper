//! Writes FONTLOG.txt, the record of where a font came from and what was changed.

use crate::base::Base;
use crate::licensing::{Attestation, Basis, License};
use crate::recipe::{Recipe, Step};

pub fn fontlog(base: &Base, recipe: &Recipe, other_changes: &[String], was_variable: bool) -> String {
    let output = &recipe.output;
    let mut changes: Vec<String> = recipe.steps.iter().map(describe).collect();
    if was_variable {
        changes.push("Converted to a static font. Axes not listed above stay at their default values.".into());
    }
    changes.push("Merged overlapping outlines and removed hinting instructions.".into());
    changes.extend_from_slice(other_changes);
    changes.push(format!(
        "Renamed from {} to {} {}, version {}.",
        base.family, output.family, output.style, output.version
    ));

    let license = match base.license {
        License::Other => format!("See {}", base.license_file),
        license => license.to_string(),
    };
    let reserved = match base.reserved_font_names.join(", ") {
        none if none.is_empty() => "None found".into(),
        names => names,
    };
    let details = [
        ("Name", base.family.clone()),
        ("Source", base.source_url.clone().unwrap_or_default()),
        ("SHA-256", base.sha256.clone()),
        ("License", license),
        ("Basis for use", basis(base.basis).into()),
        ("Copyright", base.copyright.join(" / ")),
        ("Reserved Font Names", reserved),
    ];
    let title = format!("FONTLOG for {} {}", output.family, output.style);
    let mut lines = vec![title.clone(), "=".repeat(title.len()), String::new()];
    lines.push("This is a modified version of the font below, made with FontRipper.".into());
    lines.extend(["", "Base font", "---------"].map(String::from));
    lines.extend(details.iter().filter(|(_, value)| !value.is_empty()).map(|(name, value)| format!("{name}: {value}")));
    lines.extend(["", "Changes", "-------"].map(String::from));
    lines.extend(changes.iter().enumerate().map(|(index, change)| format!("{}. {change}", index + 1)));
    lines.join("\n") + "\n"
}

fn basis(basis: Basis) -> &'static str {
    match basis {
        Basis::Catalog => "Bundled open-font catalog",
        Basis::DeclaredLicense => "Uploaded font; license declared in the font and confirmed by the user",
        Basis::Attestation(Attestation::Owner) => "Uploaded font; user stated that they own it",
        Basis::Attestation(Attestation::WrittenPermission) => {
            "Uploaded font; user stated that they have written permission to modify it"
        }
    }
}

fn describe(step: &Step) -> String {
    let either =
        |value: f64, positive: &'static str, negative: &'static str| if value > 0.0 { positive } else { negative };
    match step {
        Step::SetAxes { location } => {
            let axes: Vec<String> = location.iter().map(|(tag, &value)| format!("{tag}={}", short(value))).collect();
            format!("Set variable axes: {}", if axes.is_empty() { "none".into() } else { axes.join(", ") })
        }
        &Step::Weight { percent } => {
            format!("Made strokes {}% {}.", short(percent.abs()), either(percent, "thicker", "thinner"))
        }
        &Step::Width { percent } => {
            format!("Set letter widths to {}% of the base font's and kept stem thickness.", short(percent))
        }
        &Step::Contrast { percent } => {
            format!("Made horizontal strokes {}% {}.", short(percent.abs()), either(percent, "thinner", "thicker"))
        }
        &Step::XHeight { percent } => format!("Set the x-height to {}% of the base font's.", short(percent)),
        &Step::Slant { degrees } => {
            format!(
                "Slanted the letters {} degrees to the {}.",
                short(degrees.abs()),
                either(-degrees, "right", "left")
            )
        }
        &Step::Round { corners, terminals } => {
            format!("Rounded corners by {}% and stroke ends by {}%.", short(corners), short(terminals))
        }
        &Step::Tracking { amount } => format!("Changed the space between letters by {}/1000 em.", short(amount)),
    }
}

/// Six significant digits without trailing zeros. The recipe has the exact value.
fn short(value: f64) -> String {
    let magnitude = if value == 0.0 { 0 } else { value.abs().log10().floor() as i32 };
    let text = format!("{value:.*}", (5 - magnitude).max(0) as usize);
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').into() } else { text }
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn numbers_are_short() {
        let cases = [
            (400.0, "400"),
            (616.666_666, "616.667"),
            (1.0 / 3.0, "0.333333"),
            (-0.5, "-0.5"),
            (1000.0, "1000"),
            (0.0, "0"),
        ];
        for (value, text) in cases {
            assert_eq!(short(value), text);
        }
    }
}
