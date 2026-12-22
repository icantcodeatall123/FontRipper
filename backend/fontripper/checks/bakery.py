"""Runs FontBakery on the output and on the unmodified base, and explains what the edits introduced."""

import json
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path

from fontripper.checks.findings import Finding, Severity

SOURCE = "FontBakery"
TIMEOUT_SECONDS = 180
"""The slowest catalog font, Inter, takes about 15 seconds."""

EXPLANATIONS = {
    "STAT_in_statics": ("Leftover style table", "The font still lists variable-font styles."),
    "alt_caron": ("Caron accents", "The caron on letters such as ď and ľ may not have its usual comma-like form."),
    "base_has_width": ("Characters without width", "Some characters that should take up space have a width of zero."),
    "caps_vertically_centered": ("Capitals are not centered", "Capitals sit off-center in the line height."),
    "case_mapping": ("Missing case pairs", "Some letters lack their uppercase or lowercase partner."),
    "contour_count": ("Unusual number of outlines", "Some letters have more or fewer outlines than most fonts do."),
    "empty_letters": ("Empty letters", "Some letters have no drawing."),
    "family/win_ascent_and_descent": ("Clipping on Windows", "Tall glyphs may be cut off on Windows."),
    "fontdata_namecheck": ("Name in use", "Another font may already use this name."),
    "gpos_kerning_info": ("No kerning", "The font has no kerning, so some letter pairs may look too far apart."),
    "legacy_accents": (
        "Old-style accents",
        "Some accented letters use the standalone accents instead of combining ones.",
    ),
    "ligature_carets": ("Cursor in ligatures", "The text cursor can't stop inside ligatures such as “fi”."),
    "mandatory_glyphs": (
        "Missing-character box",
        "The glyph that stands in for missing characters is blank or misplaced.",
    ),
    "math_signs_width": ("Math sign widths", "Math signs have different widths, so formulas may not line up."),
    "name/family_and_style_max_length": ("Long font name", "The family and style names may be too long for some apps."),
    "name/italic_names": ("Italic naming", "The name records for an italic style are inconsistent."),
    "nested_components": (
        "Nested parts",
        "Some glyphs reuse a glyph that itself reuses another. Some printers fail on this.",
    ),
    "no_mac_entries": ("Old Mac names", "The font has name records in an outdated Mac format."),
    "opentype/caret_slope": ("Cursor angle", "The text cursor's angle does not match the slant of the letters."),
    "opentype/fsselection": ("Style flags", "The font's bold and italic flags do not match its style name."),
    "opentype/gdef_mark_chars": ("Accent labels", "Some accents are not labeled as accents."),
    "opentype/gdef_non_mark_chars": ("Accent labels", "Some characters are labeled as accents but are not."),
    "opentype/gdef_spacing_marks": ("Accents with width", "Some accents take up space of their own."),
    "opentype/italic_angle": (
        "Slant and style name disagree",
        "Slanted fonts need “Italic” in their style name, and upright fonts must not have it.",
    ),
    "opentype/mac_style": ("Style flags", "The font's bold and italic flags do not match its style name."),
    "opentype/monospace": ("Monospace settings", "The font's monospace settings do not match its letter widths."),
    "opentype/points_out_of_bounds": ("Points outside the glyph", "Some curve handles lie outside the glyph's box."),
    "opentype/slant_direction": ("Slant direction", "The letters lean the other way from what the font declares."),
    "opentype/xavgcharwidth": ("Average width", "The recorded average letter width is wrong."),
    "ots": ("Rejected by browsers", "The check that browsers run before loading a font found a problem."),
    "overlapping_path_segments": ("Doubled lines", "Some outlines run over the same line twice."),
    "smart_dropout": ("Thin strokes at small sizes", "Thin strokes may vanish at small sizes on Windows."),
    "soft_hyphen": ("Soft hyphen", "The font draws a character that should stay invisible."),
    "stylisticset_description": ("Unnamed style sets", "Some alternate letter sets have no name in app menus."),
    "tabular_kerning": ("Kerned figures", "Same-width figures have kerning, so columns of numbers may not line up."),
    "transformed_components": ("Rotated or scaled parts", "Some glyphs reuse a rotated or scaled glyph."),
    "typoascender_exceeds_Agrave": ("Tight line height", "Accented capitals reach above the line height."),
    "unreachable_glyphs": ("Unused glyphs", "Some glyphs can't be reached by typing or by any font feature."),
    "valid_glyphnames": ("Long glyph names", "Some glyph names are too long for older software."),
}


