"""Measures the style of a reference image.

Only aggregate numbers leave this module. Letter shapes exist in memory while a request runs and are never
returned, matched one by one, or stored. See hard rules 1 and 2 in CLAUDE.md.
"""

import math
from collections import defaultdict
from collections.abc import Callable, Iterable
from dataclasses import dataclass, field
from statistics import mean, median, pstdev

import cv2
import numpy as np

from fontripper.measure import primitives
from fontripper.measure.alphabet import LETTERS, typical_widths
from fontripper.measure.page import Page, coarse_skew, decode, find_marks, rotate, to_ink
from fontripper.measure.segment import FLAT_BOTTOM, Segment, segment
from fontripper.measure.shapes import FAINT, CoverageGlyph

CROP_MARGIN = 3

TARGET_ERROR = 0.05
"""The accuracy goal. Confidence falls to one half when a measurement's likely error reaches it."""
EDGE_ERROR = 0.25
"""Typical error in pixels when locating a pair of edges in a slightly soft image."""


@dataclass(frozen=True)
class Measured:
    value: float | bool | None
    confidence: float = 0.0
    missing: str | None = None


@dataclass(frozen=True)
class Analysis:
    width: int
    height: int
    angle: float
    image_width: int
    image_height: int
    """Size before straightening. Large images are reduced first, so this can differ from the file."""
    marks: list[dict]
    segments: list[Segment]
    warnings: list[str]
    normalized_by: str | None
    measurements: dict[str, Measured]


@dataclass(frozen=True)
class Tier:
    """Letters that show a measurement, with how well they stand in for the letter a font is measured by."""

    letters: str
    trust: float


@dataclass
class Letters:
    """Every usable letter on the page."""

    by_char: dict[str, list[CoverageGlyph]] = field(default_factory=lambda: defaultdict(list))
    pairs: list[tuple[str, str, CoverageGlyph, CoverageGlyph]] = field(default_factory=list)

    def best(self, tiers: Iterable[Tier], measure: Callable[[str, CoverageGlyph], float | None]):
        for tier in tiers:
            values = [v for c in tier.letters for g in self.by_char.get(c, ()) if (v := measure(c, g)) is not None]
            if values:
                return values, tier.trust
        return [], 0.0

    def map(self, fn: Callable[[CoverageGlyph], CoverageGlyph]) -> "Letters":
        # Pairs share glyph objects with by_char, so each one is converted once.
        done: dict[int, CoverageGlyph] = {}

        def once(glyph: CoverageGlyph) -> CoverageGlyph:
            if id(glyph) not in done:
                done[id(glyph)] = fn(glyph)
            return done[id(glyph)]

        result = Letters()
        for char, glyphs in self.by_char.items():
            result.by_char[char] = [once(g) for g in glyphs]
        result.pairs = [(a, b, once(g), once(h)) for a, b, g, h in self.pairs]
        return result


def _crop(page: Page, marks: tuple[int, ...], baseline: float) -> CoverageGlyph:
    boxes = [page.marks[m] for m in marks]
    height, width = page.ink.shape
    x0, x1 = max(0, min(b.x0 for b in boxes) - CROP_MARGIN), min(width, max(b.x1 for b in boxes) + CROP_MARGIN)
    y0, y1 = max(0, min(b.y0 for b in boxes) - CROP_MARGIN), min(height, max(b.y1 for b in boxes) + CROP_MARGIN)
    labels = page.labels[y0:y1, x0:x1]
    own = np.isin(labels, marks)
    # Soft edge pixels fall outside the thresholded mark, so the mask reaches a little past it.
    near = cv2.dilate(own.astype(np.uint8), np.ones((5, 5), np.uint8)) > 0
    ink = np.where(near & (own | (labels == 0)), page.ink[y0:y1, x0:x1], 0).astype(float)
    return CoverageGlyph(ink, float(x0), baseline - y0)


def _bottom(page: Page, marks: tuple[int, ...]) -> float:
    return -_crop(page, marks, 0.0).bounds[1]


@dataclass(frozen=True)
class _Line:
    slope: float
    intercept: float
    spread: float

    def at(self, x: float) -> float:
        return self.intercept + self.slope * x


