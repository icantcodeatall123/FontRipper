"""Style measurements of a single letter. Each returns None when the letter's shape does not allow it."""

import math
from itertools import combinations
from statistics import median

from fontripper.measure.shapes import Glyph, Run

SERIF_HEIGHT = 0.03
"""Where stem feet are checked for serifs, relative to cap height. Below the thinnest serif in the catalog."""


def _length(run: Run) -> float:
    return run[1] - run[0]


def slant(letter: Glyph, height: float) -> float | None:
    """Degrees from vertical of the letter's left edge. Positive leans right."""
    samples = 16
    edges = []
    for i in range(samples):
        # Stays clear of serifs at both ends.
        y = height * (0.25 + 0.5 * i / (samples - 1))
        if runs := letter.rows(y):
            edges.append((y, runs[0][0]))
    # The median slope ignores rows where a crossbar or a speck of noise moves the edge.
    slopes = [(x1 - x0) / (y1 - y0) for (y0, x0), (y1, x1) in combinations(edges, 2)]
    return math.degrees(math.atan(median(slopes))) if len(edges) == samples else None


def stem_width(letter: Glyph, cap: float) -> float | None:
    """Width of the leftmost stem."""
    widths = [_length(runs[0]) for f in (0.26, 0.28, 0.3, 0.32, 0.34) if (runs := letter.rows(f * cap))]
    return median(widths) if widths else None


def bar_thickness(letter: Glyph, across: float) -> float | None:
    """Thickness of the lowest horizontal stroke, at a fraction of the way across the letter."""
    x0, _, x1, _ = letter.bounds
    found = [_length(runs[0]) for d in (-0.04, 0, 0.04) if (runs := letter.columns(x0 + (x1 - x0) * (across + d)))]
    return median(found) if found else None


def stroke_contrast(bowl: Glyph) -> float | None:
    """Thickness of a round letter's side divided by its thinnest part."""
    x0, y0, x1, y1 = bowl.bounds
    side = bowl.rows((y0 + y1) / 2)
    # Stress can be diagonal, so the thinnest part is not always at the center.
    thin = [_length(runs[0]) for f in (0.4, 0.45, 0.5, 0.55, 0.6) if (runs := bowl.columns(x0 + (x1 - x0) * f))]
    return _length(side[0]) / min(thin) if side and thin else None


def corner_roundness(letter: Glyph, cap: float) -> float | None:
    """Corner radius at the foot of the leftmost stem, as a fraction of half the stem's width."""
    upper = 0.3 * cap
    stems = letter.rows(upper)
    if not stems:
        return None
    stem = _length(stems[0])
    foot = letter.columns((stems[0][0] + stems[0][1]) / 2)
    if not foot:
        return None
    bottom = foot[0][0]
    # Just above where the largest possible corner would end.
    lower = bottom + 0.6 * stem
    if lower >= upper or not (above := letter.rows(lower)):
        return None
    # A bracketed serif widens the stem here far more than the 2% that sans stems in the catalog taper by.
    # Following it down would expect the foot to be wider still, so the straight stem is used instead.
    if _length(above[0]) > 1.05 * stem:
        above = stems

    # Follows both sides of the stem down to the foot. Comparing against a plain rectangle instead would count
    # a slightly tapered or leaning stem as a missing corner.
    def side(edge: int, y: float) -> float:
        return above[0][edge] + (above[0][edge] - stems[0][edge]) * (lower - y) / (upper - lower)

    height = stem / 2
    left, right = (side(edge, bottom + height / 2) for edge in (0, 1))
    outer_left = min(side(0, bottom), side(0, bottom + height))
    outer_right = max(side(1, bottom), side(1, bottom + height))
    covered = letter.area(outer_left, outer_right, bottom, bottom + height) / ((right - left) * height)
    # A corner of radius r removes (1 - pi/4) * r^2, so the missing area grows with the square of the radius.
    return math.sqrt(min(1.0, max(0.0, (1 - covered) / (1 - math.pi / 4))))


def has_serif(letter: Glyph, cap: float) -> bool | None:
    stems, feet = letter.rows(0.3 * cap), letter.rows(SERIF_HEIGHT * cap)
    if not stems or not feet:
        return None
    center = (stems[0][0] + stems[0][1]) / 2
    foot = min(feet, key=lambda run: abs((run[0] + run[1]) / 2 - center))
    # Slab and bracketed serifs extend a stem foot by well over a quarter of its width.
    return _length(foot) > 1.25 * _length(stems[0])
