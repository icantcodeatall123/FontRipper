"""Moves the edge of a shape without adding or removing points, so curves keep the structure they were drawn with."""

import numpy as np

from fontripper.geometry.outlines import Contour, following, previous

MAX_MITER = 2.0
"""Sharp tips would otherwise grow into long spikes. Letter apexes and serifs stay well below this."""
CORNER_SINE = 0.2
"""About 12 degrees. Edges closer to parallel than this meet too far away to compute a corner from."""
SMOOTH_SINE = 0.05
"""About 3 degrees. Rounding to whole units bends curves that were drawn smooth by up to this much."""

DETAIL_LENGTH = 2.5
"""Outline length, in multiples of the distance moved, below which a bend moves as one piece. A quarter circle this
long has a radius of 1.6 distances. Moving the points of a tighter one separately would fold it over itself."""
DETAIL_TURN = np.cos(np.radians(150))
"""The end of a thin stroke turns further than this and has no single direction to move in."""


def _directions(points: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Unit vector and length of the line from each point to the next one."""
    steps = following(points) - points
    lengths = np.hypot(*steps.T)
    if not lengths.all():
        # A point that repeats the previous one takes its direction from the next distinct point.
        for i in np.flatnonzero(lengths == 0)[::-1]:
            j = (i + 1) % len(points)
            while lengths[j] == 0 and j != i:
                j = (j + 1) % len(points)
            steps[i], lengths[i] = steps[j], lengths[j]
    lengths = np.maximum(lengths, 1e-9)
    return steps / lengths[:, None], lengths


def outward(contour: Contour) -> np.ndarray:
    """Unit vectors that point away from the filled side of the outline at each point."""
    after, _ = _directions(contour.points)
    summed = previous(after) + after
    normals = np.column_stack([-summed[:, 1], summed[:, 0]])
    return normals / np.maximum(np.hypot(*normals.T), 1e-9)[:, None]


def edge_shifts(contour: Contour, dx: float, dy: float) -> np.ndarray:
    """How far each point moves when upright edges move outward by `dx` and level edges by `dy`.

    Sloped edges move by a mix of the two, and corners move to where their two edges meet again.
    """
    after, length_after = _directions(contour.points)
    before, length_before = previous(after), previous(length_after)
    shifts = _corner_shifts(before, after, dx, dy)

    distance = dx if abs(dx) > abs(dy) else dy
    sine = before[:, 0] * after[:, 1] - before[:, 1] * after[:, 0]
    opens = sine * distance <= 0
    size = np.maximum(np.hypot(*shifts.T), 1e-9)
    spike = np.where(opens, np.minimum(1, MAX_MITER * abs(distance) / size), 1)
    # On the inside of a corner, both neighboring lines get shorter. Past half their length, their ends could cross.
    shortening = np.maximum(np.abs((shifts * before).sum(axis=1)), np.abs((shifts * after).sum(axis=1)))
    room = np.minimum(length_before, length_after) / 2
    crowded = np.where(~opens & (shortening > room), room / np.maximum(shortening, 1e-9), 1)
    shifts *= (spike * crowded)[:, None]

    for first, last in _details(length_after, DETAIL_LENGTH * abs(distance)):
        into, out = before[first : first + 1], after[last % len(after)][None]
        if (into * out).sum() > DETAIL_TURN:
            shift = _corner_shifts(into, out, dx, dy)[0]
            limit = MAX_MITER * abs(distance) / max(np.hypot(*shift), 1e-9)
            shifts[np.arange(first, last + 1) % len(shifts)] = shift * min(1, limit)
    return shifts


def _corner_shifts(before: np.ndarray, after: np.ndarray, dx: float, dy: float) -> np.ndarray:
    amounts = np.array([dx, dy])
    normal_in = np.column_stack([-before[:, 1], before[:, 0]])
    normal_out = np.column_stack([-after[:, 1], after[:, 0]])
    summed = normal_in + normal_out
    straight = summed / np.maximum(np.hypot(*summed.T), 1e-9)[:, None] * amounts
    # Solves for the one move that takes both edges as far along their normals as they should go.
    cross = normal_in[:, 0] * normal_out[:, 1] - normal_in[:, 1] * normal_out[:, 0]
    far_in, far_out = (normal_in**2 * amounts).sum(axis=1), (normal_out**2 * amounts).sum(axis=1)
    divisor = np.where(np.abs(cross) < CORNER_SINE, 1, cross)
    x = (far_in * normal_out[:, 1] - far_out * normal_in[:, 1]) / divisor
    y = (far_out * normal_in[:, 0] - far_in * normal_out[:, 0]) / divisor
    return np.where(np.abs(cross)[:, None] < CORNER_SINE, straight, np.column_stack([x, y]))


def _details(lengths: np.ndarray, limit: float) -> list[tuple[int, int]]:
    """First and last point of every run of short lines that is no longer than the limit in total."""
    short = lengths < limit
    if short.all() or not short.any():
        return []
    n, runs = len(lengths), []
    start = int(np.argmin(short)) + 1
    i = start
    while i < start + n:
        if not short[i % n]:
            i += 1
            continue
        first, total = i, 0.0
        while short[i % n]:
            total += lengths[i % n]
            i += 1
        if total < limit:
            runs.append((first % n, first % n + i - first))
    return runs


def smooth_points(contour: Contour) -> np.ndarray:
    """Indexes of on-curve points that join two curves without a corner."""
    off = ~contour.on_curve
    after, _ = _directions(contour.points)
    before = previous(after)
    sine = before[:, 0] * after[:, 1] - before[:, 1] * after[:, 0]
    straight = (np.abs(sine) < SMOOTH_SINE) & ((before * after).sum(axis=1) > 0)
    return np.flatnonzero(contour.on_curve & previous(off) & following(off) & straight)


def restore_smoothness(contour: Contour, smooth: np.ndarray) -> None:
    """Puts joins back on the line between their curve handles, which uneven vertical moves can bend."""
    points = contour.points
    for i in smooth:
        a, b = points[i - 1], points[(i + 1) % len(points)]
        span = b - a
        if (size := span @ span) > 0:
            points[i] = a + span * np.clip((points[i] - a) @ span / size, 0, 1)