def _baselines(page: Page, segments: list[Segment]) -> dict[int, _Line]:
    points = defaultdict(list)
    for s in segments:
        if s.text and s.text in FLAT_BOTTOM:
            boxes = [page.marks[m] for m in s.marks]
            points[s.line].append(((min(b.x0 for b in boxes) + max(b.x1 for b in boxes)) / 2, _bottom(page, s.marks)))
    lines = {}
    for line, found in points.items():
        slopes = [(b[1] - a[1]) / (b[0] - a[0]) for i, a in enumerate(found) for b in found[i + 1 :] if b[0] != a[0]]
        # Two letters could disagree because of their design, so a slope needs a third.
        slope = median(slopes) if len(found) >= 3 else 0.0
        intercept = median(y - slope * x for x, y in found)
        lines[line] = _Line(slope, intercept, median(abs(y - slope * x - intercept) for x, y in found))
    return lines


def _trust(relative_error: float) -> float:
    return 1 / (1 + (relative_error / TARGET_ERROR) ** 2)


def _summarize(values: list[float], unit: float, trust: float, pixels: float | None = None) -> Measured:
    """Combine values in pixels into one normalized number."""
    middle = median(values)
    size = pixels if pixels is not None else abs(middle)
    spread = median(abs(v - middle) for v in values) / abs(middle) if middle else 0.0
    likely_error = math.hypot(EDGE_ERROR / max(size, 0.1), spread / math.sqrt(len(values)))
    return Measured(middle / unit, trust * _trust(likely_error))


STEMS = (Tier("HI", 1.0), Tier("EFLTDPRBK", 0.9), Tier("hnmrikbpu", 0.6))
SLANTED = (Tier("HIEFLBDKPRNM", 1.0), Tier("lhbkimnrpu", 0.9))
FEET = (Tier("H", 1.0), Tier("FPKRT", 0.9), Tier("hnmk", 0.8))
CAP_TOPS = (Tier("HIEFKLMNTXZBDPR", 1.0),)
X_TOPS = (Tier("xzvw", 1.0), Tier("nmruaeosc", 0.7))
BARS = {"H": 0.5, "E": 0.65, "F": 0.55, "L": 0.65, "Z": 0.5}


def _edge_softness(glyph: CoverageGlyph, cap: float) -> float:
    """Extra partly covered pixels per edge, beyond the one that any crisp edge can have."""
    row = math.floor(glyph.baseline - 0.3 * cap)
    line = glyph.ink[row]
    edges = 2 * len(glyph.rows(0.3 * cap))
    return max(0.0, float(((line > FAINT) & (line < 1 - FAINT)).sum()) / max(edges, 1) - 1)


def _spacing(letters: Letters) -> tuple[list[float], float]:
    # Straight sides show the font's own spacing. Kerning and curves change it next to other letters.
    def gaps(first: str, second: str) -> list[float]:
        return [h.bounds[0] - g.bounds[2] for a, b, g, h in letters.pairs if a in first and b in second]

    for first, second, trust in (("n", "n", 1.0), ("hnm", "nmr", 0.9), ("hnmuidl", "hnmrikblpu", 0.3)):
        if found := gaps(first, second):
            return found, trust
    return [], 0.0


def _average_width(letters: Letters) -> tuple[float, int] | None:
    """Mean ink width in pixels, corrected for which letters the text happens to use.

    Text rich in "i" and "l" would otherwise look narrow. The correction uses how wide each letter is
    relative to the average in the catalog fonts.
    """
    typical = typical_widths()
    widths = {c: mean(g.bounds[2] - g.bounds[0] for g in gs) for c, gs in letters.by_char.items()}
    if not widths:
        return None
    return sum(widths.values()) / sum(typical[c] for c in widths), len(widths)


def _missing(needs: str) -> Measured:
    return Measured(None, 0.0, needs)