@dataclass(frozen=True)
class _Result:
    check: str
    status: str
    code: str
    description: str
    message: str

    @property
    def failed(self) -> bool:
        return self.status in ("FAIL", "FATAL")


def _run(font: bytes, filename: str) -> list[_Result]:
    with tempfile.TemporaryDirectory(prefix="fontripper-") as folder:
        path, report = Path(folder) / filename, Path(folder) / "report.json"
        path.write_bytes(font)
        # One check looks up the font's name on a website. Skipping network checks keeps names on this computer.
        command = [sys.executable, "-m", "fontbakery", "check-universal", "--skip-network", "--no-progress"]
        # This check wants the upright font of the family beside every italic, and an export is a single font.
        command += ["--exclude-checkid", "opentype/STAT/ital_axis"]
        command += ["--no-colors", "--quiet", "--loglevel", "WARN", "--json", str(report), str(path)]
        # The exit code only says whether any check failed, so the report decides.
        subprocess.run(command, capture_output=True, timeout=TIMEOUT_SECONDS, cwd=folder)
        sections = json.loads(report.read_text("utf-8"))["sections"]
    results = []
    for check in (check for section in sections for check in section["checks"]):
        name = re.sub(r"^<FontBakeryCheck:(.+)>$", r"\1", check["key"][1])
        for log in check["logs"]:
            if log["status"] in ("WARN", "FAIL", "FATAL", "ERROR"):
                message = log["message"] if isinstance(log["message"], dict) else {"message": log["message"]}
                results.append(
                    _Result(name, log["status"], message.get("code") or "", check["description"], message["message"])
                )
    return results


@lru_cache(maxsize=16)
def _base_results(font: bytes) -> frozenset[tuple[str, str, bool]]:
    return frozenset((r.check, r.code, r.failed) for r in _run(font, "Base-Regular.ttf"))


def _plain(text: str) -> str:
    text = re.sub(r"[*`]|\[code: [^\]]*\]", "", text)
    text = re.sub(r"\s+", " ", text).strip()
    return text if len(text) <= 240 else text[:240].rsplit(" ", 1)[0] + "…"


def _finding(result: _Result, inherited: bool) -> Finding:
    title, detail = EXPLANATIONS.get(result.check, (result.description.rstrip("."), _plain(result.message)))
    if result.status == "ERROR":
        return Finding(Severity.WARNING, title, "FontBakery could not run this check on this font.", SOURCE)
    if inherited or not result.failed:
        return Finding(Severity.WARNING, title, detail, SOURCE, in_base=inherited)
    if result.check in EXPLANATIONS:
        detail = f"{detail} FontBakery says: {_plain(result.message)}"
    return Finding(Severity.ERROR, title, detail, SOURCE)


def check_with_fontbakery(font: bytes, filename: str, unmodified_base: bytes) -> list[Finding]:
    """Failures that the base font already has are warnings. New ones are errors.

    FontBakery reads the style from the filename, such as Family-BoldItalic.ttf.
    """
    try:
        with ThreadPoolExecutor(2) as pool:
            running, base_running = pool.submit(_run, font, filename), pool.submit(_base_results, unmodified_base)
            results, in_base = running.result(), base_running.result()
    except (OSError, ValueError, KeyError, subprocess.SubprocessError):
        detail = "FontBakery did not finish, so the font has not been fully checked. Try again."
        return [Finding(Severity.ERROR, "Checks did not finish", detail, SOURCE)]
    # A check can log one message per glyph, and each needs mentioning only once.
    found = {(r.check, r.code): r for r in reversed(results)}
    return list(dict.fromkeys(_finding(r, (*key, r.failed) in in_base) for key, r in reversed(found.items())))
