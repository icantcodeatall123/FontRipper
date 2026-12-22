"""An editable copy of a static font's outlines, spacing, and anchor positions.

Coordinates stay fractional until `write`, so several edits in a row do not add up rounding errors.
"""

from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from itertools import combinations

import numpy as np
import pathops
from fontTools.misc.roundTools import otRound
from fontTools.pens.basePen import AbstractPen
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import otTables
from fontTools.ttLib.tables._g_l_y_f import USE_MY_METRICS, Glyph, GlyphComponent

from fontripper.measure.shapes import FlattenPen, OutlineGlyph

FIXED_PITCH_SAMPLE = "ilmwWMA."


# np.roll does the same, but takes five times as long on arrays this small, and edits call these constantly.
def following(values: np.ndarray) -> np.ndarray:
    """The value after each one, around a closed outline."""
    return np.concatenate((values[1:], values[:1]))


def previous(values: np.ndarray) -> np.ndarray:
    return np.concatenate((values[-1:], values[:-1]))


@dataclass
class Contour:
    points: np.ndarray
    on_curve: np.ndarray

    def draw(self, pen: AbstractPen) -> None:
        points = [tuple(map(float, p)) for p in self.points]
        if not self.on_curve.any():
            pen.qCurveTo(*points, None)
        else:
            first = int(np.argmax(self.on_curve))
            pen.moveTo(points[first])
            pending = []
            for i in range(first + 1, first + len(points) + 1):
                i %= len(points)
                pending.append(points[i])
                if self.on_curve[i]:
                    pen.lineTo(*pending) if len(pending) == 1 else pen.qCurveTo(*pending)
                    pending = []
        pen.closePath()

    @property
    def area(self) -> float:
        """Positive for a filled shape and negative for a counter, following TrueType winding."""
        x, y = self.polygon.T
        return float((following(x) * y - x * following(y)).sum() / 2)

    def reversed(self) -> "Contour":
        return Contour(self.points[::-1].copy(), self.on_curve[::-1].copy())

    @property
    def polygon(self) -> np.ndarray:
        """Points of a polygon with exactly the area inside the curves."""
        points, on = self.points, self.on_curve
        if on.all():
            return points
        before, after = previous(points), following(points)
        start = np.where(previous(on)[:, None], before, (before + points) / 2)
        end = np.where(following(on)[:, None], after, (points + after) / 2)
        # A quadratic curve covers two thirds of the triangle that its control point forms.
        chord = (start + end) / 2
        middle = chord + (points - chord) * 2 / 3
        corner = on[:, None]
        # On-curve points repeat three times, which adds nothing to the area or the outline length.
        return np.stack(
            [np.where(corner, points, start), np.where(corner, points, middle), np.where(corner, points, end)], axis=1
        ).reshape(-1, 2)


@dataclass
class Part:
    """A reference to another glyph. References that scale or rotate are drawn out instead."""

    glyph: str
    x: float
    y: float
    use_metrics: bool


@dataclass
class Shape:
    contours: list[Contour] = field(default_factory=list)
    parts: list[Part] = field(default_factory=list)
    counterclockwise: bool = False
    """How the base font draws filled shapes. Editing assumes clockwise, and `write` restores the original."""

    @classmethod
    def drawn(cls, contours: list[Contour]) -> "Shape":
        if sum(c.area for c in contours) >= 0:
            return cls(contours)
        return cls([c.reversed() for c in contours], counterclockwise=True)


def _contours(glyph: Glyph) -> list[Contour]:
    contours, start = [], 0
    for end in glyph.endPtsOfContours:
        points = np.array(glyph.coordinates[start : end + 1], dtype=float)
        on_curve = np.array([bool(f & 1) for f in glyph.flags[start : end + 1]])
        start = end + 1
        repeated = (points == previous(points)).all(axis=1) & (on_curve == previous(on_curve))
        points, on_curve = points[~repeated], on_curve[~repeated]
        # Some fonts keep one-point contours as anchors. They draw nothing.
        if len(points) > 2 or (len(points) == 2 and not on_curve.all()):
            contours.append(Contour(points, on_curve))
    return contours


