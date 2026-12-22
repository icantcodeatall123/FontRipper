"""Rounds the outward corners of a shape."""

import math

import numpy as np

from fontripper.geometry.outlines import Contour, previous

MIN_TURN = math.radians(25)
"""Shallower joins are how fonts draw flat facets in curves, not corners."""
MAX_TURN = math.radians(165)
"""Anything sharper is a fold left by another edit, not a tip."""
END_TURN = (math.radians(55), math.radians(125))
END_TOTAL = (math.radians(150), math.radians(210))
"""At a stroke's end, two corners turn the outline back on itself. The range allows for slanted cuts and tapers."""
END_LENGTH = 1.6
"""Longest stroke end, in stems. Diagonal cuts and wide figures reach 1.5; the foot of a slab serif starts near 2."""
MAX_CUT = 3.0
"""In radii. Keeps sharp tips, where a true arc would start far down both sides, from losing their length."""
SPECK = 0.25
"""In stems. Longest outline that counts as a blunted corner. Fonts with rounder corners are left as they were drawn."""

Segment = tuple[np.ndarray, ...]
"""Two points for a line, or three for a curve with one handle."""


def _segments(contour: Contour) -> list[Segment]:
    points, on = contour.points, contour.on_curve
    n, segments = len(points), []
    for i in range(n):
        before, here, after = points[i - 1], points[i], points[(i + 1) % n]
        if not on[i]:
            start = before if on[i - 1] else (before + here) / 2
            end = after if on[(i + 1) % n] else (here + after) / 2
            segments.append((start, here, end))
        elif on[(i + 1) % n]:
            segments.append((here, after))
    return [s for s in segments if np.abs(s[0] - s[-1]).max() > 1e-6]


_STEPS = np.linspace(0, 1, 9)[:, None]


def _length(segment: Segment) -> float:
    if len(segment) == 2:
        return math.dist(*segment)
    a, b, c = segment
    curve = (1 - _STEPS) ** 2 * a + 2 * _STEPS * (1 - _STEPS) * b + _STEPS**2 * c
    return float(np.hypot(*(curve[1:] - curve[:-1]).T).sum())


def _unit(vector: np.ndarray) -> np.ndarray:
    return vector / max(math.hypot(*vector), 1e-9)


def _heading(segment: Segment, at_end: bool) -> np.ndarray:
    pairs = zip(segment, segment[1:])
    ordered = list(pairs)[::-1] if at_end else list(pairs)
    for a, b in ordered:
        if np.abs(a - b).max() > 1e-6:
            return _unit(b - a)
    return np.zeros(2)


def _split(segment: Segment, t: float) -> tuple[Segment, Segment]:
    if len(segment) == 2:
        middle = segment[0] + (segment[1] - segment[0]) * t
        return (segment[0], middle), (middle, segment[1])
    a, b, c = segment
    ab, bc = a + (b - a) * t, b + (c - b) * t
    middle = ab + (bc - ab) * t
    return (a, ab, middle), (middle, bc, c)


def _without_specks(segments: list[Segment], limit: float) -> list[tuple[Segment, float]]:
    """Fonts often blunt a corner with a few tiny lines. Replacing them leaves one corner to round, not several.

    Pairs each segment with the radius that its starting corner had, so that rounding never makes it sharper.
    """
    n = len(segments)
    long = [i for i in range(n) if _length(segments[i]) >= limit]
    if len(long) < 2 or len(long) == n:
        return [(segment, 0.0) for segment in segments]
    between = [
        [segments[k % n] for k in range(i + 1, j + (n if j <= i else 0))] for i, j in zip(long, long[1:] + long[:1])
    ]
    corners: list[tuple[np.ndarray, float] | None] = []
    for i, j, run in zip(long, long[1:] + long[:1], between):
        total, turn = sum(map(_length, run)), abs(_turn(segments[i], segments[j]))
        blunted = run and total < limit and MIN_TURN < turn < math.pi - 0.3
        point = _meeting_point(segments[i], segments[j], 2 * limit) if blunted else None
        corners.append(None if point is None else (point, total / turn))
    result = []
    for k, i in enumerate(long):
        segment, radius = segments[i], 0.0
        if corners[k - 1]:
            point, radius = corners[k - 1]
            segment = (point, *segment[1:])
        if corners[k]:
            segment = (*segment[:-1], corners[k][0])
        result.append((segment, radius))
        if not corners[k]:
            result += [(speck, 0.0) for speck in between[k]]
    return result


def _meeting_point(before: Segment, after: Segment, reach: float) -> np.ndarray | None:
    """Where two segments would meet if they continued straight on, unless that is further away than `reach`."""
    a, b = _heading(before, at_end=True), _heading(after, at_end=False)
    cross = a[0] * b[1] - a[1] * b[0]
    gap = after[0] - before[-1]
    along = (gap[0] * b[1] - gap[1] * b[0]) / cross
    return before[-1] + a * along if 0 <= along <= reach else None


