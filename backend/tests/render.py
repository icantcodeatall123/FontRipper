"""Draws reference images with FreeType, which shares no code with the measuring side."""

from pathlib import Path

import cv2
import freetype
import numpy as np

import fontripper.catalog
from fontripper.catalog import store

FONTS = Path(fontripper.catalog.__file__).parent / "fonts"


def render(font_id: str, text: str, cap_px: float = 200, location: dict | None = None) -> np.ndarray:
    """Black text on white as 8-bit grayscale, with capitals cap_px tall."""
    entry = store.entries()[font_id]
    face = freetype.Face(str(FONTS / f"{font_id}.ttf"))
    location = entry["measured_at"] | (location or {})
    face.set_var_design_coords([location[a["tag"]] for a in entry["axes"]])
    flags = freetype.FT_LOAD_NO_HINTING | freetype.FT_LOAD_NO_BITMAP
    face.load_char("H", flags | freetype.FT_LOAD_NO_SCALE)
    ys = [y for _, y in face.glyph.outline.points]
    face.set_char_size(round(64 * cap_px * face.units_per_EM / (max(ys) - min(ys))))

    lines = text.split("\n")
    leading = round(1.8 * cap_px)
    canvas = np.zeros((leading * len(lines) + round(0.8 * cap_px), round(1.1 * cap_px * (max(map(len, lines)) + 2))))
    for row, line in enumerate(lines):
        x, baseline = 0.5 * cap_px, round(1.5 * cap_px) + row * leading
        for char in line:
            whole = int(x)
            # Fractional positions matter: rounding each letter to a pixel would change the spacing.
            face.set_transform(freetype.Matrix(0x10000, 0, 0, 0x10000), freetype.Vector(round(64 * (x - whole)), 0))
            face.load_char(char, flags | freetype.FT_LOAD_RENDER)
            slot = face.glyph
            if slot.bitmap.rows:
                bitmap = np.array(slot.bitmap.buffer, float).reshape(slot.bitmap.rows, -1)[:, : slot.bitmap.width]
                top, left = baseline - slot.bitmap_top, whole + slot.bitmap_left
                area = canvas[top : top + bitmap.shape[0], left : left + bitmap.shape[1]]
                np.maximum(area, bitmap / 255, out=area)
            x += slot.linearHoriAdvance / 65536
    used = np.flatnonzero(canvas.any(axis=0))[-1] + round(0.5 * cap_px)
    return np.round(255 * (1 - canvas[:, :used])).astype(np.uint8)


def png(image: np.ndarray) -> bytes:
    return cv2.imencode(".png", image)[1].tobytes()