class _ContourPen(AbstractPen):
    def __init__(self):
        self.contours: list[Contour] = []
        self._points: list[tuple[float, float]] = []
        self._on: list[bool] = []

    def moveTo(self, pt):
        self._points, self._on = [pt], [True]

    def lineTo(self, pt):
        self.qCurveTo(pt)

    def qCurveTo(self, *points):
        if points[-1] is None:
            self._points, self._on = list(points[:-1]), [False] * (len(points) - 1)
            return
        self._points += points
        self._on += [False] * (len(points) - 1) + [True]

    def closePath(self):
        if len(self._points) > 1 and self._on[-1] and self._on[0] and self._points[0] == self._points[-1]:
            self._points.pop()
            self._on.pop()
        if len(self._points) > 2:
            self.contours.append(Contour(np.array(self._points, dtype=float), np.array(self._on)))

    endPath = closePath


def to_path(contours: list[Contour]) -> pathops.Path:
    path = pathops.Path()
    pen = path.getPen()
    for contour in contours:
        contour.draw(pen)
    return path


def from_path(path: pathops.Path) -> list[Contour]:
    pen = _ContourPen()
    path.draw(pen)
    return pen.contours


class Outlines:
    def __init__(self, font: TTFont):
        self.font = font
        self.order = font.getGlyphOrder()
        self.cmap = font.getBestCmap()
        self.units_per_em = font["head"].unitsPerEm
        self.advances = {name: float(font["hmtx"][name][0]) for name in self.order}
        self.shapes = {name: self._load(name) for name in self.order}
        self.merge_touching_parts()
        self.notes: list[str] = []
        widths = {self.advances[self.cmap[ord(c)]] for c in FIXED_PITCH_SAMPLE if ord(c) in self.cmap}
        self.fixed_pitch = len(widths) == 1

    def _load(self, name: str) -> Shape:
        glyf = self.font["glyf"]
        glyph = glyf[name]
        if not glyph.isComposite():
            return Shape.drawn(_contours(glyph)) if glyph.numberOfContours > 0 else Shape()
        parts = self._parts(name)
        if parts is not None:
            return Shape(parts=parts)
        recorder = DecomposingRecordingPen(self.font.getGlyphSet())
        self.font.getGlyphSet()[name].draw(recorder)
        path = pathops.Path()
        recorder.replay(path.getPen())
        # Mirrored parts run the other way around, which edits would mistake for counters.
        return Shape.drawn(from_path(pathops.simplify(path, clockwise=True)))

    def _parts(self, name: str) -> list[Part] | None:
        """Flattens references to references. Returns None if any part cannot be expressed as a plain offset."""
        parts = []
        for component in self.font["glyf"][name].components:
            if hasattr(component, "transform") or hasattr(component, "firstPt"):
                return None
            uses_metrics = bool(component.flags & USE_MY_METRICS)
            if not self.font["glyf"][component.glyphName].isComposite():
                parts.append(Part(component.glyphName, float(component.x), float(component.y), uses_metrics))
                continue
            nested = self._parts(component.glyphName)
            if nested is None:
                return None
            parts += [
                Part(p.glyph, p.x + component.x, p.y + component.y, p.use_metrics and uses_metrics) for p in nested
            ]
        return parts

    def merge_touching_parts(self) -> None:
        """Some fonts attach cedillas and horns edge to edge. Editing the pieces separately would pull them apart."""
        for name, shape in self.composite():
            boxes = []
            for part in shape.parts:
                if box := self.bounds(part.glyph):
                    boxes.append((box[0] + part.x, box[1] + part.y, box[2] + part.x, box[3] + part.y))
            if not any(
                a[0] <= b[2] and b[0] <= a[2] and a[1] <= b[3] and b[1] <= a[3] for a, b in combinations(boxes, 2)
            ):
                continue
            contours = [contour for part in shape.parts for contour in self._placed(part)]
            try:
                merged = from_path(pathops.simplify(to_path(contours), clockwise=True))
            except pathops.PathOpsError:
                continue
            overlap = sum(c.area for c in contours) - sum(c.area for c in merged)
            if len(merged) < len(contours) or abs(overlap) > 1:
                reverse = any(self.shapes[part.glyph].counterclockwise for part in shape.parts)
                self.shapes[name] = Shape(merged, counterclockwise=reverse)

    def _placed(self, part: Part) -> list[Contour]:
        return [Contour(c.points + (part.x, part.y), c.on_curve) for c in self.shapes[part.glyph].contours]

    def simple(self) -> Iterator[tuple[str, Shape]]:
        return ((name, shape) for name, shape in list(self.shapes.items()) if shape.contours)

    def composite(self) -> Iterator[tuple[str, Shape]]:
        return ((name, shape) for name, shape in list(self.shapes.items()) if shape.parts)

    def contours(self, name: str) -> list[Contour]:
        shape = self.shapes[name]
        placed = [contour for part in shape.parts for contour in self._placed(part)]
        return shape.contours + placed

    def bounds(self, name: str) -> tuple[float, float, float, float] | None:
        pieces = [c.polygon for c in self.contours(name)]
        if not pieces:
            return None
        points = np.concatenate(pieces)
        return (*points.min(axis=0), *points.max(axis=0))

    def flattened(self, name: str) -> OutlineGlyph:
        pen = FlattenPen(None)
        for contour in self.contours(name):
            contour.draw(pen)
        return OutlineGlyph(pen.contours)

    def scale_advances(self, scale: float, extra: float) -> None:
        for name, advance in self.advances.items():
            # Combining marks have no width of their own and must keep none.
            if advance:
                # Tight tracking would otherwise leave thin spaces and fraction bars without any width.
                self.advances[name] = max(scale * advance / 2, scale * advance + extra)

    def move_anchors(self, place: Callable[[str, float, float], tuple[float, float]]) -> None:
        for name, anchor in _anchors(self.font):
            anchor.XCoordinate, anchor.YCoordinate = place(name, anchor.XCoordinate, anchor.YCoordinate)
        for name, caret in _carets(self.font):
            caret.Coordinate = place(name, caret.Coordinate, 0)[0]

    def scale_kerning(self, scale: float) -> None:
        for value in _adjustments(self.font):
            for attribute in ("XPlacement", "XAdvance"):
                if hasattr(value, attribute):
                    setattr(value, attribute, getattr(value, attribute) * scale)
        for table in self.font["kern"].kernTables if "kern" in self.font else ():
            for pair in getattr(table, "kernTable", {}):
                table.kernTable[pair] *= scale

    def write(self) -> TTFont:
        font = self.font
        glyf, hmtx = font["glyf"], font["hmtx"]
        for name, shape in self.shapes.items():
            if shape.parts:
                glyf[name] = _composite_glyph(shape.parts)
            elif shape.contours:
                pen = TTGlyphPen(None)
                for contour in rounded(shape.contours):
                    (contour.reversed() if shape.counterclockwise else contour).draw(pen)
                glyf[name] = pen.glyph()
            else:
                glyf[name] = Glyph()
        for name in self.order:
            glyf[name].recalcBounds(glyf)
            hmtx[name] = (otRound(self.advances[name]), getattr(glyf[name], "xMin", 0))
        for _, anchor in _anchors(font):
            anchor.XCoordinate, anchor.YCoordinate = otRound(anchor.XCoordinate), otRound(anchor.YCoordinate)
        for _, caret in _carets(font):
            caret.Coordinate = otRound(caret.Coordinate)
        for value in _adjustments(font):
            for attribute in ("XPlacement", "XAdvance"):
                if hasattr(value, attribute):
                    setattr(value, attribute, otRound(getattr(value, attribute)))
        for table in font["kern"].kernTables if "kern" in font else ():
            for pair, amount in getattr(table, "kernTable", {}).items():
                table.kernTable[pair] = otRound(amount)
        return font


