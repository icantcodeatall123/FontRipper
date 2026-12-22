import io
import math
import string

import pytest
import uharfbuzz as hb
from conftest import make_recipe, strong_edits
from fontTools.ttLib import TTFont
from pydantic import ValidationError

from fontripper import bases
from fontripper.catalog import store
from fontripper.checks.outlines import check_outlines
from fontripper.export.naming import fit_windows_metrics
from fontripper.geometry.build import clean_base, edited_font, edited_letters
from fontripper.geometry.operations import CannotEdit
from fontripper.geometry.recipe import Contrast, Round, SetAxes, Slant, Tracking, Weight, Width, XHeight
from fontripper.licensing.gate import Approval, Basis
from fontripper.licensing.notices import License
from fontripper.measure.font_metrics import measure_font

FONT_IDS = list(store.entries())


def reload(font: TTFont) -> TTFont:
    buffer = io.BytesIO()
    font.save(buffer)
    return TTFont(io.BytesIO(buffer.getvalue()))


def start(font_id):
    return store.entries()[font_id]["measured_at"]


def static_base(font_id="open-sans"):
    """A font without axes, as an upload would be, so that every edit is available."""
    source = bases.from_catalog(font_id)
    data = clean_base(source, make_recipe(source, start(font_id)))
    return bases.from_upload(data, Approval(basis=Basis.ATTESTATION, sha256="0" * 64, license=License.OTHER))


def measured(base, *edits, location=None):
    return measure_font(reload(edited_letters(base, make_recipe(base, location, *edits), string.ascii_letters)))


@pytest.mark.parametrize("font_id", FONT_IDS)
def test_strong_edits_leave_every_glyph_sound(font_id):
    # test_checks.py covers edits in the other direction, together with FontBakery.
    base = bases.from_catalog(font_id)
    recipe = make_recipe(base, start(font_id), *strong_edits(font_id, opposite=True))
    font = edited_font(base, recipe)[0]
    fit_windows_metrics(font)
    before = TTFont(io.BytesIO(clean_base(base, recipe)))
    problems = [f for f in check_outlines(reload(font), before) if f.severity == "error"]
    assert problems == []
    assert font.getBestCmap() == before.getBestCmap()


@pytest.mark.parametrize("percent", [-30, 40])
def test_weight_changes_strokes_and_keeps_heights(percent):
    base = static_base()
    before, after = measured(base), measured(base, Weight(percent=percent))
    factor = 1 + percent / 100
    assert after.vertical_stem == pytest.approx(before.vertical_stem * factor, rel=0.03)
    assert after.horizontal_stem == pytest.approx(before.horizontal_stem * factor, rel=0.05)
    for height in ("x_height_ratio", "ascender_ratio", "descender_ratio"):
        assert getattr(after, height) == pytest.approx(getattr(before, height), abs=0.004)
    assert after.spacing == pytest.approx(before.spacing, abs=0.01)


@pytest.mark.parametrize("font_id", ["bitter", "newsreader", "inter"])
@pytest.mark.parametrize("percent", [80, 125])
def test_width_keeps_stem_thickness(font_id, percent):
    base, location = bases.from_catalog(font_id), start(font_id)
    before, after = measured(base, location=location), measured(base, Width(percent=percent), location=location)
    assert after.vertical_stem == pytest.approx(before.vertical_stem, rel=0.03)
    assert after.horizontal_stem == pytest.approx(before.horizontal_stem, rel=0.03)
    # Stems do not scale, so letters change by a little less than the slider says.
    changed = after.average_width / before.average_width - 1
    assert 0.65 < changed / (percent / 100 - 1) < 1


@pytest.mark.parametrize("percent", [-50, 50])
def test_contrast_changes_only_horizontal_strokes(percent):
    base = static_base()
    before, after = measured(base), measured(base, Contrast(percent=percent))
    assert after.horizontal_stem == pytest.approx(before.horizontal_stem * (1 - percent / 100), abs=0.004)
    assert after.vertical_stem == pytest.approx(before.vertical_stem, rel=0.01)
    assert after.x_height_ratio == pytest.approx(before.x_height_ratio, abs=0.004)


@pytest.mark.parametrize("font_id", ["open-sans", "roboto-slab", "nunito"])
@pytest.mark.parametrize("percent", [88, 112])
def test_x_height_moves_lowercase_only(font_id, percent):
    base, location = bases.from_catalog(font_id), start(font_id)
    before, after = measured(base, location=location), measured(base, XHeight(percent=percent), location=location)
    assert after.x_height_ratio == pytest.approx(before.x_height_ratio * percent / 100, rel=0.01)
    for unchanged in ("ascender_ratio", "descender_ratio", "vertical_stem", "horizontal_stem"):
        assert getattr(after, unchanged) == pytest.approx(getattr(before, unchanged), rel=0.01)
    assert after.contrast == pytest.approx(before.contrast, rel=0.05)


