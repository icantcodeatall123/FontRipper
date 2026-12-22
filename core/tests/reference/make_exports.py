"""Rebuilds exports.json, the parts of the Python version's exports that the Rust version must reproduce.

Run it with the Python backend's environment from the backend folder. Only needed when the catalog or the expected files
change.
"""

import io
import json
import sys
import zipfile
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from fontTools.ttLib import TTFont

HERE = Path(__file__).parent
sys.path[:0] = [str(HERE), str(HERE.parents[2] / "backend")]

from fontripper import bases
from fontripper.catalog import store
from fontripper.export.package import build_package
from fontripper.geometry.recipe import BaseRef, OutputName, Recipe, SetAxes, Slant, Tracking
from make_reference import digest, names, shaped

STYLES = ("Regular", "SemiBoldItalic", "bold italic")


def header(font):
    os2, post, head = font["OS/2"], font["post"], font["head"]
    yield from (os2.usWeightClass, os2.usWidthClass, os2.fsSelection, os2.achVendID, os2.xAvgCharWidth)
    yield from (os2.usWinAscent, os2.usWinDescent, os2.panose.bFamilyType, os2.panose.bProportion)
    yield from (post.isFixedPitch, head.macStyle, round(head.fontRevision * 65536))


def record(request):
    font_id, position, style = request
    base = bases.from_catalog(font_id)
    location = {}
    for axis in sorted(store.entries()[font_id]["axes"], key=lambda axis: axis["tag"]):
        location[axis["tag"]] = axis["default"] + (axis["max"] - axis["default"]) * position
    edits = ()
    if "italic" in style.lower():
        # Italic names are only allowed on slanted fonts.
        if "slnt" in location:
            location["slnt"] = -10.0
        else:
            edits = (Slant(degrees=-10), Tracking(amount=30))
    recipe = Recipe(
        base=BaseRef(id=base.id, sha256=base.sha256),
        steps=(SetAxes(location=location), *edits),
        output=OutputName(family="Quillmark", style=style, version="1.250"),
    )
    with zipfile.ZipFile(io.BytesIO(build_package(base, recipe).archive)) as archive:
        files = {name: archive.read(name) for name in archive.namelist()}
    data = next(data for name, data in files.items() if name.endswith(".ttf"))
    font = TTFont(io.BytesIO(data))
    return {
        "files": list(files),
        "recipe": files["recipe.json"].decode(),
        "fontlog": files["FONTLOG.txt"].decode(),
        "header": " ".join(map(str, header(font))),
        "names": digest(names(font)),
        "shaped": digest(shaped(data)),
    }


if __name__ == "__main__":
    requests = [(font_id, step / 3, style) for font_id in store.entries() for step, style in enumerate(STYLES)]
    with ProcessPoolExecutor(8) as pool:
        cases = list(pool.map(record, requests))
    (HERE / "exports.json").write_text(json.dumps(cases, indent=1) + "\n", newline="\n")