def rounded(contours: list[Contour]) -> list[Contour]:
    """The contours as the font file stores them, with whole-number coordinates."""
    result = []
    for contour in contours:
        points, on_curve = np.floor(contour.points + 0.5), contour.on_curve.copy()
        repeated = (points == previous(points)).all(axis=1)
        for i in np.flatnonzero(repeated)[::-1]:
            on_curve[i - 1] |= on_curve[i]
        if (~repeated).sum() > 2:
            result.append(Contour(points[~repeated], on_curve[~repeated]))
    return result


def _composite_glyph(parts: list[Part]) -> Glyph:
    glyph = Glyph()
    glyph.numberOfContours = -1
    glyph.components = []
    for part in parts:
        component = GlyphComponent()
        component.glyphName = part.glyph
        component.x, component.y = otRound(part.x), otRound(part.y)
        # 0x4 rounds offsets to the pixel grid, which every catalog font already asks for.
        component.flags = 0x4 | (USE_MY_METRICS if part.use_metrics else 0)
        glyph.components.append(component)
    return glyph


def _subtables(font: TTFont, tag: str) -> Iterator:
    table = font[tag].table if tag in font else None
    for lookup in table.LookupList.Lookup if table and table.LookupList else ():
        for subtable in lookup.SubTable:
            yield getattr(subtable, "ExtSubTable", subtable)


