"""Matches marks on the page to the text the user typed."""

import math
import re
import unicodedata
from dataclasses import dataclass

from fontripper.measure.alphabet import typical_widths
from fontripper.measure.page import Mark, Page

CAPS = set("ABCDEFGHIJKLMNOPQRSTUVWXYZ")
TALL = set("bdfhkl")
DEEP = set("gjpqy")
SMALL = set("acegmnopqrsuvwxyz")
FLAT_BOTTOM = set("AEFHIKLMNPRTXZfhiklmnrxz")
TWO_PARTS, THREE_PARTS = set('ij!?:;="'), set("%…")
SIDE_BY_SIDE = set('"%…')
ATTACHED_ACCENTS = {"\u0327", "\u0328", "\u031b", "\u0338"}
MAX_PARTS, MAX_JOINED = 4, 4


@dataclass(frozen=True)
class Segment:
    text: str
    """The character these marks show. Empty if unknown, longer than one if letters touch."""
    marks: tuple[int, ...]
    line: int


def expected_parts(char: str) -> int:
    base, *accents = unicodedata.normalize("NFD", char)
    if base in "ij" and accents:
        # An accent replaces the dot.
        base = "l"
    parts = 3 if base in THREE_PARTS else 2 if base in TWO_PARTS else 1
    return parts + sum(2 if a == "\u0308" else a not in ATTACHED_ACCENTS for a in accents)


def _extent(char: str) -> tuple[float, float] | None:
    """Rough top and bottom of a letter, with the baseline at 0 and cap height at 1."""
    if char in CAPS or char.isdigit():
        return 1.0, 0.0
    if char in "ij":
        return 1.0, -0.28 if char == "j" else 0.0
    if char == "t":
        return 0.92, 0.0
    if char in TALL:
        return 1.05, 0.0
    if char in SMALL:
        return 0.72, -0.28 if char in DEEP else 0.0
    return None


def _text_extent(text: str) -> tuple[float, float] | None:
    extents = [e for c in text if (e := _extent(c))]
    return (max(e[0] for e in extents), min(e[1] for e in extents)) if extents else None


def split_lines(marks: list[Mark], count: int) -> list[list[Mark]]:
    if count <= 1:
        return [marks]
    tallest = max(m.height for m in marks)
    letters = sorted((m for m in marks if m.height >= 0.4 * tallest), key=lambda m: m.y0 + m.y1)
    if len(letters) < count:
        return [marks]
    gaps = [(b.y0 + b.y1 - a.y0 - a.y1, i + 1) for i, (a, b) in enumerate(zip(letters, letters[1:]))]
    cuts = [0, *sorted(i for _, i in sorted(gaps, reverse=True)[: count - 1]), len(letters)]
    lines = [letters[a:b] for a, b in zip(cuts, cuts[1:])]
    extents = [(min(m.y0 for m in line), max(m.y1 for m in line)) for line in lines]
    known = {m.id for m in letters}
    for mark in marks:
        if mark.id not in known:
            middle = (mark.y0 + mark.y1) / 2
            nearest = min(range(count), key=lambda i: max(extents[i][0] - middle, middle - extents[i][1], 0))
            lines[nearest].append(mark)
    return lines