def measure(page: Page, segments: list[Segment], *, corrected: bool) -> tuple[str | None, dict[str, Measured]]:
    lines = _baselines(page, segments)
    letters = Letters()
    previous: tuple[Segment, CoverageGlyph] | None = None
    for s in segments:
        glyph = None
        if s.text in LETTERS and s.line in lines:
            boxes = [page.marks[m] for m in s.marks]
            middle = (min(b.x0 for b in boxes) + max(b.x1 for b in boxes)) / 2
            glyph = _crop(page, s.marks, lines[s.line].at(middle))
            letters.by_char[s.text].append(glyph)
            if previous and previous[0].line == s.line:
                letters.pairs.append((previous[0].text, s.text, previous[1], glyph))
        previous = (s, glyph) if glyph else None

    results: dict[str, Measured] = {}
    caps, cap_trust = letters.best(CAP_TOPS, lambda _, g: g.bounds[3])
    xs, x_trust = letters.best(X_TOPS, lambda _, g: g.bounds[3])
    if caps:
        unit, normalized_by, cap = median(caps), "cap_height", median(caps)
    elif xs:
        unit, normalized_by = median(xs), "x_height"
        # Only used to choose where on a letter to look, never as a result.
        cap = unit / 0.72
    else:
        reason = "Needs letters such as H, E, x, or n that sit on the baseline."
        return None, {name: _missing(reason) for name in MEASUREMENTS}
    general = (1.0 if caps else 0.7) * _trust(page.noise / 4)
    if not corrected and any(len(s.text) != 1 for s in segments):
        general *= 0.85

    if caps and xs:
        results["x_height_ratio"] = _summarize(xs, unit, x_trust)
    else:
        results["x_height_ratio"] = _missing("Needs a capital such as H and a small letter such as x.")
    ascenders, trust = letters.best((Tier("d", 1.0), Tier("bhkl", 0.95)), lambda _, g: g.bounds[3])
    results["ascender_ratio"] = _summarize(ascenders, unit, trust) if ascenders else _missing("Needs b, d, h, k, or l.")
    descenders, trust = letters.best((Tier("pq", 1.0), Tier("gyj", 0.4)), lambda _, g: -g.bounds[1])
    results["descender_ratio"] = (
        _summarize(descenders, unit, trust) if descenders else _missing("Needs p, q, g, y, or j.")
    )

    slants, trust = letters.best(
        SLANTED, lambda c, g: primitives.slant(g, cap if c.isupper() or c in "lhbk" else 0.72 * cap)
    )
    slant = 0.0
    if slants:
        # Letters lean relative to the baseline, not the page.
        slant = median(slants) - math.degrees(math.atan(median(line.slope for line in lines.values())))
        spread = pstdev(slants) / math.sqrt(len(slants))
        # Half a degree is the accuracy goal for slant, so it plays the role that 5% plays elsewhere.
        error = math.hypot(math.degrees(EDGE_ERROR / (0.5 * cap)), spread)
        results["slant_degrees"] = Measured(slant, trust * _trust(error / 0.5 * TARGET_ERROR))
    else:
        results["slant_degrees"] = _missing("Needs a letter with a straight stem, such as H, l, or n.")

    upright = letters.map(lambda g: g.upright(slant))
    stems, trust = upright.best(STEMS, lambda _, g: primitives.stem_width(g, cap))
    results["vertical_stem"] = (
        _summarize(stems, unit, trust) if stems else _missing("Needs a letter with a straight stem, such as H or n.")
    )
    bars, trust = upright.best((Tier("H", 1.0), Tier("EFLZ", 0.6)), lambda c, g: primitives.bar_thickness(g, BARS[c]))
    results["horizontal_stem"] = _summarize(bars, unit, trust) if bars else _missing("Needs H, E, F, L, or Z.")

    contrasts, trust = upright.best(
        (Tier("o", 1.0), Tier("O", 0.7), Tier("ce", 0.6)), lambda _, g: primitives.stroke_contrast(g)
    )
    if contrasts:
        thin = min(t for c in "oOce" for g in upright.by_char.get(c, ()) if (t := primitives.bar_thickness(g, 0.5)))
        results["contrast"] = _summarize(contrasts, 1, trust, pixels=thin)
    else:
        results["contrast"] = _missing("Needs a round letter such as o.")

    if average := _average_width(upright):
        width, count = average
        # Relative letter widths differ between designs by about 12%, measured across the catalog. The error
        # shrinks as more of the alphabet appears and vanishes when all of it does.
        error = 0.12 * math.sqrt((1 - count / len(LETTERS)) / count)
        results["average_width"] = Measured(width / unit, _trust(error))
    else:
        results["average_width"] = _missing("Needs some letters.")

    gaps, trust = _spacing(upright)
    results["spacing"] = (
        _summarize(gaps, unit, trust)
        if gaps
        else _missing("Needs neighboring letters with straight sides, such as nn or hi.")
    )

    corners, trust = upright.best(FEET, lambda _, g: primitives.corner_roundness(g, cap))
    stem_pixels = median(stems) if stems else 0.0
    if corners:
        # Blur rounds off square corners, so softer edges make this measurement less certain.
        stemmed = [g for tier in FEET for c in tier.letters for g in upright.by_char.get(c, ())]
        blur = median(_edge_softness(g, cap) for g in stemmed)
        roundness = median(corners)
        # Roundness is a square root of missing area, so a sliver of lost ink makes a square corner look clearly
        # round. This is how much smaller the value would be if edge error caused that much of the missing area.
        lost_ink = EDGE_ERROR * (1 + blur) / max(stem_pixels, 0.1)
        error = roundness - math.sqrt(max(0.0, roundness**2 - lost_ink / (1 - math.pi / 4)))
        # Fonts in the catalog differ by about 0.3, so an error of half that says little about the style.
        size_error = EDGE_ERROR / 2 / max(stem_pixels, 0.1)
        likely_error = math.hypot(size_error, error / 0.15 * TARGET_ERROR)
        results["corner_roundness"] = Measured(roundness, trust * _trust(likely_error))
    else:
        results["corner_roundness"] = _missing("Needs a letter with a straight stem, such as H or n.")

    votes, trust = upright.best(FEET, lambda _, g: primitives.has_serif(g, cap))
    if votes:
        share = mean(votes)
        agreement = abs(2 * share - 1)
        results["has_serifs"] = Measured(share > 0.5, trust * agreement * _trust(EDGE_ERROR / max(stem_pixels, 0.1)))
    else:
        results["has_serifs"] = _missing("Needs a letter with a straight stem, such as H or n.")

    final = {}
    for name in MEASUREMENTS:
        m = results[name]
        value = m.value if m.value is None or isinstance(m.value, bool) else round(float(m.value), 4)
        final[name] = Measured(value, round(m.confidence * general, 2), m.missing)
    return normalized_by, final


