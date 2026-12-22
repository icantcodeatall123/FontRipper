"""Rebuilds images.json and the images it describes, which the Rust version must measure and fit like the Python version.

Run it with the Python backend's environment from the backend folder. Only needed when the catalog or the expected values
change.
"""

import json
import sys
from dataclasses import asdict
from pathlib import Path

import cv2
import numpy as np

HERE = Path(__file__).parent
BACKEND = HERE.parents[2] / "backend"
sys.path[:0] = [str(BACKEND), str(BACKEND / "tests")]

from render import render
from test_reference import rotated

from fontripper import bases
from fontripper.catalog import store
from fontripper.fitting.fit import fit
from fontripper.licensing.gate import open_truetype
from fontripper.matching.rank import rank
from fontripper.measure.reference import analyze
from fontripper.measure.style import ReferenceStyle


def photo(image):
    """A blurred, noisy picture in uneven light."""
    height, width = image.shape
    y, x = np.mgrid[0:height, 0:width]
    light = 1 - 0.35 * x / width - 0.15 * y / height
    image = (cv2.GaussianBlur(image.astype(float), (0, 0), 1.2) * 0.75 + 30) * light
    return np.clip(image + np.random.default_rng(1).normal(0, 4, image.shape), 0, 255).astype(np.uint8)


CASES = {
    "photo.jpg": ("roboto-serif", "Hannah dip\nQuick box", 90, None, photo),
    "tilted.png": ("open-sans", "Hann box dip", 120, None, lambda image: rotated(image, -7)),
    "accents.png": ("open-sans", "Tiếng Việt Ångström", 120, None, lambda image: image),
    "condensed.png": ("open-sans", "Hannah dip\nQuick box", 120, {"wght": 640, "wdth": 85}, lambda image: image),
}


def record(name, font_id, text, size, location, change):
    data = cv2.imencode(Path(name).suffix, change(render(font_id, text, size, location)))[1].tobytes()
    (HERE / name).write_bytes(data)
    analysis = asdict(analyze(data, text))
    measured = {
        name: {"value": m["value"], "confidence": m["confidence"]} for name, m in analysis["measurements"].items()
    }
    style = ReferenceStyle(normalized_by=analysis["normalized_by"], measurements=measured)
    fitted = fit(open_truetype(bases.from_catalog(font_id).data), store.entries()[font_id]["measured_at"], style)
    ranked = [match["base_id"] for match in rank(style)]
    fit_result = {"location": fitted.location, "distance": fitted.distance}
    return {"file": name, "font": font_id, "text": text, "analysis": analysis, "ranked": ranked, "fit": fit_result}


if __name__ == "__main__":
    cases = [record(name, *case) for name, case in CASES.items()]
    text = json.dumps(cases, indent=1, ensure_ascii=False, default=lambda value: value.item())
    (HERE / "images.json").write_text(text + "\n", "utf-8", newline="\n")
