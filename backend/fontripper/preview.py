"""What the browser needs to preview a base font live: its axes, metrics, glyph list, and font file."""

import io
import re
import unicodedata
from functools import lru_cache

from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._c_m_a_p import cmap_format_12

from fontripper.bases import Base
from fontripper.catalog import store as catalog
from fontripper.geometry.build import edited_font, edited_letters
from fontripper.geometry.operations import available_edits
from fontripper.geometry.recipe import Recipe
from fontripper.licensing.gate import open_truetype
from fontripper.measure.font_metrics import measure_font

# Alternates and ligatures have no character of their own, and lone combining marks make browsers draw a
# dotted circle. Giving every glyph a private-use code point lets the grid show each one as it is.
GLYPH_CODE_BASE = 0xF0000

_GROUPS = {
    "Lu": "Uppercase",
    "Ll": "Lowercase",
    "Lt": "Other letters",
    "Lo": "Other letters",
    "Lm": "Other letters",
    "Mn": "Marks",
    "Mc": "Marks",
    "Me": "Marks",
    "Nd": "Figures",
    "No": "Figures",
    "Nl": "Figures",
}


def start_location(base: Base, font: TTFont) -> dict[str, float]:
    """Where editing begins: the base font's regular weight, which is not always its default."""
    if base.id in catalog.entries():
        return catalog.entries()[base.id]["measured_at"]
    axes = font["fvar"].axes if "fvar" in font else []
    return {a.axisTag: min(max(400, a.minValue), a.maxValue) if a.axisTag == "wght" else a.defaultValue for a in axes}


def _measurements(base: Base, font: TTFont, start: dict[str, float]) -> dict | None:
    if base.id in catalog.entries():
        return catalog.entries()[base.id]["measurements"]
    try:
        return measure_font(font, start).to_dict()
    # Uploaded fonts may lack some of the letters that the measurements rely on.
    except (KeyError, IndexError, ValueError, ZeroDivisionError):
        return None


def _describe(base: Base) -> dict:
    font = open_truetype(base.data)
    start = start_location(base, font)
    axes = font["fvar"].axes if "fvar" in font else []
    return {
        "id": base.id,
        "family": base.family,
        "sha256": base.sha256,
        "license": base.license,
        "license_file": base.license_file,
        "basis": base.basis,
        "source_url": base.source_url,
        "style_class": catalog.entries().get(base.id, {}).get("style_class"),
        "copyright": base.copyright,
        "reserved_font_names": base.reserved_font_names,
        "trademarks": base.trademarks,
        "units_per_em": font["head"].unitsPerEm,
        "ascent": font["hhea"].ascent,
        "descent": -font["hhea"].descent,
        # Fonts with OS/2 table versions below 2 do not record these heights.
        "cap_height": getattr(font["OS/2"], "sCapHeight", None) or None,
        "x_height": getattr(font["OS/2"], "sxHeight", None) or None,
        "axes": [
            {
                "tag": a.axisTag,
                "name": font["name"].getDebugName(a.axisNameID) or a.axisTag,
                "min": a.minValue,
                "default": a.defaultValue,
                "max": a.maxValue,
                "start": start[a.axisTag],
            }
            for a in axes
        ],
        "edits": available_edits({a.axisTag for a in axes}),
        "measurements": _measurements(base, font, start),
    }


_described: dict[tuple[str, str], dict] = {}


def describe(base: Base) -> dict:
    # Uploading a file again can change its license record but not its bytes, so the key needs both.
    key = (base.sha256, f"{base.basis}|{base.license}|{base.reserved_font_names}")
    if key not in _described:
        _described[key] = _describe(base)
    return _described[key]


def _readable_name(character: str) -> str:
    """Sentence-case Unicode name that keeps the case of the letter itself: "Latin capital letter A with grave"."""
    name = unicodedata.name(character, "")
    label = name.capitalize()
    if "CAPITAL" in name:
        label = re.sub(r"(?<= letter )\w{1,2}\b", lambda m: m[0].upper(), label)
    return label


def glyph_list(base: Base) -> list[dict]:
    font = open_truetype(base.data)
    characters: dict[str, int] = {}
    for code, name in sorted(font.getBestCmap().items()):
        characters.setdefault(name, code)
    glyphs = []
    for index, name in enumerate(font.getGlyphOrder()):
        code = characters.get(name)
        label = name
        if code is None:
            group = "Alternates and unencoded"
        else:
            group = _GROUPS.get(unicodedata.category(chr(code)), "Punctuation and symbols")
            # Many fonts name glyphs only by number, such as "uni0041".
            label = _readable_name(chr(code)) or name
        glyphs.append({"index": index, "name": name, "label": label, "codepoint": code, "group": group})
    return glyphs


# Each entry holds a whole font. Four covers switching back and forth without keeping the full catalog in memory.
@lru_cache(maxsize=4)
def _preview_font(data: bytes) -> bytes:
    return _with_every_glyph_mapped(open_truetype(data))


def _with_every_glyph_mapped(font: TTFont) -> bytes:
    mapping = dict(font.getBestCmap())
    # Glyph 0 is .notdef, which a cmap cannot point to. Browsers draw it anyway for its unmapped code point.
    mapping |= {GLYPH_CODE_BASE + i: name for i, name in enumerate(font.getGlyphOrder()) if i > 0}
    table = cmap_format_12(12)
    table.platformID, table.platEncID, table.language = 3, 10, 0
    table.format, table.reserved, table.length, table.nGroups = 12, 0, 0, 0
    table.cmap = mapping
    font["cmap"].tables = [table]
    buffer = io.BytesIO()
    font.save(buffer)
    return buffer.getvalue()


def preview_font(base: Base) -> bytes:
    return _preview_font(base.data)


def edited_preview(base: Base, recipe: Recipe, text: str | None) -> bytes:
    """The edited font, limited to the letters of `text` if it is given."""
    if text is None:
        return _with_every_glyph_mapped(edited_font(base, recipe)[0])
    buffer = io.BytesIO()
    edited_letters(base, recipe, text).save(buffer)
    return buffer.getvalue()
