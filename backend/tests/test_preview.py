import io

import pytest
from conftest import make_font
from fontTools.ttLib import TTFont

from fontripper import bases
from fontripper.catalog import store
from fontripper.preview import GLYPH_CODE_BASE, glyph_list, preview_font


@pytest.mark.parametrize("font_id", store.entries())
def test_preview_font_exposes_every_glyph_without_changing_outlines(font_id):
    base = bases.from_catalog(font_id)
    original, preview = TTFont(io.BytesIO(base.data)), TTFont(io.BytesIO(preview_font(base)))
    order = original.getGlyphOrder()
    cmap = preview.getBestCmap()
    assert [cmap[GLYPH_CODE_BASE + i] for i in range(1, len(order))] == order[1:]
    assert original.getBestCmap().items() <= cmap.items()
    assert preview.reader["glyf"] == original.reader["glyf"]
    assert preview.reader["gvar"] == original.reader["gvar"]


def test_glyph_list_is_complete_and_grouped():
    base = bases.from_catalog("bitter")
    glyphs = glyph_list(base)
    assert [g["name"] for g in glyphs] == TTFont(io.BytesIO(base.data)).getGlyphOrder()
    by_code = {g["codepoint"]: g["group"] for g in glyphs}
    assert [by_code[ord(c)] for c in "Aa1&"] == ["Uppercase", "Lowercase", "Figures", "Punctuation and symbols"]
    labels = {g["codepoint"]: g["label"] for g in glyphs}
    assert [labels[ord(c)] for c in "&Àa"] == [
        "Ampersand",
        "Latin capital letter A with grave",
        "Latin small letter a",
    ]
    assert any(g["codepoint"] is None and g["group"] == "Alternates and unencoded" for g in glyphs)


def test_bases_start_at_regular_weight_and_include_uploads(client):
    client.post("/api/uploads", files={"font": ("f.ttf", make_font())}, data={"attestation": "owner"})
    listed = {b["family"]: b for b in client.get("/api/bases").json()}
    assert len(listed) == 13
    weight = next(a for a in listed["Bitter"]["axes"] if a["tag"] == "wght")
    assert (weight["default"], weight["start"]) == (100, 400)
    assert listed["Test Face"]["axes"] == []
    assert listed["Test Face"]["measurements"] is None


def test_preview_endpoints(client):
    assert client.get("/api/bases/fredoka/preview.ttf").content[:4] == b"\x00\x01\x00\x00"
    assert client.get("/api/bases/fredoka/glyphs").json()[0]["name"] == ".notdef"
    assert client.get("/api/bases/nope/preview.ttf").status_code == 404
