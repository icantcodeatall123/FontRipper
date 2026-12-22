"""One interface over a letter's shape, whether it comes from font outlines or from pixels.

Measuring both through the same interface keeps the definitions identical, so a font and an image of that
font give the same numbers. Heights are measured up from the baseline.
"""

import math
from collections.abc import Callable
from dataclasses import dataclass
from functools import cached_property
from typing import Protocol, Self

import numpy as np
from fontTools.misc.bezierTools import cubicPointAtT, quadraticPointAtT
from fontTools.pens.basePen import BasePen

type Point = tuple[float, float]
type Contour = list[Point]
type Run = tuple[float, float]


class Glyph(Protocol):
    @property
    def bounds(self) -> tuple[float, float, float, float]: ...

    def rows(self, y: float) -> list[Run]:
        """Filled x-intervals at height y."""

    def columns(self, x: float) -> list[Run]:
        """Filled y-intervals at x, from the bottom up."""

    def area(self, x0: float, x1: float, y0: float, y1: float) -> float:
        """Filled area inside a rectangle whose left, right, and bottom sides lie on the letter's edges."""

    def upright(self, slant_degrees: float) -> Self:
        """The same letter with its slant removed."""


class FlattenPen(BasePen):
    # 24 chords per curve keeps the error under 0.1% of a quarter-circle's radius.
    STEPS = 24

    def __init__(self, glyph_set):
        super().__init__(glyph_set)
        self.contours: list[Contour] = []

    def _moveTo(self, pt):
        self.contours.append([pt])

    def _lineTo(self, pt):
        self.contours[-1].append(pt)

    def _curveToOne(self, p1, p2, p3):
        p0 = self._getCurrentPoint()
        self.contours[-1] += [cubicPointAtT(p0, p1, p2, p3, i / self.STEPS) for i in range(1, self.STEPS + 1)]

    def _qCurveToOne(self, p1, p2):
        p0 = self._getCurrentPoint()
        self.contours[-1] += [quadraticPointAtT(p0, p1, p2, i / self.STEPS) for i in range(1, self.STEPS + 1)]


@dataclass(frozen=True)
class OutlineGlyph:
    contours: list[Contour]

    @property
    def bounds(self) -> tuple[float, float, float, float]:
        xs = [x for c in self.contours for x, _ in c]
        ys = [y for c in self.contours for _, y in c]
        return min(xs), min(ys), max(xs), max(ys)

    def map(self, fn: Callable[[float, float], Point]) -> "OutlineGlyph":
        return OutlineGlyph([[fn(x, y) for x, y in c] for c in self.contours])

    def upright(self, slant_degrees: float) -> "OutlineGlyph":
        shear = math.tan(math.radians(slant_degrees))
        return self.map(lambda x, y: (x - y * shear, y))

    def rows(self, y: float) -> list[Run]:
        crossings = []
        for contour in self.contours:
            for (x0, y0), (x1, y1) in zip(contour, contour[1:] + contour[:1]):
                if (y0 <= y) != (y1 <= y):
                    crossings.append((x0 + (y - y0) * (x1 - x0) / (y1 - y0), 1 if y1 > y0 else -1))
        # Nonzero winding, because variable fonts keep overlapping contours.
        runs, winding, start = [], 0, 0.0
        for x, direction in sorted(crossings):
            if winding == 0:
                start = x
            winding += direction
            if winding == 0 and x > start:
                runs.append((start, x))
        return runs

    def columns(self, x: float) -> list[Run]:
        return self.map(lambda px, py: (py, px)).rows(x)

    def area(self, x0: float, x1: float, y0: float, y1: float) -> float:
        samples = 32
        step = (y1 - y0) / samples
        return step * sum(
            max(0.0, min(b, x1) - max(a, x0)) for i in range(samples) for a, b in self.rows(y0 + (i + 0.5) * step)
        )


# Coverage below this is treated as background, so faint noise does not extend a letter's edges.
FAINT = 0.06


def _coverage_runs(line: np.ndarray) -> list[Run]:
    """Filled intervals along one line of pixels, placed between pixel edges by partial coverage."""
    solid = np.flatnonzero(np.diff(np.concatenate(([0], (line >= 0.5).astype(np.int8), [0]))))
    cores = list(zip(solid[::2], solid[1::2]))
    runs = []
    for i, (a, b) in enumerate(cores):
        left_limit = 0 if i == 0 else (cores[i - 1][1] + a + 1) // 2
        right_limit = len(line) if i == len(cores) - 1 else (b + cores[i + 1][0] + 1) // 2
        lo, hi = a, b
        while lo > left_limit and line[lo - 1] > FAINT:
            lo -= 1
        while hi < right_limit and line[hi] > FAINT:
            hi += 1
        # Ink between the two edge pixels counts as solid, so uneven printing or lighting cannot shorten a run.
        inner_left, inner_right = (a + 1, b - 1) if b - a >= 3 else ((a + b) // 2, (a + b) // 2)
        runs.append((float(inner_left - line[lo:inner_left].sum()), float(inner_right + line[inner_right:hi].sum())))
    return runs


@dataclass(frozen=True)
class CoverageGlyph:
    """Ink coverage from 0 to 1 per pixel. Row 0 is the top of the crop."""

    ink: np.ndarray
    left: float
    """Page x of the crop's left edge."""
    baseline: float
    """Rows from the top of the crop down to the baseline."""

    @cached_property
    def bounds(self) -> tuple[float, float, float, float]:
        rows = [r for line in self.ink if (r := _coverage_runs(line))]
        columns = [r for line in self.ink.T if (r := _coverage_runs(line))]
        return (
            self.left + min(r[0][0] for r in rows),
            self.baseline - max(r[-1][1] for r in columns),
            self.left + max(r[-1][1] for r in rows),
            self.baseline - min(r[0][0] for r in columns),
        )

    def rows(self, y: float) -> list[Run]:
        row = math.floor(self.baseline - y)
        if not 0 <= row < self.ink.shape[0]:
            return []
        return [(self.left + a, self.left + b) for a, b in _coverage_runs(self.ink[row])]

    def columns(self, x: float) -> list[Run]:
        column = math.floor(x - self.left)
        if not 0 <= column < self.ink.shape[1]:
            return []
        return [(self.baseline - b, self.baseline - a) for a, b in reversed(_coverage_runs(self.ink[:, column]))]

    def area(self, x0: float, x1: float, y0: float, y1: float) -> float:
        height, width = self.ink.shape
        # An extra pixel left, right, and below keeps the partial coverage of edges on the window's border.
        columns = slice(max(0, math.floor(x0 - self.left) - 1), min(width, math.ceil(x1 - self.left) + 1))
        tops = self.baseline - np.arange(height)
        weights = np.clip(np.minimum(tops, y1) - np.maximum(tops - 1, y0 - 1), 0, 1)
        return float(weights @ self.ink[:, columns].sum(axis=1))

    def upright(self, slant_degrees: float) -> "CoverageGlyph":
        # Resampling blurs edges, so it is only worth it when the slant is large enough to matter.
        if abs(slant_degrees) < 0.3:
            return self
        shear = math.tan(math.radians(slant_degrees))
        height, width = self.ink.shape
        shifts = shear * (self.baseline - np.arange(height) - 0.5)
        start = math.floor(-shifts.max()) - 1
        stop = width + math.ceil(-shifts.min()) + 1
        grid = np.arange(start, stop)
        ink = np.stack([np.interp(grid + s, np.arange(width), row, 0, 0) for row, s in zip(self.ink, shifts)])
        return CoverageGlyph(ink, self.left + start, self.baseline)