def _trim_start(side: list[Segment], cut: float) -> list[Segment]:
    """Removes a length from the start of a side. Treats a curve as if it were drawn at an even speed."""
    for i, segment in enumerate(side):
        length = _length(segment)
        if cut < length:
            return [_split(segment, cut / length)[1] if cut else segment, *side[i + 1 :]]
        cut -= length
    return side[-1:]


def _reverse(side: list[Segment]) -> list[Segment]:
    return [segment[::-1] for segment in reversed(side)]


def _turn(before: Segment, after: Segment) -> float:
    a, b = _heading(before, at_end=True), _heading(after, at_end=False)
    return -math.atan2(a[0] * b[1] - a[1] * b[0], float(a @ b))


def _sides(segments: list[Segment]) -> tuple[list[list[Segment]], list[float], list[int]]:
    """Splits an outline at its corners. Side i starts at corner i, which turns by angle i at the start of segment i.
    Outward corners turn clockwise, in counters too, and have positive angles."""
    turns = [_turn(segments[i - 1], segments[i]) for i in range(len(segments))]
    corners = [i for i, turn in enumerate(turns) if abs(turn) > MIN_TURN]
    sides = []
    for i, first in enumerate(corners):
        last = corners[(i + 1) % len(corners)]
        last += len(segments) if last <= first else 0
        sides.append([segments[k % len(segments)] for k in range(first, last)])
    return sides, [turns[i] for i in corners], corners


def round_corners(contour: Contour, *, stem: float, corners: float, terminals: float) -> Contour:
    """`corners` and `terminals` run from 0 to 1, where 1 turns the end of a stem into a half circle."""
    segments = _segments(contour)
    if len(segments) < 2:
        return contour
    pairs = _without_specks(segments, SPECK * stem)
    sides, turns, starts = _sides([segment for segment, _ in pairs])
    n = len(sides)
    if n < 2:
        return contour
    lengths = [sum(map(_length, side)) for side in sides]
    radii = [corners * stem / 2 if MIN_TURN < turn < MAX_TURN else 0.0 for turn in turns]
    for i in range(n):
        j = (i + 1) % n
        is_end = (
            all(END_TURN[0] < turns[k] < END_TURN[1] for k in (i, j))
            and END_TOTAL[0] < turns[i] + turns[j] < END_TOTAL[1]
            and lengths[i] <= END_LENGTH * stem
        )
        if is_end:
            for k in (i, j):
                radii[k] = max(radii[k], terminals * lengths[i] / 2)
    radii = [max(radius, pairs[start][1]) for radius, start in zip(radii, starts)]

    # A corner uses up part of the sides next to it. Two corners share a side in proportion to what each one wants.
    wanted = [r * min(MAX_CUT, math.tan(abs(turn) / 2)) if r else 0.0 for r, turn in zip(radii, turns)]
    cuts = list(wanted)
    for i in range(n):
        j = (i + 1) % n
        total = wanted[i] + wanted[j]
        if total > lengths[i] * 0.999:
            share = lengths[i] * 0.999 / total
            cuts[i], cuts[j] = min(cuts[i], wanted[i] * share), min(cuts[j], wanted[j] * share)
    if max(cuts) < 0.5:
        return contour

    trimmed = [
        _reverse(_trim_start(_reverse(_trim_start(side, cuts[i])), cuts[(i + 1) % n])) for i, side in enumerate(sides)
    ]
    points: list[np.ndarray] = []
    on_curve: list[bool] = []
    for i, side in enumerate(trimmed):
        if cuts[i] >= 0.5:
            before, after = trimmed[i - 1][-1], side[0]
            handles = _arc_handles(before[-1], _heading(before, at_end=True), after[0], _heading(after, at_end=False))
            # Two curves follow a quarter circle to within 0.4% of its radius. One would be off by 6%.
            points += [before[-1], *handles]
            on_curve += [True, False, False]
        for segment in side:
            points += segment[:-1]
            on_curve += [True, False][: len(segment) - 1]
    result = np.array(points)
    kept = np.abs(result - previous(result)).max(axis=1) > 0.01
    return Contour(result[kept], np.array(on_curve)[kept])


def _arc_handles(a, heading_a, b, heading_b) -> tuple[np.ndarray, np.ndarray]:
    cross = heading_a[0] * heading_b[1] - heading_a[1] * heading_b[0]
    turn = abs(math.atan2(cross, float(heading_a @ heading_b)))
    chord = b - a
    reach = chord / 2
    if abs(cross) > 1e-3:
        along_a = (chord[0] * heading_b[1] - chord[1] * heading_b[0]) / cross
        along_b = (heading_a[0] * chord[1] - heading_a[1] * chord[0]) / cross
        limit = 4 * math.hypot(*chord)
        if 0 < along_a < limit and 0 < along_b < limit:
            share = math.tan(turn / 4) / math.tan(turn / 2)
            return a + heading_a * along_a * share, b - heading_b * along_b * share
    return a + reach * 0.5, b - reach * 0.5
