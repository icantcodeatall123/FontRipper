"""Ranks catalog fonts by how close their measurements are to a reference."""

import math
from functools import cache
from statistics import pstdev

from fontripper.catalog import store as catalog
from fontripper.measure.style import ReferenceStyle

# These are ratios to cap height, so they change when the reference had no capitals to measure.
CAP_RELATIVE = {
    "ascender_ratio",
    "descender_ratio",
    "vertical_stem",
    "horizontal_stem",
    "average_width",
    "spacing",
}
SLANT_SCALE = 6.0
"""Degrees. Every catalog font starts upright, so there is no spread to take a scale from. Half a typical italic."""
SERIF_MISMATCH = 2.0
"""Counts as much as a measurement two standard deviations apart."""
SMALLEST_SCALE = 0.02


def font_value(measurements: dict, name: str, normalized_by: str | None) -> float | bool:
    value = measurements[name]
    if normalized_by == "x_height" and name in CAP_RELATIVE:
        return value / measurements["x_height_ratio"]
    return value


def _comparable(name: str, value: float) -> float:
    # Contrast is a ratio, so 1 to 2 is as big a step as 2 to 4.
    return math.log(value) if name == "contrast" else value


@cache
def _scale(name: str, normalized_by: str | None) -> float:
    if name == "slant_degrees":
        return SLANT_SCALE
    values = [_comparable(name, font_value(e["measurements"], name, normalized_by)) for e in catalog.entries().values()]
    return max(pstdev(values), SMALLEST_SCALE)


def difference(name: str, reference: float | bool, font: float | bool, normalized_by: str | None) -> float:
    """Signed gap in standard deviations across the catalog. Positive means the font has more of it."""
    if name == "has_serifs":
        return SERIF_MISMATCH * (int(font) - int(reference))
    if name == "contrast" and reference <= 0:
        return 0.0
    return (_comparable(name, font) - _comparable(name, reference)) / _scale(name, normalized_by)


def gaps(style: ReferenceStyle, measurements: dict) -> list[tuple[str, float, float]]:
    """Name, gap, and confidence for everything that was measured in the reference."""
    return [
        (
            name,
            difference(name, m.value, font_value(measurements, name, style.normalized_by), style.normalized_by),
            m.confidence,
        )
        for name, m in style.measurements.items()
        if m.value is not None and m.confidence > 0
    ]


def compare(style: ReferenceStyle, measurements: dict) -> tuple[float, list[dict]]:
    """Weighted distance, and what each measurement adds to it, largest first."""
    found = gaps(style, measurements)
    total = sum(confidence * gap**2 for _, gap, confidence in found)
    weights = sum(confidence for *_, confidence in found)
    rows = []
    for name, gap, confidence in found:
        font = font_value(measurements, name, style.normalized_by)
        rows.append(
            {
                "name": name,
                "reference": style.measurements[name].value,
                "font": font if isinstance(font, bool) else round(font, 4),
                "difference": round(gap, 3),
                "confidence": confidence,
                "share": round(confidence * gap**2 / total, 3) if total else 0.0,
            }
        )
    rows.sort(key=lambda r: -r["share"])
    return math.sqrt(total / weights) if weights else math.inf, rows


def rank(style: ReferenceStyle, count: int = 5) -> list[dict]:
    results = []
    for entry in catalog.entries().values():
        distance, differences = compare(style, entry["measurements"])
        if math.isfinite(distance):
            results.append({"base_id": entry["id"], "distance": round(distance, 3), "differences": differences})
    return sorted(results, key=lambda r: (r["distance"], r["base_id"]))[:count]
