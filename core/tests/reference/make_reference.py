"""Rebuilds static_fonts.json, the fontTools results that the Rust static fonts must match.

Run it with the Python backend's environment. Only needed when the catalog fonts or the test locations change.
"""

import hashlib
import io
import json
import random
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import uharfbuzz as hb
from fontTools import subset
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables import otTables
from fontTools.varLib import builder, instancer

HERE = Path(__file__).parent
CATALOG = HERE.parents[2] / "backend/fontripper/catalog/fonts"
TEXTS = [
    "AVATAR To. Wavy LT, Yo! fi ffi fl",
    "\u00c1pice e\u0301\u0302 a\u0328\u030a \u01a0 \u0416\u0443\u043a \u03a9\u03ac",
    "0123 1/2 (H) $5",
]


def digest(values) -> str:
    return hashlib.sha256(" ".join(map(str, values)).encode()).hexdigest()


def glyphs(font):
    ids = font.getReverseGlyphMap()
    for name in font.getGlyphOrder():
        glyph = font["glyf"][name]
        if glyph.isComposite():
            yield "c"
            for part in glyph.components:
                yield ids[part.glyphName]
                yield from (part.x, part.y) if hasattr(part, "x") else (part.firstPt, part.secondPt)
        elif glyph.numberOfContours > 0:
            yield "s"
            yield from glyph.endPtsOfContours
            for (x, y), flag in zip(glyph.coordinates, glyph.flags):
                yield from (x, y, flag & 1)
        else:
            yield "e"


def metrics(font):
    for table in ("hmtx", "vmtx"):
        if table in font:
            for name in font.getGlyphOrder():
                yield from font[table][name]
    os2, hhea, post, head = font["OS/2"], font["hhea"], font["post"], font["head"]
    yield from (os2.xAvgCharWidth, os2.usWeightClass, os2.usWidthClass, os2.yStrikeoutSize, os2.yStrikeoutPosition)
    yield from (os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap, os2.usWinAscent, os2.usWinDescent)
    yield from (os2.sxHeight, os2.sCapHeight, hhea.ascent, hhea.descent, hhea.lineGap)
    yield from (hhea.advanceWidthMax, hhea.minLeftSideBearing, hhea.minRightSideBearing, hhea.xMaxExtent)
    yield from (post.underlinePosition, post.underlineThickness, round(post.italicAngle * 65536))
    yield from (head.xMin, head.yMin, head.xMax, head.yMax, head.flags)


def names(font):
    for record in font["name"].names:
        yield from (record.platformID, record.platEncID, record.langID, record.nameID, record.string.hex())


def shaped(data):
    font = hb.Font(hb.Face(data))
    for text in TEXTS:
        buffer = hb.Buffer()
        buffer.add_str(text)
        buffer.guess_segment_properties()
        hb.shape(font, buffer)
        for info, at in zip(buffer.glyph_infos, buffer.glyph_positions):
            yield from (info.codepoint, at.x_advance, at.x_offset, at.y_offset)


def save(font) -> bytes:
    buffer = io.BytesIO()
    font.save(buffer)
    return buffer.getvalue()


def small(name) -> TTFont:
    font = TTFont(CATALOG / name)
    subsetter = subset.Subsetter(subset.Options(notdef_outline=True, layout_features=["*"], name_IDs=["*"]))
    subsetter.populate(text="AVTogi\u00e9")
    subsetter.subset(font)
    return font


def vertical() -> TTFont:
    """No catalog font has vertical metrics, but uploads can."""
    font = small("fraunces.ttf")
    order = font.getGlyphOrder()
    font["vmtx"] = vmtx = newTable("vmtx")
    vmtx.metrics = {name: (1000 + index * 10, 50 - index) for index, name in enumerate(order)}
    font["vhea"] = vhea = newTable("vhea")
    vhea.tableVersion, vhea.ascent, vhea.descent, vhea.caretSlopeRun = 0x00010000, 500, -500, 1
    for field in ("lineGap", "advanceHeightMax", "minTopSideBearing", "minBottomSideBearing", "yMaxExtent"):
        setattr(vhea, field, 0)
    for field in ("caretSlopeRise", "caretOffset", "metricDataFormat", "numberOfVMetrics"):
        setattr(vhea, field, 0)
    for number in range(1, 5):
        setattr(vhea, f"reserved{number}", 0)
    for index, name in enumerate(order):
        for change in font["gvar"].variations.get(name, []):
            change.coordinates[-2:] = [(0, index % 11 + 1), (0, -(index % 13))]
    return font


def linked_axes() -> TTFont:
    """No catalog font uses the second version of avar, where one axis moves another."""
    font = small("fredoka.ttf")
    axes = [axis.axisTag for axis in font["fvar"].axes]
    font["avar"] = avar = newTable("avar")
    avar.segments = {axis: {-1: -1, 0: 0, 1: 1} for axis in axes}
    avar.segments["wght"][0.5] = 0.25
    avar.majorVersion, avar.minorVersion = 2, 0
    regions = builder.buildVarRegionList([{"wght": (0, 1, 1)}, {"wdth": (0, 1, 1)}], axes)
    data = builder.buildVarData([0, 1], [[-1024, 4096], [4096, -2048]], optimize=False)
    avar.table = otTables.avar()
    avar.table.Version, avar.table.Reserved, avar.table.AxisCount = 0x00020000, 0, len(axes)
    avar.table.VarStore, avar.table.VarIdxMap = builder.buildVarStore(regions, [data]), None
    return font


def record(request):
    path, full, location = request
    data = save(instancer.instantiateVariableFont(TTFont(path, recalcTimestamp=False), dict(full)))
    font = TTFont(io.BytesIO(data))
    return {
        "font": path.name,
        "location": {tag: full[tag] for tag in location},
        "glyphs": digest(glyphs(font)),
        "metrics": digest(metrics(font)),
        "names": digest(names(font)),
        "shaped": digest(shaped(data)),
    }


def requests():
    for path in [*sorted(CATALOG.glob("*.ttf")), HERE / "linked_axes.ttf", HERE / "vertical.ttf"]:
        axes = TTFont(path)["fvar"].axes
        rng = random.Random(path.stem)
        between = {axis.axisTag: round(rng.uniform(axis.minValue, axis.maxValue), 1) for axis in axes}
        if path.stem == "linked_axes":
            # Between round positions, fontTools rounds linked axes differently from HarfBuzz, which draws the text.
            between = {}
        for location in ({}, {axis.axisTag: axis.maxValue for axis in axes}, between):
            full = {}
            for axis in axes:
                value = location.get(axis.axisTag, axis.defaultValue)
                full[axis.axisTag] = min(max(value, axis.minValue), axis.maxValue)
            yield path, full, location


if __name__ == "__main__":
    (HERE / "vertical.ttf").write_bytes(save(vertical()))
    (HERE / "linked_axes.ttf").write_bytes(save(linked_axes()))
    with ProcessPoolExecutor(8) as pool:
        cases = list(pool.map(record, requests()))
    text = json.dumps({"texts": TEXTS, "cases": cases}, indent=1) + "\n"
    (HERE / "static_fonts.json").write_text(text, newline="\n")