def _unique(items: Iterator) -> Iterator:
    # Fonts share identical records between glyphs, and editing a shared record twice would move it twice.
    seen: dict[int, object] = {}
    for item in items:
        key = item[1] if isinstance(item, tuple) else item
        if key is not None and id(key) not in seen:
            seen[id(key)] = key
            yield item


def _anchors(font: TTFont) -> Iterator[tuple[str, otTables.Anchor]]:
    return _unique(_every_anchor(font))


def _every_anchor(font: TTFont) -> Iterator[tuple[str, otTables.Anchor]]:
    for table in _subtables(font, "GPOS"):
        if isinstance(table, otTables.CursivePos):
            for name, record in zip(table.Coverage.glyphs, table.EntryExitRecord):
                yield name, record.EntryAnchor
                yield name, record.ExitAnchor
        elif isinstance(table, otTables.MarkBasePos):
            yield from zip(table.MarkCoverage.glyphs, (r.MarkAnchor for r in table.MarkArray.MarkRecord))
            for name, record in zip(table.BaseCoverage.glyphs, table.BaseArray.BaseRecord):
                yield from ((name, anchor) for anchor in record.BaseAnchor)
        elif isinstance(table, otTables.MarkMarkPos):
            yield from zip(table.Mark1Coverage.glyphs, (r.MarkAnchor for r in table.Mark1Array.MarkRecord))
            for name, record in zip(table.Mark2Coverage.glyphs, table.Mark2Array.Mark2Record):
                yield from ((name, anchor) for anchor in record.Mark2Anchor)
        elif isinstance(table, otTables.MarkLigPos):
            yield from zip(table.MarkCoverage.glyphs, (r.MarkAnchor for r in table.MarkArray.MarkRecord))
            for name, ligature in zip(table.LigatureCoverage.glyphs, table.LigatureArray.LigatureAttach):
                for record in ligature.ComponentRecord:
                    yield from ((name, anchor) for anchor in record.LigatureAnchor)


def _carets(font: TTFont) -> Iterator[tuple[str, otTables.CaretValue]]:
    carets = getattr(font["GDEF"].table, "LigCaretList", None) if "GDEF" in font else None
    if carets and carets.Coverage:
        for name, glyph in zip(carets.Coverage.glyphs, carets.LigGlyph):
            for caret in glyph.CaretValue:
                if caret.Format != 2:
                    yield name, caret


def _adjustments(font: TTFont) -> Iterator:
    return _unique(_every_adjustment(font))


def _every_adjustment(font: TTFont) -> Iterator:
    for table in _subtables(font, "GPOS"):
        if isinstance(table, otTables.SinglePos):
            yield from table.Value if isinstance(table.Value, list) else [table.Value]
        elif isinstance(table, otTables.PairPos) and table.Format == 1:
            for pairs in table.PairSet:
                for record in pairs.PairValueRecord:
                    yield record.Value1
                    yield record.Value2
        elif isinstance(table, otTables.PairPos):
            for first in table.Class1Record:
                for record in first.Class2Record:
                    yield record.Value1
                    yield record.Value2