MEASUREMENTS = (
    "x_height_ratio",
    "ascender_ratio",
    "descender_ratio",
    "vertical_stem",
    "horizontal_stem",
    "contrast",
    "average_width",
    "slant_degrees",
    "spacing",
    "corner_roundness",
    "has_serifs",
)


@dataclass(frozen=True)
class Correction:
    """The user's version of the letter mapping, in the page rotation it was made for."""

    angle: float
    segments: list[Segment]


class InvalidCorrection(ValueError):
    pass


def analyze(data: bytes, text: str, correction: Correction | None = None) -> Analysis:
    gray = decode(data)
    ink, noise = to_ink(gray)
    if correction:
        page, segments, warnings, angle = (
            find_marks(rotate(ink, correction.angle), noise),
            correction.segments,
            [],
            correction.angle,
        )
        used = [m for s in segments for m in s.marks]
        if len(used) != len(set(used)) or not set(used) <= page.marks.keys() or not all(s.marks for s in segments):
            raise InvalidCorrection("The letter boxes do not match this image. Read the image again.")
    else:
        angle = coarse_skew(ink)
        page = find_marks(rotate(ink, angle), noise)
        segments, warnings = segment(page, text)
        slopes = [line.slope for line in _baselines(page, segments).values() if line.slope]
        if slopes:
            refined = round(angle + math.degrees(math.atan(median(slopes))), 2)
            # Rotating blurs the edges a little, so a tilt that cannot affect the results is left alone.
            refined = 0.0 if abs(refined) < 0.3 else refined
            if abs(refined - angle) >= 0.05:
                angle = refined
                page = find_marks(rotate(ink, angle), noise)
                segments, warnings = segment(page, text)
    normalized_by, measurements = measure(page, segments, corrected=correction is not None)
    width, height = page.size
    return Analysis(
        width=width,
        height=height,
        angle=angle,
        image_width=gray.shape[1],
        image_height=gray.shape[0],
        marks=[{"id": m.id, "box": [m.x0, m.y0, m.x1, m.y1]} for m in page.marks.values()],
        segments=segments,
        warnings=warnings,
        normalized_by=normalized_by,
        measurements=measurements,
    )
