import io
import zipfile
from functools import cache

import pytest
from fastapi.testclient import TestClient
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

from fontripper import bases
from fontripper.export.package import build_package
from fontripper.geometry.recipe import (
    BaseRef,
    Contrast,
    OutputName,
    Recipe,
    Round,
    SetAxes,
    Slant,
    Tracking,
    Width,
    XHeight,
)
from fontripper.main import create_app

OFL_TEXT = "This Font Software is licensed under the SIL Open Font License, Version 1.1."
OFL_URL = "https://openfontlicense.org"


def make_font(*, family="Test Face", copyright="Copyright 2024 Test Foundry", **names) -> bytes:
    """A two-glyph static font whose name table is set by the caller."""
    pen = TTGlyphPen(None)
    pen.moveTo((50, 0))
    pen.lineTo((50, 700))
    pen.lineTo((450, 700))
    pen.lineTo((450, 0))
    pen.closePath()
    box = pen.glyph()
    builder = FontBuilder(1000, isTTF=True)
    builder.setupGlyphOrder([".notdef", "A"])
    builder.setupCharacterMap({ord("A"): "A"})
    builder.setupGlyf({".notdef": box, "A": box})
    builder.setupHorizontalMetrics({".notdef": (500, 50), "A": (500, 50)})
    builder.setupHorizontalHeader(ascent=800, descent=-200)
    builder.setupNameTable({"familyName": family, "styleName": "Regular", "copyright": copyright, **names})
    builder.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    builder.setupPost()
    buffer = io.BytesIO()
    builder.save(buffer)
    return buffer.getvalue()


def make_recipe(base, location=None, *edits, family="Quillmark", style="Regular") -> Recipe:
    return Recipe(
        base=BaseRef(id=base.id, sha256=base.sha256),
        steps=((SetAxes(location=location),) if location else ()) + edits,
        output=OutputName(family=family, style=style),
    )


def off_default_location(font_id: str) -> dict[str, float]:
    from fontripper.catalog import store

    return {a["tag"]: a["default"] + (a["max"] - a["default"]) / 3 for a in store.entries()[font_id]["axes"]}


def unzip(data: bytes) -> dict[str, bytes]:
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        return {name: archive.read(name) for name in archive.namelist()}


def strong_edits(font_id: str, *, opposite=False) -> tuple:
    """Every edit that the font offers, near the end of its range."""
    from fontripper.preview import describe

    if opposite:
        edits = Width(percent=125), Contrast(percent=-40), XHeight(percent=88), Round(corners=100), Tracking(amount=-40)
    else:
        edits = (
            Width(percent=80),
            Contrast(percent=40),
            XHeight(percent=112),
            Slant(degrees=-12),
            Round(corners=60, terminals=100),
            Tracking(amount=40),
        )
    offered = describe(bases.from_catalog(font_id))["edits"]
    return tuple(step for step in edits if step.op in offered)


@cache
def catalog_export(font_id: str) -> dict[str, bytes]:
    base = bases.from_catalog(font_id)
    return unzip(build_package(base, make_recipe(base, off_default_location(font_id))).archive)


@pytest.fixture
def client(tmp_path):
    return TestClient(create_app(tmp_path))
