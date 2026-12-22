"""Finds the axis values that bring a variable font closest to a reference's measurements."""

import math
from dataclasses import asdict, dataclass

import numpy as np
from fontTools.ttLib import TTFont
from scipy.optimize import least_squares

from fontripper.matching.rank import compare, gaps
from fontripper.measure.font_metrics import measure_font
from fontripper.measure.style import ReferenceStyle

SEED = 20
SAMPLES = 24
REFINED = 2
"""The starting design and the best sample. A third start took 40% longer and rarely found anything closer."""
MAX_STEPS = 12
"""Per refined start. Later steps change the distance by less than the slider rounding does."""

STAY = 0.1
"""Pull toward the starting design. Without it, axes that do the same job (such as weight and grade) could
trade off against each other and end up at opposite extremes for no visible gain."""
NO_EFFECT = 0.02
"""Standard deviations. An axis that moves every measurement by less than this, over its full range, is left alone."""
UNMEASURABLE = 10.0
HELD = {"MONO"}
"""No measurement tells monospaced letters apart, and a value between 0 and 1 is neither monospaced nor well spaced."""


class CannotFit(ValueError):
    pass


@dataclass(frozen=True)
class Fit:
    location: dict[str, float]
    """Only the axes that affect a measured property."""
    distance: float
    start_distance: float
    differences: list[dict]
    start_differences: list[dict]


def _round(value: float, low: float, high: float) -> float:
    # Matches the step size of the sliders in the interface.
    digits = 2 if high - low <= 2 else 1 if high - low <= 20 else 0
    return min(high, max(low, float(round(value, digits))))


class _Problem:
    """Axis values are scaled to 0-1, so that weight and slant count equally."""

    def __init__(self, font: TTFont, start: dict[str, float], style: ReferenceStyle):
        self.font, self.start, self.style = font, start, style
        self.ranges = {a.axisTag: (a.minValue, a.maxValue) for a in font["fvar"].axes}
        self.tags = [tag for tag, (low, high) in self.ranges.items() if high > low and tag not in HELD]

    def scaled(self, tag: str, value: float) -> float:
        low, high = self.ranges[tag]
        return (value - low) / (high - low)

    def location(self, point: np.ndarray) -> dict[str, float]:
        found = {}
        for tag, u in zip(self.tags, point):
            low, high = self.ranges[tag]
            found[tag] = low + float(u) * (high - low)
        return self.start | found

    def measure(self, location: dict[str, float]) -> dict:
        return asdict(measure_font(self.font, location))

    def gaps(self, location: dict[str, float]) -> np.ndarray | None:
        try:
            found = gaps(self.style, self.measure(location))
        # Extreme settings can close a counter or remove a crossbar.
        except (ValueError, IndexError, ZeroDivisionError):
            return None
        return np.array([gap * math.sqrt(confidence) for _, gap, confidence in found])

    def drop_idle_axes(self) -> None:
        reference = self.gaps(self.start)
        active = []
        for tag in self.tags:
            ends = [self.gaps(self.start | {tag: value}) for value in self.ranges[tag]]
            if any(g is None or np.abs(g - reference).max() > NO_EFFECT for g in ends):
                active.append(tag)
        self.tags = active


def fit(font: TTFont, start: dict[str, float], style: ReferenceStyle) -> Fit:
    if "fvar" not in font:
        raise CannotFit("This font has no variable axes, so it can't be fitted.")
    measured = [m for m in style.measurements.values() if m.value is not None and m.confidence > 0]
    if not measured:
        raise CannotFit("Nothing was measured in the image, so there is nothing to fit to.")
    problem = _Problem(font, start, style)
    try:
        before = problem.measure(start)
    except (KeyError, IndexError, ValueError, ZeroDivisionError) as error:
        raise CannotFit("This font lacks some basic Latin letters, so it can't be fitted.") from error
    problem.drop_idle_axes()
    start_distance, start_differences = compare(style, before)
    if not problem.tags:
        return Fit({}, start_distance, start_distance, start_differences, start_differences)

    home = np.array([problem.scaled(tag, start[tag]) for tag in problem.tags])
    stay = STAY * math.sqrt(sum(m.confidence for m in measured))

    def residuals(point: np.ndarray) -> np.ndarray:
        found = problem.gaps(problem.location(point))
        if found is None:
            found = np.full(len(measured), UNMEASURABLE)
        return np.concatenate([found, stay * (point - home)])

    def cost(point: np.ndarray) -> float:
        return float((residuals(point) ** 2).sum())

    # A local search alone can stop at the wrong end of an axis, so it also starts from the best random samples.
    samples = np.random.default_rng(SEED).random((SAMPLES, len(home)))
    ranked = sorted(samples, key=cost)
    candidates = [home]
    for point in [home, *ranked[: REFINED - 1]]:
        inside = np.clip(point, 0.001, 0.999)
        # fontTools rounds varied outlines to whole units, so a smaller difference step would measure the rounding.
        found = least_squares(
            residuals, inside, bounds=(0, 1), diff_step=0.02, max_nfev=MAX_STEPS, xtol=1e-3, ftol=1e-4
        )
        settings = problem.location(found.x)
        rounded = {tag: _round(settings[tag], *problem.ranges[tag]) for tag in problem.tags}
        candidates.append(np.array([problem.scaled(tag, rounded[tag]) for tag in problem.tags]))
    best = min(candidates, key=cost)
    # Puts an axis back if moving it did not help.
    for i in range(len(home)):
        restored = best.copy()
        restored[i] = home[i]
        best = min(best, restored, key=cost)
    settings = problem.location(best)
    location = {tag: _round(settings[tag], *problem.ranges[tag]) for tag in problem.tags}
    distance, differences = compare(style, problem.measure(start | location))
    return Fit(location, distance, start_distance, differences, start_differences)