def test_slant_leans_the_letters_and_declares_the_angle():
    base = static_base()
    assert measured(base, Slant(degrees=-12)).slant_degrees == pytest.approx(12, abs=0.3)
    font = edited_font(base, make_recipe(base, None, Slant(degrees=-12)))[0]
    assert font["post"].italicAngle == -12
    assert font["hhea"].caretSlopeRun / font["hhea"].caretSlopeRise == pytest.approx(0.2126, abs=0.001)


@pytest.mark.parametrize("font_id", ["open-sans", "roboto-flex", "recursive", "inter"])
def test_rounding_reaches_a_half_circle(font_id):
    base, location = bases.from_catalog(font_id), start(font_id)
    values = [
        measured(base, *([Round(corners=c)] if c else []), location=location).corner_roundness for c in (0, 50, 100)
    ]
    assert values == sorted(values)
    assert values[1] == pytest.approx(0.5, abs=0.1)
    assert values[2] > 0.9
    assert measured(base, Round(terminals=100), location=location).corner_roundness > 0.9


def test_rounding_never_sharpens_a_rounded_font():
    base, location = bases.from_catalog("nunito"), start("nunito")
    before = measured(base, location=location).corner_roundness
    assert measured(base, Round(corners=10), location=location).corner_roundness >= before - 0.02


def test_tracking_adds_the_same_space_to_every_letter_but_none_to_marks():
    base = static_base()
    font = edited_font(base, make_recipe(base, None, Tracking(amount=50)))[0]
    before, extra = TTFont(io.BytesIO(base.data)), round(font["head"].unitsPerEm * 0.05)
    for name in font.getGlyphOrder():
        old = before["hmtx"][name][0]
        assert abs(font["hmtx"][name][0] - (old + extra if old else 0)) <= 1


def shape(font: TTFont, text: str, **features):
    buffer = io.BytesIO()
    font.save(buffer)
    shaped = hb.Buffer()
    shaped.add_str(text)
    shaped.guess_segment_properties()
    hb.shape(hb.Font(hb.Face(buffer.getvalue())), shaped, features)
    return shaped.glyph_positions


def test_kerning_scales_with_width():
    base = static_base("bitter")

    def kerning(*edits):
        font = edited_font(base, make_recipe(base, None, *edits))[0]
        return sum(p.x_advance for p in shape(font, "AV", kern=True)) - sum(
            p.x_advance for p in shape(font, "AV", kern=False)
        )

    assert kerning() < 0
    assert kerning(Width(percent=80)) == pytest.approx(kerning() * 0.8, abs=2)


def test_marks_stay_attached_to_their_letters():
    base = static_base("roboto-slab")
    edits = Weight(percent=30), Width(percent=85), XHeight(percent=112), Slant(degrees=-10), Tracking(amount=40)

    def gap(font, slant=0.0):
        """How far an accent added by layout is from the middle and top of its letter."""
        cmap, glyf = font.getBestCmap(), font["glyf"]
        positions = shape(font, "x\u0301")
        mark, letter = glyf[cmap[0x301]], glyf[cmap[ord("x")]]
        across = positions[0].x_advance + positions[1].x_offset + (mark.xMin + mark.xMax) / 2
        across -= (letter.xMin + letter.xMax) / 2
        up = positions[1].y_offset + (mark.yMin + mark.yMax) / 2 - (letter.yMin + letter.yMax) / 2
        return across - up * math.tan(math.radians(slant)), positions[1].y_offset + mark.yMin - letter.yMax

    before = gap(edited_font(base, make_recipe(base))[0])
    after = gap(edited_font(base, make_recipe(base, None, *edits))[0], slant=10)
    em = TTFont(io.BytesIO(base.data))["head"].unitsPerEm
    assert after == pytest.approx(before, abs=em * 0.02)


def test_accents_follow_the_x_height():
    base, location = bases.from_catalog("open-sans"), start("open-sans")
    before = edited_font(base, make_recipe(base, location))[0]
    after = edited_font(base, make_recipe(base, location, XHeight(percent=112)))[0]

    def clearance(font, char):
        glyph = font["glyf"][font.getBestCmap()[ord(char)]]
        return glyph.yMax - font["glyf"][font.getBestCmap()[ord("x")]].yMax

    for char in "áñü":
        # Curved tops overshoot the x by a few units more or less after the change.
        assert clearance(after, char) == pytest.approx(clearance(before, char), abs=0.004 * 2048)
    assert clearance(after, "d") < clearance(before, "d")


