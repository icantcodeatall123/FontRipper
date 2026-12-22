import io
import os
import subprocess
import sys

import pathops
import pytest
import uharfbuzz as hb
from conftest import catalog_export, make_recipe, off_default_location, unzip
from fontTools.pens.perimeterPen import PerimeterPen
from fontTools.ttLib import TTFont

from fontripper import bases
from fontripper.catalog import store
from fontripper.export.package import build_package
from fontripper.geometry.instance import InvalidLocation

FONT_IDS = list(store.entries())
# Keeping a font's tests on one worker lets them share its cached export.
each_font = pytest.mark.parametrize("font_id", [pytest.param(i, marks=pytest.mark.xdist_group(i)) for i in FONT_IDS])


def exported_font(font_id, suffix="ttf") -> TTFont:
    return TTFont(io.BytesIO(catalog_export(font_id)[f"Quillmark-Regular.{suffix}"]))


def shape(data: bytes, text: str):
    font = hb.Font(hb.Face(data))
    buffer = hb.Buffer()
    buffer.add_str(text)
    buffer.guess_segment_properties()
    hb.shape(font, buffer)
    return buffer


@each_font
def test_zip_contains_every_required_file(font_id):
    assert set(catalog_export(font_id)) == {
        "Quillmark-Regular.ttf",
        "Quillmark-Regular.woff2",
        store.entries()[font_id]["license_file"],
        "FONTLOG.txt",
        "recipe.json",
    }


@each_font
@pytest.mark.parametrize("suffix", ["ttf", "woff2"])
def test_export_loads_and_shapes(font_id, suffix):
    font = exported_font(font_id, suffix)
    assert "fvar" not in font and "gvar" not in font
    font.flavor = None
    sfnt = io.BytesIO()
    font.save(sfnt)
    buffer = shape(sfnt.getvalue(), "Hamburgefonstiv AVATAR 0123")
    assert all(info.codepoint != 0 for info in buffer.glyph_infos)
    assert sum(p.x_advance for p in buffer.glyph_positions) > 0


@each_font
def test_license_text_and_notices_survive(font_id):
    entry, files = store.entries()[font_id], catalog_export(font_id)
    assert files[entry["license_file"]] == store.license_bytes(font_id)
    before, after = TTFont(io.BytesIO(store.font_bytes(font_id)))["name"], exported_font(font_id)["name"]
    for name_id in (0, 7, 13, 14):
        assert after.getDebugName(name_id) == before.getDebugName(name_id)
    fontlog = files["FONTLOG.txt"].decode()
    for value in (entry["family"], entry["copyright"], entry["sha256"], entry["license"]):
        assert value in fontlog


@each_font
def test_name_table_has_new_identity_only(font_id):
    font = exported_font(font_id)
    name, family = font["name"], store.entries()[font_id]["family"]
    assert [name.getDebugName(i) for i in (1, 2, 4, 5, 6)] == [
        "Quillmark",
        "Regular",
        "Quillmark Regular",
        "Version 1.000",
        "Quillmark-Regular",
    ]
    identity = [r.toUnicode() for r in name.names if r.nameID in {1, 2, 3, 4, 6, 16, 17, 18, 20, 21, 22, 25}]
    assert not any(family in value or family.replace(" ", "") in value for value in identity)
    assert all(r.platformID == 3 for r in name.names)


@each_font
def test_outlines_match_the_base_font_at_the_chosen_axes(font_id):
    location = off_default_location(font_id)
    base, output = TTFont(io.BytesIO(store.font_bytes(font_id))), exported_font(font_id)
    for char in "HOag&":
        expected, actual = filled(base, char, location), filled(output, char)
        difference = pathops.op(expected, actual, pathops.PathOp.XOR)
        # Moving every edge by one unit changes about this much, and points and components round separately.
        assert abs(difference.area) <= outline_length(expected)


def filled(font, char, location=None) -> pathops.Path:
    """The letter with its overlapping pieces merged, which is how both fonts look once drawn."""
    glyphs, path = font.getGlyphSet(location=location), pathops.Path()
    glyphs[font.getBestCmap()[ord(char)]].draw(path.getPen(glyphSet=glyphs))
    path.simplify(clockwise=True)
    return path


def outline_length(path: pathops.Path) -> float:
    pen = PerimeterPen()
    path.draw(pen)
    return pen.value


@each_font
def test_windows_bounds_cover_every_glyph(font_id):
    font = exported_font(font_id)
    assert font["OS/2"].usWinAscent >= font["head"].yMax
    assert font["OS/2"].usWinDescent >= -font["head"].yMin


BUILD_AND_HASH = """
import hashlib, sys
sys.path.insert(0, sys.argv[1])
from conftest import make_recipe, off_default_location, strong_edits
from fontripper import bases
from fontripper.export.package import build_package
font_id = sys.argv[2]
base = bases.from_catalog(font_id)
recipe = make_recipe(base, off_default_location(font_id), *strong_edits(font_id))
print(hashlib.sha256(build_package(base, recipe).archive).hexdigest())
"""


@pytest.mark.parametrize("font_id", ["roboto-flex", "roboto-slab", "newsreader"])
def test_same_recipe_gives_identical_output(font_id):
    # Separate processes with different hash seeds expose any dependence on set ordering.
    command = [sys.executable, "-c", BUILD_AND_HASH, os.path.dirname(__file__), font_id]
    runs = [
        subprocess.Popen(command, env=os.environ | {"PYTHONHASHSEED": seed}, stdout=subprocess.PIPE, text=True)
        for seed in ("1", "2")
    ]
    digests = [run.communicate()[0] for run in runs]
    assert [run.returncode for run in runs] == [0, 0]
    assert digests[0] == digests[1] != ""


def test_italic_of_another_weight_links_to_that_weight():
    base = bases.from_catalog("fredoka")
    font = TTFont(io.BytesIO(build_package(base, make_recipe(base, {"wght": 600}, style="SemiBold Italic")).ttf))
    names = [font["name"].getDebugName(i) for i in (1, 2, 16, 17)]
    assert names == ["Quillmark SemiBold", "Italic", "Quillmark", "SemiBold Italic"]


def test_named_weight_uses_typographic_family_records():
    base = bases.from_catalog("fredoka")
    files = unzip(build_package(base, make_recipe(base, {"wght": 600}, style="SemiBold")).archive)
    font = TTFont(io.BytesIO(files["Quillmark-SemiBold.ttf"]))
    assert [font["name"].getDebugName(i) for i in (1, 2, 16, 17)] == [
        "Quillmark SemiBold",
        "Regular",
        "Quillmark",
        "SemiBold",
    ]
    assert font["OS/2"].usWeightClass == 600


@pytest.mark.parametrize("style", ["Bold Italic", "BoldItalic", "bold italic"])
def test_bold_italic_sets_style_flags(style):
    base = bases.from_catalog("fredoka")
    font = TTFont(io.BytesIO(build_package(base, make_recipe(base, style=style)).ttf))
    assert font["name"].getDebugName(2) == "Bold Italic"
    assert font["OS/2"].fsSelection & 0b1100001 == 0b0100001
    assert font["head"].macStyle == 0b11


@pytest.mark.parametrize("location", [{"wght": 5000}, {"wght": float("nan")}, {"nope": 1}])
def test_invalid_axis_values_are_refused(location):
    base = bases.from_catalog("fredoka")
    with pytest.raises(InvalidLocation):
        build_package(base, make_recipe(base, location))
