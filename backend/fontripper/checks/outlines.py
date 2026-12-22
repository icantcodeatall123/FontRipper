"""Checks that edited outlines and metrics are still sound, compared with the base font before the edits."""

import math

import pathops
from fontTools.ttLib import TTFont

from fontripper.checks.findings import Finding, Severity, listed
from fontripper.geometry.outlines import Contour, from_path, to_path

SOURCE = "FontRipper"
MAX_COORDINATE = 16384
"""The TrueType specification's limit for the grid that glyphs are drawn on."""


class _Drawn:
    """What a glyph looks like once it is filled in."""

    def __init__(self, contours: list[Contour], smallest: float):
        self.contours = contours
        self.failed = self.crosses = self.wrong_winding = False
        self.filled = (0, 0)
        if not contours:
            return
        try:
            by_winding = [c.area for c in self._simplify(pathops.FillType.WINDING)]
            by_parity = [c.area for c in self._simplify(pathops.FillType.EVEN_ODD)]
        except pathops.PathOpsError:
            self.failed = True
            return
        visible = [a for a in by_winding if abs(a) > smallest]
        # `clockwise=True` gives filled shapes a positive area here, whichever way the font draws them.
        self.filled = sum(a > 0 for a in visible), sum(a < 0 for a in visible)
        # Filling by parity ignores direction, so it only changes a glyph whose lines cross.
        self.crosses = abs(sum(abs(c.area) for c in contours) - sum(map(abs, by_parity))) > smallest
        self.wrong_winding = not self.crosses and abs(sum(by_winding) - sum(by_parity)) > smallest

    def _simplify(self, fill: pathops.FillType) -> list[Contour]:
        path = to_path(self.contours)
        path.fillType = fill
        return from_path(pathops.simplify(path, clockwise=True))


def _contours(font: TTFont) -> dict[str, list[Contour]]:
    glyphs, contours = font.getGlyphSet(), {}
    for name in font.getGlyphOrder():
        path = pathops.Path()
        glyphs[name].draw(path.getPen(glyphSet=glyphs))
        contours[name] = from_path(path)
    return contours


def _compare(now: list[Contour], then: list[Contour], smallest: float) -> tuple[set[str], set[str]]:
    """Returns the kinds of problems a glyph has, and which of them the base font already had."""
    new, old = _Drawn(now, smallest), _Drawn(then, smallest)
    problems = {"crosses"} if new.failed or new.crosses else {"winding"} if new.wrong_winding else set()
    inherited = {"crosses"} if old.failed or old.crosses else {"winding"} if old.wrong_winding else set()
    # Counting the parts of a glyph means nothing if its lines already crossed in the base font.
    if "crosses" not in inherited:
        if new.filled[1] < old.filled[1]:
            problems.add("closed")
        if new.filled[0] > old.filled[0]:
            problems.add("broken")
        if new.filled[0] < old.filled[0] and new.filled[1] >= old.filled[1]:
            problems.add("touching")
    return problems, inherited


def _degenerate(font: TTFont) -> list[str]:
    """TrueType closes every contour by itself, so a contour with too few points is what an open one looks like."""
    found = []
    for name in font.getGlyphOrder():
        glyph = font["glyf"][name]
        if glyph.numberOfContours > 0:
            ends = [-1, *glyph.endPtsOfContours]
            if any(b - a < 3 and all(glyph.flags[i] & 1 for i in range(a + 1, b + 1)) for a, b in zip(ends, ends[1:])):
                found.append(name)
    return found


def _bad_metrics(font: TTFont, before: TTFont) -> list[str]:
    problems = []
    glyf, hmtx, hhea, os2, head = (font[t] for t in ("glyf", "hmtx", "hhea", "OS/2", "head"))
    lost = [n for n in font.getGlyphOrder() if hmtx[n][0] == 0 and before["hmtx"][n][0] > 0]
    if lost:
        problems.append(f"These glyphs have no width left: {listed(lost)}.")
    far = [
        n
        for n in font.getGlyphOrder()
        if glyf[n].numberOfContours
        and max(abs(v) for v in (glyf[n].xMin, glyf[n].yMin, glyf[n].xMax, glyf[n].yMax)) >= MAX_COORDINATE
    ]
    if far:
        problems.append(f"These glyphs reach outside the drawing area that fonts allow: {listed(far)}.")
    if hhea.ascent <= 0 or hhea.descent > 0:
        problems.append("The line height is invalid: the ascent must be above the baseline and the descent below it.")
    if os2.usWinAscent < head.yMax or os2.usWinDescent < -head.yMin:
        problems.append("Tall glyphs would be cut off on Windows.")
    if not all(math.isfinite(v) for v in (font["post"].italicAngle, head.fontRevision)):
        problems.append("The slant angle or version is not a number.")
    return problems


def check_outlines(font: TTFont, before: TTFont) -> list[Finding]:
    # Slivers under this size are invisible and come and go with rounding.
    smallest = (font["head"].unitsPerEm / 200) ** 2
    now, then = _contours(font), _contours(before)
    findings = []

    def report(names: list[str], title: str, detail: str, severity: Severity = Severity.ERROR) -> None:
        if names:
            findings.append(Finding(severity, title, f"{detail} Glyphs: {listed(names)}.", SOURCE))

    def split(affected: list[str], already: list[str], title: str, detail: str) -> None:
        report([n for n in affected if n not in already], title, detail)
        inherited = [n for n in affected if n in already]
        if inherited:
            text = f"{detail} The base font has the same problem. Glyphs: {listed(inherited)}."
            findings.append(Finding(Severity.WARNING, title, text, SOURCE, in_base=True))

    old_map, new_map = before.getBestCmap(), font.getBestCmap()
    missing = [f"U+{code:04X}" for code in sorted(old_map.keys() - new_map.keys())]
    missing += [n for n in then if n not in now or (then[n] and not now[n])]
    report(missing, "Missing glyphs", "These were in the base font and are now missing or empty.")
    found: dict[str, list[str]] = {}
    already: dict[str, list[str]] = {}
    for name in now:
        if not now[name] or not then.get(name):
            continue
        problems, inherited = _compare(now[name], then[name], smallest)
        if problems:
            # Skia can misread a join that is one unit wide, but seldom in both drawing directions.
            backward = [[c.reversed() for c in contours] for contours in (now[name], then[name])]
            problems &= _compare(*backward, smallest)[0]
        for kind in problems:
            found.setdefault(kind, []).append(name)
        for kind in inherited:
            already.setdefault(kind, []).append(name)
    split(
        found.get("crosses", []),
        already.get("crosses", []),
        "Lines that cross",
        "An outline crosses itself or another outline, which can leave gaps or marks when printed or cut.",
    )
    split(
        found.get("winding", []),
        already.get("winding", []),
        "Wrong contour direction",
        "An inner outline runs the same way as the shape around it, so its counter fills in.",
    )
    split(_degenerate(font), _degenerate(before), "Open contours", "An outline has too few points to enclose a shape.")
    report(
        found.get("closed", []),
        "Closed counters",
        "The space inside these letters filled in. Try less weight, more width, or less rounding.",
    )
    report(
        found.get("broken", []),
        "Broken strokes",
        "Thin strokes in these letters came apart. Try more weight or less contrast.",
    )
    report(
        found.get("touching", []),
        "Parts that touch",
        "Separate parts, such as an accent and its letter, now touch.",
        Severity.WARNING,
    )
    findings += [Finding(Severity.ERROR, "Invalid metrics", problem, SOURCE) for problem in _bad_metrics(font, before)]
    return findings