def _align(chars: str, marks: list[Mark], line: int) -> tuple[list[Segment], float]:
    """Cheapest way to pair characters with marks in reading order, and its cost."""
    marks = sorted(marks, key=lambda m: m.x0 + m.x1)
    top, bottom = min(m.y0 for m in marks), max(m.y1 for m in marks)
    whole = _text_extent(chars)

    def misfit(text: str, group: list[Mark]) -> float:
        extent = _text_extent(text)
        if not extent or not whole:
            return 0.0
        scale = (bottom - top) / (whole[0] - whole[1])
        expected_top, expected_bottom = top + (whole[0] - extent[0]) * scale, top + (whole[0] - extent[1]) * scale
        actual_top, actual_bottom = min(m.y0 for m in group), max(m.y1 for m in group)
        return (abs(actual_top - expected_top) + abs(actual_bottom - expected_bottom)) / scale

    widths = typical_widths()
    expected_total = sum(widths.get(c, 0.0) for c in chars)
    width_unit = sum(m.width for m in marks) / expected_total if expected_total else 0.0

    def wrong_width(text: str, group: list[Mark]) -> float:
        # Only a hint, because designs differ. It decides which letters are the ones that touch.
        if not width_unit or not all(c in widths for c in text):
            return 0.0
        actual = max(m.x1 for m in group) - min(m.x0 for m in group)
        return min(0.6, 0.4 * abs(math.log(actual / (width_unit * sum(widths[c] for c in text)))))

    def scattered(char: str, group: list[Mark]) -> float:
        if char in SIDE_BY_SIDE:
            return 0.0
        # Dots and accents sit above or below their letter. Marks side by side are more likely two letters.
        shared = min(m.x1 for m in group) - max(m.x0 for m in group)
        return 1.0 if shared < 0 else 0.0

    n, m = len(chars), len(marks)
    best: list[list[tuple[float, tuple[int, int] | None]]] = [[(float("inf"), None)] * (m + 1) for _ in range(n + 1)]
    best[0][0] = (0.0, None)

    def offer(i: int, j: int, cost: float, source: tuple[int, int]) -> None:
        if cost < best[i][j][0]:
            best[i][j] = (cost, source)

    # The costs only need the right order: a plain match is free, touching letters beat dropping one,
    # and an unexplained mark or character is the last resort.
    for i in range(n + 1):
        for j in range(m + 1):
            cost = best[i][j][0]
            if cost == float("inf"):
                continue
            if i < n:
                offer(i + 1, j, cost + 1.5, (i, j))
                for k in range(1, min(MAX_PARTS, m - j) + 1):
                    group = marks[j : j + k]
                    parts = abs(k - expected_parts(chars[i]))
                    fit = misfit(chars[i], group) + wrong_width(chars[i], group) + scattered(chars[i], group)
                    offer(i + 1, j + k, cost + parts + fit, (i, j))
            if j < m:
                offer(i, j + 1, cost + 1.4, (i, j))
                for k in range(2, min(MAX_JOINED, n - i) + 1):
                    joined = chars[i : i + k]
                    fit = misfit(joined, [marks[j]]) + wrong_width(joined, [marks[j]])
                    offer(i + k, j + 1, cost + 0.9 * (k - 1) + fit, (i, j))

    segments, i, j = [], n, m
    while source := best[i][j][1]:
        a, b = source
        if b < j:
            segments.append(Segment(chars[a:i], tuple(mark.id for mark in marks[b:j]), line))
        i, j = a, b
    return segments[::-1], best[n][m][0]


def segment(page: Page, text: str) -> tuple[list[Segment], list[str]]:
    """Segments in reading order, and warnings about anything that did not match."""
    lines = [re.sub(r"\s+", "", line) for line in text.splitlines()]
    lines = [line for line in lines if line]
    rows = split_lines(list(page.marks.values()), len(lines))
    warnings = []
    if len(rows) != len(lines):
        warnings.append("The image seems to have fewer lines than the text.")
        lines = ["".join(lines)]
    segments = [s for i, (chars, row) in enumerate(zip(lines, rows)) for s in _align(chars, row, i)[0]]

    unknown = sum(not s.text for s in segments)
    touching = [s.text for s in segments if len(s.text) > 1]
    odd = [s.text for s in segments if len(s.text) == 1 and len(s.marks) != expected_parts(s.text)]
    missing = sum(map(len, lines)) - sum(len(s.text) for s in segments)
    if unknown:
        warnings.append(f"{unknown} mark{'s' * (unknown != 1)} could not be matched to a letter.")
    if missing:
        warnings.append(f"{missing} typed character{'s' * (missing != 1)} could not be found in the image.")
    if odd:
        warnings.append(f"These letters have an unusual number of parts, so check their boxes: {', '.join(odd)}.")
    if touching:
        warnings.append(f"These letters touch, so they are not measured: {', '.join(touching)}.")
    return segments, warnings
