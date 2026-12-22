import io

import pytest
from conftest import make_font, make_recipe, strong_edits
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

from fontripper import bases
from fontripper.catalog import store
from fontripper.checks import bakery
from fontripper.checks.findings import Severity
from fontripper.checks.outlines import check_outlines
from fontripper.export.package import checked_package
from fontripper.geometry.recipe import Slant

OUTER = [(50, 0), (50, 700), (450, 700), (450, 0)]
COUNTER = [(150, 100), (350, 100), (350, 600), (150, 600)]


def font_with(*contours, width=500) -> TTFont:
    font = TTFont(io.BytesIO(make_font()))
    pen = TTGlyphPen(None)
    for contour in contours:
        pen.moveTo(contour[0])
        for point in contour[1:]:
            pen.lineTo(point)
        pen.closePath()
    font["glyf"]["A"] = pen.glyph()
    font["hmtx"]["A"] = (width, 50)
    buffer = io.BytesIO()
    font.save(buffer)
    return TTFont(io.BytesIO(buffer.getvalue()))


def problems(after: TTFont, before: TTFont) -> dict[str, tuple[str, bool]]:
    return {f.title: (f.severity.value, f.in_base) for f in check_outlines(after, before)}


GOOD = (OUTER, COUNTER)


@pytest.mark.parametrize(
    ("after", "title"),
    [
        ((OUTER,), "Closed counters"),
        ((OUTER, COUNTER[::-1]), "Wrong contour direction"),
        (([(50, 0), (450, 700), (50, 700), (450, 0)], COUNTER), "Lines that cross"),
        (
            ([(50, 0), (50, 300), (450, 300), (450, 0)], [(50, 400), (50, 700), (450, 700), (450, 400)]),
            "Broken strokes",
        ),
        ((), "Missing glyphs"),
        ((OUTER, COUNTER, [(10, 10), (20, 20)]), "Open contours"),
        (([(50, 0), (50, 17000), (450, 17000), (450, 0)], COUNTER), "Invalid metrics"),
    ],
)
def test_damage_is_an_error(after, title):
    assert problems(font_with(*after), font_with(*GOOD))[title] == ("error", False)


def test_a_sound_font_has_no_findings():
    assert problems(font_with(*GOOD), font_with(*GOOD)) == {}


def test_lost_width_is_an_error():
    assert problems(font_with(*GOOD, width=0), font_with(*GOOD)) == {"Invalid metrics": ("error", False)}


def test_problems_that_the_base_already_has_are_warnings():
    crossing = font_with([(50, 0), (450, 700), (50, 700), (450, 0)])
    assert problems(crossing, crossing) == {"Lines that cross": ("warning", True)}


def results(*statuses):
    return [bakery._Result("some_check", s, f"code-{i}", f"Check {i}.", "Message") for i, s in enumerate(statuses)]


def test_new_fontbakery_failures_block_and_inherited_ones_do_not(monkeypatch):
    bakery._base_results.cache_clear()
    runs = {
        b"output": results("FAIL", "FAIL", "WARN", "ERROR", "WARN", "FAIL"),
        b"base": [*results("FAIL"), *results("", "", "", "", "WARN", "WARN")[4:]],
    }
    monkeypatch.setattr(bakery, "_run", lambda font, _: runs[font])
    findings = bakery.check_with_fontbakery(b"output", "A-Regular.ttf", b"base")
    assert sorted((f.severity.value, f.in_base) for f in findings) == [
        ("error", False),
        ("error", False),
        ("warning", False),
        ("warning", False),
        ("warning", True),
        ("warning", True),
    ]


def test_a_failed_fontbakery_run_blocks(monkeypatch):
    def broken(*_):
        raise OSError

    monkeypatch.setattr(bakery, "_run", broken)
    [finding] = bakery.check_with_fontbakery(b"output", "A-Regular.ttf", b"base-2")
    assert finding.severity is Severity.ERROR and "Try again" in finding.detail


@pytest.mark.parametrize("font_id", store.entries())
def test_strongly_edited_catalog_fonts_pass_every_check(font_id):
    base, edits = bases.from_catalog(font_id), strong_edits(font_id)
    style = "Italic" if any(isinstance(e, Slant) for e in edits) else "Regular"
    location = store.entries()[font_id]["measured_at"]
    package, findings = checked_package(base, make_recipe(base, location, *edits, style=style))
    assert [f for f in findings if f.severity is Severity.ERROR] == []
    assert any(f.source == "FontBakery" for f in findings)
    assert package.filename == f"Quillmark-{style}.zip"


def test_export_is_blocked_while_a_check_fails(client, monkeypatch):
    base = bases.from_catalog("fredoka")
    recipe = make_recipe(base, {"wght": 401}).model_dump(mode="json")
    renamed = "Quillmark".encode("utf-16-be")
    monkeypatch.setattr(bakery, "_run", lambda font, _: results("FAIL") if renamed in font else [])
    report = client.post("/api/check", json=recipe).json()
    assert report["blocked"]
    response = client.post("/api/export", json=recipe)
    assert response.status_code == 422
    assert response.json()["detail"]["code"] == "checks_failed"


def test_preview_endpoint_returns_edited_letters(client):
    base = bases.from_catalog("fredoka")
    recipe = make_recipe(base, {"wght": 400}, Slant(degrees=-10)).model_dump(mode="json")
    font = TTFont(io.BytesIO(client.post("/api/preview", json={"recipe": recipe, "text": "Rag"}).content))
    assert {ord(c) for c in "Rag"} <= font.getBestCmap().keys()
    full = TTFont(io.BytesIO(client.post("/api/preview", json={"recipe": recipe}).content))
    assert full.getGlyphOrder() == TTFont(io.BytesIO(base.data)).getGlyphOrder()
    assert 0xF0001 in full.getBestCmap()


@pytest.mark.parametrize(("style", "blocked"), [("Regular", True), ("bolditalic", False), ("SemiBold Italic", False)])
def test_slanted_fonts_need_an_italic_style_name(style, blocked):
    base = bases.from_catalog("fredoka")
    findings = checked_package(base, make_recipe(base, {"wght": 400}, Slant(degrees=-10), style=style))[1]
    errors = [f.title for f in findings if f.severity is Severity.ERROR]
    assert errors == (["Slant and style name disagree"] if blocked else [])