def test_edits_keep_components():
    base, location = bases.from_catalog("bitter"), start("bitter")
    font = edited_font(base, make_recipe(base, location, Width(percent=90), Tracking(amount=20)))[0]
    before = TTFont(io.BytesIO(clean_base(base, make_recipe(base, location))))
    assert [c.glyphName for c in font["glyf"]["Aacute"].components] == [
        c.glyphName for c in before["glyf"]["Aacute"].components
    ]


def test_edits_keep_each_fonts_contour_direction():
    # Roboto Flex draws its letters the opposite way around from the other catalog fonts.
    from fontripper.geometry.outlines import Outlines

    for font_id, reversed_direction in (("roboto-flex", True), ("open-sans", False)):
        base = bases.from_catalog(font_id)
        font = edited_font(base, make_recipe(base, start(font_id), Round(corners=50)))[0]
        assert Outlines(reload(font)).shapes[font.getBestCmap()[ord("H")]].counterclockwise is reversed_direction


def test_monospaced_fonts_stay_monospaced():
    base, location = bases.from_catalog("jetbrains-mono"), start("jetbrains-mono")
    edits = Width(percent=83), Contrast(percent=20), Tracking(amount=33)
    font = edited_font(base, make_recipe(base, location, *edits))[0]
    cmap = font.getBestCmap()
    assert len({font["hmtx"][cmap[ord(c)]][0] for c in string.ascii_letters + string.digits}) == 1
    assert font["post"].isFixedPitch and font["OS/2"].panose.bProportion == 9


@pytest.mark.parametrize("mono", [0, 1])
def test_recursive_declares_whether_it_is_monospaced(mono):
    base = bases.from_catalog("recursive")
    font = edited_font(base, make_recipe(base, {"MONO": mono, "wght": 400}))[0]
    assert bool(font["post"].isFixedPitch) == bool(mono)
    assert (font["OS/2"].panose.bProportion == 9) == bool(mono)


def test_letter_preview_matches_the_full_font():
    base, location = bases.from_catalog("newsreader"), start("newsreader")
    recipe = make_recipe(base, location, *strong_edits("newsreader"))
    full, letters = edited_font(base, recipe)[0], edited_letters(base, recipe, "Rag & ágQ")
    for char in "Rag&áQ":
        name = full.getBestCmap()[ord(char)]
        assert letters.getBestCmap()[ord(char)] == name
        assert letters["hmtx"][name] == full["hmtx"][name]
        assert (
            letters["glyf"][name].getCoordinates(letters["glyf"])[0]
            == full["glyf"][name].getCoordinates(full["glyf"])[0]
        )


def test_edits_run_in_recipe_order():
    base = static_base()
    first = edited_letters(base, make_recipe(base, None, Weight(percent=40), Round(corners=100)), "n")
    second = edited_letters(base, make_recipe(base, None, Round(corners=100), Weight(percent=40)), "n")
    assert first["glyf"]["n"] != second["glyf"]["n"]


def test_an_edit_is_refused_when_the_font_has_an_axis_for_it():
    base = bases.from_catalog("open-sans")
    with pytest.raises(CannotEdit, match="wght"):
        edited_font(base, make_recipe(base, None, Weight(percent=20)))


def test_axes_cannot_be_set_after_an_outline_edit():
    base = bases.from_catalog("open-sans")
    with pytest.raises(ValidationError, match="before outline edits"):
        make_recipe(base, None, Tracking(amount=10), SetAxes(location={"wght": 500}))


def test_a_font_without_basic_letters_explains_why(client):
    from conftest import make_font

    base = client.post("/api/uploads", files={"font": ("f.ttf", make_font())}, data={"attestation": "owner"}).json()
    assert base["edits"] == ["weight", "width", "contrast", "x_height", "slant", "round", "tracking"]
    recipe = {
        "base": {"id": base["id"], "sha256": base["sha256"]},
        "steps": [{"op": "weight", "percent": 20}],
        "output": {"family": "Quillmark"},
    }
    detail = client.post("/api/preview", json={"recipe": recipe, "text": "A"}).json()["detail"]
    assert detail["code"] == "cannot_edit" and "letters H, x, d, and p" in detail["message"]
