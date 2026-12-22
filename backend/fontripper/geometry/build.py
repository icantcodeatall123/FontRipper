"""Turns a base font and a recipe into the edited, static font."""

import io
import math
import string
from collections import Counter
from functools import lru_cache

from fontTools import subset
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.removeOverlaps import removeOverlaps
from fontTools.ttLib.tables.ttProgram import Program

from fontripper.bases import Base
from fontripper.geometry.instance import instantiate
from fontripper.geometry.operations import REPLACED_BY_AXES, CannotEdit, apply_steps
from fontripper.geometry.outlines import FIXED_PITCH_SAMPLE, Outlines
from fontripper.geometry.recipe import OutlineStep, Recipe, Weight, Width
from fontripper.licensing.gate import open_truetype

LETTERS_THAT_SET_PROPORTIONS = "HOxdpno" + FIXED_PITCH_SAMPLE
"""Edits measure these, so a preview of a few letters must include them to look the same as the full font."""

DROPOUT_ONLY = b"\xb8\x01\xff\x85\xb0\x04\x8d"
"""PUSHW 511, SCANCTRL, PUSHB 4, SCANTYPE: stops thin strokes from vanishing at small sizes in fonts without hints."""

WEIGHT_CLASS_PER_LOG_STEM = 300 / math.log(1.6)
"""Stems in the catalog fonts are about 1.6 times as thick at Bold (700) as at Regular (400)."""
WIDTH_CLASS_PERCENT = [50, 62.5, 75, 87.5, 100, 112.5, 125, 150, 200]
"""Defined by the OS/2 table specification for classes 1 to 9."""

MONOSPACED_SHARE = 0.8
"""FontBakery treats a font as monospaced when this share of its ASCII characters has the same width."""
PANOSE_LATIN_TEXT, PANOSE_MONOSPACED, PANOSE_ANY = 2, 9, 0


class BaseMismatch(ValueError):
    pass


def _save(font: TTFont) -> bytes:
    buffer = io.BytesIO()
    font.save(buffer)
    return buffer.getvalue()


def _load(data: bytes) -> TTFont:
    return TTFont(io.BytesIO(data), recalcTimestamp=False)


def _drop_hints(font: TTFont) -> None:
    """Hints refer to point numbers and stem widths that no longer exist once outlines change."""
    for tag in ("fpgm", "cvt ", "hdmx", "VDMX", "LTSH"):
        if tag in font:
            del font[tag]
    font["prep"] = prep = newTable("prep")
    prep.program = Program()
    prep.program.fromBytecode(DROPOUT_ONLY)
    font["gasp"] = gasp = newTable("gasp")
    gasp.version, gasp.gaspRange = 1, {0xFFFF: 15}


# Each entry is one font at one set of axis values. Dragging an outline slider keeps reusing the same one.
@lru_cache(maxsize=4)
def _at_axes(data: bytes, location: tuple[tuple[str, float], ...]) -> bytes:
    return _save(instantiate(open_truetype(data), dict(location)))


@lru_cache(maxsize=4)
def _clean(data: bytes, location: tuple[tuple[str, float], ...]) -> bytes:
    font = _load(_at_axes(data, location))
    # Variable fonts build letters from overlapping pieces, which edits would thin or round separately.
    removeOverlaps(font, ignoreErrors=True)
    _drop_hints(font)
    return _save(font)


@lru_cache(maxsize=8)
def _only_letters(clean: bytes, letters: str) -> bytes:
    options = subset.Options(layout_features=["*"], notdef_outline=True, name_IDs=[], legacy_kern=True)
    subsetter = subset.Subsetter(options)
    subsetter.populate(text=letters)
    font = _load(clean)
    subsetter.subset(font)
    return _save(font)


def _check_steps(base: Base, recipe: Recipe) -> None:
    if recipe.base.sha256 != base.sha256:
        raise BaseMismatch("This recipe was made for a different version of the base font.")
    font = open_truetype(base.data)
    axes = {a.axisTag for a in font["fvar"].axes} if "fvar" in font else set()
    for step in recipe.outline_steps:
        if replaced := REPLACED_BY_AXES[step.op] & axes:
            raise CannotEdit(f'{base.family} has a "{min(replaced)}" axis. Set that instead of editing its outlines.')


def _key(recipe: Recipe) -> tuple[tuple[str, float], ...]:
    return tuple(sorted(recipe.location.items()))


def base_at_axes(base: Base, recipe: Recipe) -> bytes:
    """The unmodified base font at the recipe's axis values."""
    return _at_axes(base.data, _key(recipe))


def clean_base(base: Base, recipe: Recipe) -> bytes:
    """The base font at the recipe's axis values, with overlapping pieces merged and nothing else changed."""
    return _clean(base.data, _key(recipe))


def _edit(clean: bytes, steps: tuple[OutlineStep, ...]) -> tuple[TTFont, list[str]]:
    font = _load(clean)
    if not steps:
        return font, []
    outlines = Outlines(font)
    apply_steps(outlines, steps)
    outlines.write()
    return font, outlines.notes


def edited_font(base: Base, recipe: Recipe) -> tuple[TTFont, list[str]]:
    """Returns the font and notes about glyphs that could not take an edit at full strength."""
    _check_steps(base, recipe)
    font, notes = _edit(clean_base(base, recipe), recipe.outline_steps)
    _describe_weight_and_width(font, recipe.outline_steps)
    _describe_spacing(font)
    return font, notes


def edited_letters(base: Base, recipe: Recipe, text: str) -> TTFont:
    """The edited font with only the letters of a text, which is much faster to build."""
    _check_steps(base, recipe)
    letters = "".join(sorted({*text, *LETTERS_THAT_SET_PROPORTIONS}))
    return _edit(_only_letters(clean_base(base, recipe), letters), recipe.outline_steps)[0]


def _describe_weight_and_width(font: TTFont, steps: tuple[OutlineStep, ...]) -> None:
    os2 = font["OS/2"]
    for step in steps:
        if isinstance(step, Weight):
            moved = os2.usWeightClass + WEIGHT_CLASS_PER_LOG_STEM * math.log(1 + step.percent / 100)
            os2.usWeightClass = min(1000, max(1, round(moved)))
        elif isinstance(step, Width):
            index = min(9, max(1, os2.usWidthClass)) - 1
            wanted = WIDTH_CLASS_PERCENT[index] * step.percent / 100
            os2.usWidthClass = 1 + min(range(9), key=lambda i: abs(WIDTH_CLASS_PERCENT[i] - wanted))


def _describe_spacing(font: TTFont) -> None:
    """Axis values and edits can make a font monospaced or proportional, which these fields must reflect."""
    cmap, os2 = font.getBestCmap(), font["OS/2"]
    ascii_widths = [font["hmtx"][cmap[ord(c)]][0] for c in string.printable if ord(c) in cmap and ord(c) >= 32]
    if ascii_widths:
        most_common = Counter(ascii_widths).most_common(1)[0][1]
        monospaced = len(ascii_widths) > 1 and most_common / len(ascii_widths) >= MONOSPACED_SHARE
        font["post"].isFixedPitch = int(monospaced)
        panose = os2.panose
        if monospaced and panose.bFamilyType in (PANOSE_ANY, PANOSE_LATIN_TEXT):
            panose.bFamilyType, panose.bProportion = PANOSE_LATIN_TEXT, PANOSE_MONOSPACED
        elif not monospaced and panose.bProportion == PANOSE_MONOSPACED:
            panose.bProportion = PANOSE_ANY
    os2.recalcAvgCharWidth(font)
