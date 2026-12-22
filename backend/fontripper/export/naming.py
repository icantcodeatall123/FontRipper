"""Gives an instantiated font its own identity while keeping the base font's legal notices."""

import re

from fontTools.ttLib import TTFont

from fontripper.bases import Base
from fontripper.geometry.recipe import Recipe
from fontripper.licensing.notices import COPYRIGHT, LICENSE, LICENSE_URL, TRADEMARK

MANUFACTURER, DESIGNER, VENDOR_URL, DESIGNER_URL = 8, 9, 11, 12
PRESERVED = {COPYRIGHT, TRADEMARK, MANUFACTURER, DESIGNER, VENDOR_URL, DESIGNER_URL, LICENSE, LICENSE_URL}
# IDs from 256 up hold labels that layout features refer to.
FIRST_FONT_SPECIFIC_ID = 256
LINKED_STYLES = ("Regular", "Italic", "Bold", "Bold Italic")
WINDOWS, UNICODE_BMP, ENGLISH_US = 3, 1, 0x409

FS_ITALIC, FS_BOLD, FS_REGULAR = 1 << 0, 1 << 5, 1 << 6
MAC_BOLD, MAC_ITALIC = 1 << 0, 1 << 1


def postscript_name(family: str, style: str) -> str:
    return f"{re.sub(r'[^A-Za-z0-9]', '', family)}-{re.sub(r'[^A-Za-z0-9]', '', _standard(style))}"


def _keep_windows_records(font: TTFont) -> None:
    name = font["name"]
    kept = {r.nameID for r in name.names if r.platformID == WINDOWS}
    for name_id in {r.nameID for r in name.names} - kept:
        if value := name.getDebugName(name_id):
            name.setName(value, name_id, WINDOWS, UNICODE_BMP, ENGLISH_US)
    name.names = [
        r
        for r in name.names
        if r.platformID == WINDOWS and (r.nameID in PRESERVED or r.nameID >= FIRST_FONT_SPECIFIC_ID)
    ]


def rename(font: TTFont, base: Base, recipe: Recipe) -> None:
    family, style, version = recipe.output.family, _standard(recipe.output.style), recipe.output.version
    ps_name = postscript_name(family, style)

    # STAT describes the base family's axes, and any signature is void once the font changes.
    for tag in ("STAT", "DSIG"):
        if tag in font:
            del font[tag]
    _keep_windows_records(font)
    font["name"].removeUnusedNames(font)

    linked = style in LINKED_STYLES
    italic, bold = "italic" in _words(style), linked and "Bold" in style
    upright = re.sub(r"\s*italic", "", style, flags=re.IGNORECASE).strip()
    values = {
        1: family if linked else f"{family} {upright}",
        2: style if linked else "Italic" if italic else "Regular",
        3: f"{version};{ps_name};{recipe.digest[:16]}",
        4: f"{family} {style}",
        5: f"Version {version}",
        6: ps_name,
        10: f"Modified version of {base.family}. See FONTLOG.txt for changes.",
    }
    if not linked:
        values |= {16: family, 17: style}
    for name_id, value in values.items():
        font["name"].setName(value, name_id, WINDOWS, UNICODE_BMP, ENGLISH_US)

    os2, head = font["OS/2"], font["head"]
    os2.fsSelection &= ~(FS_ITALIC | FS_BOLD | FS_REGULAR)
    os2.fsSelection |= (FS_ITALIC * italic) | (FS_BOLD * bold) or FS_REGULAR
    head.macStyle = (MAC_BOLD * bold) | (MAC_ITALIC * italic)
    head.fontRevision = float(version)
    # The base foundry did not make this font, so it should not carry their vendor ID.
    os2.achVendID = "NONE"


def _standard(style: str) -> str:
    """People also write "BoldItalic" or "bold italic", but apps link styles only by their exact names."""
    return next((name for name in LINKED_STYLES if name.lower().split() == _words(style)), style)


def _words(style: str) -> list[str]:
    return re.sub(r"(italic)", r" \1 ", style.lower()).split()


def fit_windows_metrics(font: TTFont) -> list[str]:
    """Raise the Windows clipping bounds where glyphs would be cut off. Returns the changes made."""
    font["maxp"].recalc(font)
    os2, head, changes = font["OS/2"], font["head"], []
    for field, needed in (("usWinAscent", head.yMax), ("usWinDescent", -head.yMin)):
        current = getattr(os2, field)
        if needed > current:
            setattr(os2, field, needed)
            changes.append(f"Raised {field} from {current} to {needed} so tall glyphs are not clipped on Windows.")
    return changes
