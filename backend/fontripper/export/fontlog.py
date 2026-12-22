from fontripper.bases import Base
from fontripper.geometry.recipe import Contrast, Recipe, Round, SetAxes, Slant, Step, Tracking, Weight, Width, XHeight
from fontripper.licensing.gate import Basis
from fontripper.licensing.notices import License

BASIS_LABELS = {
    Basis.CATALOG: "Bundled open-font catalog",
    Basis.DECLARED_LICENSE: "Uploaded font; license declared in the font and confirmed by the user",
    Basis.ATTESTATION: "Uploaded font; user stated that they own it or have written permission to modify it",
}


def _describe(step: Step) -> str:
    match step:
        case SetAxes(location=location):
            return "Set variable axes: " + (", ".join(f"{tag}={value:g}" for tag, value in location.items()) or "none")
        case Weight(percent=p):
            return f"Made strokes {abs(p):g}% {'thicker' if p > 0 else 'thinner'}."
        case Width(percent=p):
            return f"Set letter widths to {p:g}% of the base font's and kept stem thickness."
        case Contrast(percent=p):
            return f"Made horizontal strokes {abs(p):g}% {'thinner' if p > 0 else 'thicker'}."
        case XHeight(percent=p):
            return f"Set the x-height to {p:g}% of the base font's."
        case Slant(degrees=d):
            return f"Slanted the letters {abs(d):g} degrees to the {'right' if d < 0 else 'left'}."
        case Round(corners=c, terminals=t):
            return f"Rounded corners by {c:g}% and stroke ends by {t:g}%."
        case Tracking(amount=a):
            return f"Changed the space between letters by {a:g}/1000 em."


def fontlog(base: Base, recipe: Recipe, other_changes: list[str], *, was_variable: bool) -> str:
    out = recipe.output
    changes = [_describe(step) for step in recipe.steps]
    if was_variable:
        changes.append("Converted to a static font. Axes not listed above stay at their default values.")
    changes.append("Merged overlapping outlines and removed hinting instructions.")
    changes += other_changes
    changes.append(f"Renamed from {base.family} to {out.family} {out.style}, version {out.version}.")

    details = [
        ("Name", base.family),
        ("Source", base.source_url),
        ("SHA-256", base.sha256),
        ("License", base.license if base.license is not License.OTHER else f"See {base.license_file}"),
        ("Basis for use", BASIS_LABELS[base.basis]),
        ("Copyright", " / ".join(base.copyright)),
        ("Reserved Font Names", ", ".join(base.reserved_font_names) or "None found"),
    ]
    title = f"FONTLOG for {out.family} {out.style}"
    lines = [title, "=" * len(title), "", "This is a modified version of the font below, made with FontRipper.", ""]
    lines += ["Base font", "---------"] + [f"{k}: {v}" for k, v in details if v]
    lines += ["", "Changes", "-------"] + [f"{i}. {c}" for i, c in enumerate(changes, 1)]
    return "\n".join(lines) + "\n"
