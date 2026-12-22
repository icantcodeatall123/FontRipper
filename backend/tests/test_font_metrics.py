import io
import math
import string

import pytest
from fontTools.fontBuilder import FontBuilder
from fontTools.misc.transform import Identity
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

from fontripper.measure.font_metrics import measure_font

CAP, STEM, BAR = 700, 100, 70


def rect(pen, x0, y0, x1, y1, reverse=False):
    points = [(x0, y0), (x0, y1), (x1, y1), (x1, y0)]
    pen.moveTo(points[0])
    for point in points[:0:-1] if reverse else points[1:]:
        pen.lineTo(point)
    pen.closePath()


def rounded_stem(pen, x0, x1, top):
    r = (x1 - x0) / 2
    k = r * 0.41421356
    pen.moveTo((x0, r))
    pen.lineTo((x0, top - r))
    pen.qCurveTo((x0, top - r + k), (x0 + r - k, top), (x0 + r, top))
    pen.qCurveTo((x1 - r + k, top), (x1, top - r + k), (x1, top - r))
    pen.lineTo((x1, r))
    pen.qCurveTo((x1, r - k), (x1 - r + k, 0), (x0 + r, 0))
    pen.qCurveTo((x0 + r - k, 0), (x0, r - k), (x0, r))
    pen.closePath()


def draw(char, pen, serif, rounded):
    if char == "H":
        for x in (60, 440):
            rounded_stem(pen, x, x + STEM, CAP) if rounded else rect(pen, x, 0, x + STEM, CAP)
            if serif:
                rect(pen, x - 40, 0, x + STEM + 40, 40)
        rect(pen, 110, 320, 490, 320 + BAR)
    elif char == "o":
        rect(pen, 60, 0, 460, 500)
        rect(pen, 60 + STEM, 50, 460 - STEM, 450, reverse=True)
    else:
        top = {"d": 750, "x": 490}.get(char, 500 if char.islower() else CAP)
        rect(pen, 60, -210 if char == "p" else 0, 460, top)


def build(*, shear=0.0, serif=False, rounded=False) -> TTFont:
    order = [".notdef", *string.ascii_letters]
    glyphs = {}
    for name in order:
        pen = TTGlyphPen(None)
        draw(name, TransformPen(pen, Identity.skew(math.radians(shear))), serif, rounded)
        glyphs[name] = pen.glyph()
    builder = FontBuilder(1000, isTTF=True)
    builder.setupGlyphOrder(order)
    builder.setupCharacterMap({ord(c): c for c in string.ascii_letters})
    builder.setupGlyf(glyphs)
    builder.setupHorizontalMetrics({n: (520, 60) for n in order})
    builder.setupHorizontalHeader(ascent=800, descent=-200)
    builder.setupPost()
    buffer = io.BytesIO()
    builder.save(buffer)
    return TTFont(io.BytesIO(buffer.getvalue()))


@pytest.mark.parametrize("shear", [0.0, 12.0])
def test_known_dimensions_are_recovered(shear):
    m = measure_font(build(shear=shear))
    assert m.slant_degrees == pytest.approx(shear, abs=0.1)
    assert m.x_height_ratio == pytest.approx(490 / CAP, rel=0.005)
    assert m.ascender_ratio == pytest.approx(750 / CAP, rel=0.005)
    assert m.descender_ratio == pytest.approx(210 / CAP, rel=0.005)
    assert m.vertical_stem == pytest.approx(STEM / CAP, rel=0.015)
    assert m.horizontal_stem == pytest.approx(BAR / CAP, rel=0.015)
    assert m.contrast == pytest.approx(STEM / 50, rel=0.02)
    assert m.spacing == pytest.approx(120 / CAP, rel=0.02)
    assert m.corner_roundness == pytest.approx(0, abs=0.01)
    assert not m.has_serifs


def test_serifs_are_detected():
    assert measure_font(build(serif=True)).has_serifs


def test_round_stem_ends_are_detected():
    assert measure_font(build(rounded=True)).corner_roundness == pytest.approx(1, abs=0.05)
