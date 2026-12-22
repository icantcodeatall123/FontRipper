"""Outline edits for properties that the base font has no variable axis for."""

import math
import unicodedata
from collections.abc import Callable
from dataclasses import dataclass
from statistics import median

import numpy as np
import pathops
from fontTools.misc.roundTools import otRound

from fontripper.geometry.offset import edge_shifts, outward, restore_smoothness, smooth_points
from fontripper.geometry.outlines import Contour, Outlines, Shape, following, from_path, rounded, to_path
from fontripper.geometry.recipe import Contrast, OutlineStep, Round, Slant, Tracking, Weight, Width, XHeight
from fontripper.geometry.rounding import round_corners
from fontripper.measure import primitives

REPLACED_BY_AXES = {
    "weight": {"wght"},
    "width": {"wdth"},
    "contrast": {"YOPQ"},
    "x_height": {"YTLC"},
    "slant": {"slnt"},
    "round": set(),
    "tracking": set(),
}
"""Real axes were drawn by the font's designers, so an edit is only offered when the font has none of these."""

STRENGTHS = (1.0, 0.75, 0.5, 0.25, 0.0)
"""Tried in order, for glyphs whose counters or parts would not survive the full change."""
MENDS = (0.0, 0.0015, 0.003)
"""Growth in ems that is tried first. Letters such as k join their arms at a single point, and one or two units
of growth keep that join closed without a visible change in weight."""
MAX_CLEANUPS = 4
SMALL_GLYPH = 0.75
"""Glyphs with strokes thinner than this share of a letter's, such as superscripts, change in proportion.
Letters all stay above it, so they get exactly the same change and keep matching stems."""
OUTER_EDGE = 0.9
"""Vertical part of the outward direction above which an edge counts as the top or bottom of a stroke."""
NOT_LOWERCASE = {"smcp", "c2sc", "pcap", "c2pc", "sups", "subs", "sinf", "ordn", "frac", "numr", "dnom"}
"""Features whose results are not lowercase letters even when they replace one."""


class CannotEdit(ValueError):
    pass


def available_edits(axis_tags: set[str]) -> list[str]:
    return [op for op, tags in REPLACED_BY_AXES.items() if not tags & axis_tags]


@dataclass(frozen=True)
class Proportions:
    x_height: float
    cap_height: float
    ascender: float
    descender: float
    stem: float
    bar: float

    @classmethod
    def of(cls, outlines: Outlines) -> "Proportions":
        try:
            glyph = {c: outlines.flattened(outlines.cmap[ord(c)]) for c in "Hxdp"}
            cap = glyph["H"].bounds[3]
            upright = glyph["H"].upright(primitives.slant(glyph["H"], cap))
            stem, bar = primitives.stem_width(upright, cap), primitives.bar_thickness(upright, 0.5)
            found = cls(
                x_height=glyph["x"].bounds[3],
                cap_height=cap,
                ascender=glyph["d"].bounds[3],
                descender=glyph["p"].bounds[1],
                stem=stem,
                bar=bar,
            )
        except (KeyError, IndexError, ValueError, TypeError, ZeroDivisionError) as error:
            raise CannotEdit(
                "This edit needs the letters H, x, d, and p to measure stroke thickness, "
                "and the base font lacks them or draws them in an unusual way."
            ) from error
        if stem is None or bar is None:
            raise CannotEdit("This edit needs the stroke thickness of the letter H, which could not be measured.")
        return found


def apply_steps(outlines: Outlines, steps: tuple[OutlineStep, ...]) -> None:
    # The box for missing characters is a symbol, not part of the design, and often has hairline joins.
    box, box_width = outlines.shapes[".notdef"], outlines.advances[".notdef"]
    if box.contours:
        outlines.shapes[".notdef"] = Shape()
    for step in steps:
        _EDITS[step.op](outlines, step)
    if box.contours:
        outlines.shapes[".notdef"], outlines.advances[".notdef"] = box, box_width
    # Edited accents can reach the letter below them. Slant and tracking move points by fractions of a unit,
    # which changes what rounding does to a glyph.
    outlines.merge_touching_parts()
    smallest = _smallest_part(outlines)
    for name, shape in outlines.simple():
        if name == ".notdef":
            continue
        original = _signature(shape.contours, smallest)
        settled = _mended(outlines, shape.contours, original, smallest)
        # Parts that touch are better joined than left crossing. The checks report them.
        shape.contours = settled or _settled(shape.contours, None, smallest) or shape.contours


def _smallest_part(outlines: Outlines) -> float:
    """Slivers under this area are invisible and come and go with rounding."""
    return (outlines.units_per_em / 200) ** 2


def _signature(contours: list[Contour], smallest: float) -> tuple[int, int]:
    areas = [c.area for c in contours if abs(c.area) > smallest]
    return sum(a > 0 for a in areas), sum(a < 0 for a in areas)


def _settled(contours: list[Contour], original: tuple[int, int] | None, smallest: float) -> list[Contour] | None:
    """The contours without any crossings, or None if the edit closed a counter or broke or joined parts.

    Without an `original` to compare with, any result is accepted.
    """
    # The saved font has whole-number coordinates. Rounding can cut through a join that is barely there, and
    # rounding the points where lines used to cross can make them cross again nearby.
    for _ in range(MAX_CLEANUPS):
        saved = rounded(contours)
        # Skia can misread a join that is one unit wide, but seldom in both drawing directions.
        for drawn in (saved, [c.reversed() for c in saved]):
            try:
                clean = from_path(pathops.simplify(to_path(drawn), clockwise=True))
            except pathops.PathOpsError:
                continue
            if original is None or _signature(clean, smallest) == original:
                break
        else:
            return None
        crossing = abs(sum(c.area for c in saved) - sum(c.area for c in clean)) > smallest / 20
        if not crossing and len(clean) == len(contours):
            break
        contours = [c for c in clean if abs(c.area) > smallest]
    return contours


def _mended(
    outlines: Outlines, contours: list[Contour], original: tuple[int, int], smallest: float
) -> list[Contour] | None:
    for mend in MENDS:
        growth = mend * outlines.units_per_em
        grown = [Contour(c.points + edge_shifts(c, growth, growth), c.on_curve) for c in contours] if mend else contours
        if (settled := _settled(grown, original, smallest)) is not None:
            return settled
    return None


def _edit_shapes(outlines: Outlines, edit: Callable[[str, list[Contour], float], list[Contour]], label: str) -> None:
    """Runs an edit on every glyph, at reduced strength where the full edit would damage it."""
    smallest = _smallest_part(outlines)
    reduced = []
    for name, shape in outlines.simple():
        original = _signature(shape.contours, smallest)
        for strength in STRENGTHS:
            edited = edit(name, shape.contours, strength)
            settled = _mended(outlines, edited, original, smallest) if strength else edited
            if settled is not None:
                shape.contours = settled
                break
        if strength < 1:
            reduced.append(name)
    if reduced:
        listed = ", ".join(reduced[:8]) + (f", and {len(reduced) - 8} more" if len(reduced) > 8 else "")
        outlines.notes.append(f"{label}: applied less strongly to keep these glyphs intact: {listed}.")


def _stroke_scale(outlines: Outlines) -> dict[str, float]:
    """How much of a stroke change each glyph gets."""

    def thickness(contours: list[Contour]) -> float:
        outline = sum(np.hypot(*(following(c.polygon) - c.polygon).T).sum() for c in contours)
        return 2 * sum(c.area for c in contours) / max(outline, 1e-9)

    letters = [outlines.contours(outlines.cmap[ord(c)]) for c in "HOnox" if ord(c) in outlines.cmap]
    typical = median(thickness(c) for c in letters)
    ratios = {name: thickness(shape.contours) / typical for name, shape in outlines.simple()}
    return {name: max(ratio, 0.05) if ratio < SMALL_GLYPH else 1.0 for name, ratio in ratios.items()}


def _is_text(outlines: Outlines) -> set[str]:
    encoded = {name for code, name in outlines.cmap.items() if unicodedata.category(chr(code))[0] in "LN"}
    return {name for name in outlines.order if name in encoded or name.split(".")[0] in encoded}


def _keep_heights(
    before: list[Contour], after: list[Contour], growth: float, zones: Proportions, is_text: bool
) -> None:
    """Moves the tops and bottoms of letters back to where they were after their edges moved by `growth`."""
    slack = zones.cap_height * 0.03
    pins: dict[float, float] = {}
    for old in before:
        y, up = old.points[:, 1], outward(old)[:, 1]
        for top in (zones.x_height, zones.cap_height, zones.ascender):
            pins |= {v: 1 for v in y[(up > OUTER_EDGE) & (np.abs(y - top) < slack)]}
        for bottom in (0, zones.descender):
            pins |= {v: -1 for v in y[(up < -OUTER_EDGE) & (np.abs(y - bottom) < slack)]}
    heights = np.concatenate([c.points[:, 1] for c in before])
    if is_text:
        pins |= {heights.min(): -1, heights.max(): 1}
    elif abs(heights.max()) < slack:
        # Cedillas and similar marks hang from the baseline and would come loose from their letter.
        pins[heights.max()] = 1
    if not pins:
        return
    old_y = np.array(sorted(pins))
    new_y = old_y + growth * np.array([pins[v] for v in old_y])
    # Overshoots put several pins close together. Dropping any that would swap places keeps the mapping in order.
    ordered = np.concatenate([[True], np.diff(np.maximum.accumulate(new_y)) > 0])
    old_y, new_y = old_y[ordered], new_y[ordered]
    for contour in after:
        y = contour.points[:, 1]
        contour.points[:, 1] = y + np.interp(y, new_y, old_y - new_y)


def _change_strokes(outlines: Outlines, *, scale: float, grow: Callable[[float], tuple[float, float]], label: str):
    """Scales widths, then moves edges by the amounts that `grow` returns for a glyph's stroke scale."""
    zones = Proportions.of(outlines)
    strokes, text = _stroke_scale(outlines), _is_text(outlines)
    side = 0.0 if outlines.fixed_pitch else grow(1.0)[0]

    def edit(name: str, contours: list[Contour], strength: float) -> list[Contour]:
        dx, dy = (strength * v for v in grow(strokes[name]))
        scaled = [Contour(c.points * (scale, 1), c.on_curve) for c in contours]
        result = []
        for contour in scaled:
            smooth = smooth_points(contour)
            moved = Contour(contour.points + edge_shifts(contour, dx, dy) + (side, 0), contour.on_curve)
            result.append((moved, smooth))
        if dy:
            _keep_heights(scaled, [c for c, _ in result], dy, zones, name in text)
        for contour, smooth in result:
            restore_smoothness(contour, smooth)
        return [c for c, _ in result]

    _edit_shapes(outlines, edit, label)
    for _, shape in outlines.composite():
        for part in shape.parts:
            part.x *= scale
    outlines.scale_advances(scale, 2 * side)
    outlines.move_anchors(lambda _, x, y: (x * scale + side, y))
    if scale != 1:
        outlines.scale_kerning(scale)


def _bar_growth(zones: Proportions, percent: float) -> float:
    """How far to move each edge of a crossbar so that it ends up `percent` thicker.

    Keeping letter heights fixed squeezes everything between top and bottom, bars included, so this solves
    (bar + 2 * growth) * (1 - 2 * growth / cap_height) = wanted thickness.
    """
    cap, rest = zones.cap_height, zones.cap_height - zones.bar
    return (rest - math.sqrt(max(rest**2 - 4 * cap * zones.bar * percent / 100, 0))) / 4


def change_weight(outlines: Outlines, step: Weight) -> None:
    zones = Proportions.of(outlines)
    dx, dy = zones.stem * step.percent / 200, _bar_growth(zones, step.percent)
    _change_strokes(outlines, scale=1, grow=lambda k: (dx * k, dy * k), label="Weight")


def change_width(outlines: Outlines, step: Width) -> None:
    scale = step.percent / 100
    # Scaling makes stems thinner or thicker by this much on each side, and moving the edges undoes it.
    lost = Proportions.of(outlines).stem * (1 - scale) / 2
    _change_strokes(outlines, scale=scale, grow=lambda k: (lost * k, 0.0), label="Width")


def change_contrast(outlines: Outlines, step: Contrast) -> None:
    dy = _bar_growth(Proportions.of(outlines), -step.percent)
    _change_strokes(outlines, scale=1, grow=lambda k: (0.0, dy * k), label="Contrast")


def _lowercase(outlines: Outlines) -> set[str]:
    """Lowercase letters, including alternates that only layout features or glyph names connect to them."""
    found = {name for code, name in outlines.cmap.items() if unicodedata.category(chr(code)) == "Ll"}
    encoded = set(outlines.cmap.values())
    replacements = _replacements(outlines)
    while True:
        added = {new for old, new in replacements if new not in encoded and all(name in found for name in old)}
        added |= {n for n in outlines.order if n not in encoded and "." in n[1:] and n.split(".")[0] in found}
        added -= {n for n in added if set(n.split(".")[1:]) & NOT_LOWERCASE}
        if added <= found:
            return found
        found |= added


def _replacements(outlines: Outlines) -> list[tuple[tuple[str, ...], str]]:
    if "GSUB" not in outlines.font or not outlines.font["GSUB"].table.LookupList:
        return []
    table = outlines.font["GSUB"].table
    skipped = {
        index
        for record in table.FeatureList.FeatureRecord
        if record.FeatureTag in NOT_LOWERCASE
        for index in record.Feature.LookupListIndex
    }
    pairs = []
    for index, lookup in enumerate(table.LookupList.Lookup):
        if index in skipped:
            continue
        for subtable in lookup.SubTable:
            subtable = getattr(subtable, "ExtSubTable", subtable)
            if subtable.LookupType == 1:
                pairs += [((old,), new) for old, new in subtable.mapping.items()]
            elif subtable.LookupType == 3:
                pairs += [((old,), new) for old, options in subtable.alternates.items() for new in options]
            elif subtable.LookupType == 4:
                for first, ligatures in subtable.ligatures.items():
                    pairs += [((first, *lig.Component), lig.LigGlyph) for lig in ligatures]
    return pairs


def change_x_height(outlines: Outlines, step: XHeight) -> None:
    zones = Proportions.of(outlines)
    x_height, ascender = zones.x_height, max(zones.ascender, zones.x_height * 1.15)
    raised = x_height * step.percent / 100 - x_height
    lowercase = _lowercase(outlines)
    # Strokes along the baseline and the x-height move as a whole, so only the space between them stretches.
    rigid = min(zones.bar * 1.15, x_height * 0.3)
    overshoot = x_height * 0.04

    def lift(y: float) -> float:
        """How far a height moves. Ascenders keep theirs."""
        return float(np.interp(y, [0, x_height, ascender], [0, raised, 0]))

    def body_top(contours: list[Contour]) -> float:
        tops = [c.points[:, 1].max() for c in contours if c.points[:, 1].min() < x_height * 0.95]
        return max(tops, default=0.0)

    def edit(name: str, contours: list[Contour], strength: float) -> list[Contour]:
        if name not in lowercase:
            return contours
        top = body_top(contours)
        old = [0, rigid, x_height - rigid, x_height + overshoot]
        moves = [0, 0, raised, raised]
        if top > x_height + overshoot + rigid:
            old += [max(top - rigid, x_height + overshoot + 1), top]
            moves += [lift(top), lift(top)]
        stretch = (x_height + strength * raised - 2 * rigid) / (x_height - 2 * rigid)
        restored = zones.bar * (1 - stretch) / 2
        result = []
        for contour in contours:
            y = contour.points[:, 1]
            if y.min() >= x_height * 0.95:
                # Dots and accents drawn into the letter ride on top of it without changing shape.
                result.append(Contour(contour.points + (0, strength * lift(top)), contour.on_curve))
                continue
            smooth = smooth_points(contour)
            inside = (y > rigid) & (y < x_height - rigid)
            points = contour.points + inside[:, None] * edge_shifts(contour, 0, restored)
            points[:, 1] += strength * np.interp(y, old, moves)
            moved = Contour(points, contour.on_curve)
            restore_smoothness(moved, smooth)
            result.append(moved)
        return result

    # Composites are read before their parts change, because accents follow the original height of the letter.
    accents = []
    for name, shape in outlines.composite():
        if name in lowercase:
            top = body_top(outlines.contours(name))
            for part in shape.parts:
                bounds = outlines.bounds(part.glyph)
                if bounds and part.glyph not in lowercase and bounds[1] + part.y >= x_height * 0.95:
                    accents.append((part, lift(top)))
    _edit_shapes(outlines, edit, "x-height")
    for part, amount in accents:
        part.y += amount
    outlines.move_anchors(lambda name, x, y: (x, y + lift(y)) if name in lowercase else (x, y))
    os2 = outlines.font["OS/2"]
    if getattr(os2, "sxHeight", 0):
        os2.sxHeight = otRound(os2.sxHeight * step.percent / 100)


def change_slant(outlines: Outlines, step: Slant) -> None:
    lean = math.tan(math.radians(-step.degrees))
    # Leaning around the middle of lowercase letters keeps them centered in their space.
    pivot = Proportions.of(outlines).x_height / 2
    for _, shape in outlines.simple():
        for contour in shape.contours:
            contour.points[:, 0] += (contour.points[:, 1] - pivot) * lean
    for _, shape in outlines.composite():
        for part in shape.parts:
            part.x += part.y * lean
    outlines.move_anchors(lambda _, x, y: (x + (y - pivot) * lean, y))
    post, hhea = outlines.font["post"], outlines.font["hhea"]
    post.italicAngle += step.degrees
    if post.italicAngle:
        hhea.caretSlopeRise = 1000
        hhea.caretSlopeRun = otRound(1000 * math.tan(math.radians(-post.italicAngle)))
    else:
        hhea.caretSlopeRise, hhea.caretSlopeRun = 1, 0


def round_outlines(outlines: Outlines, step: Round) -> None:
    stem = Proportions.of(outlines).stem

    def edit(_: str, contours: list[Contour], strength: float) -> list[Contour]:
        corners, terminals = strength * step.corners / 100, strength * step.terminals / 100
        return [round_corners(c, stem=stem, corners=corners, terminals=terminals) for c in contours]

    _edit_shapes(outlines, edit, "Rounding")


def change_tracking(outlines: Outlines, step: Tracking) -> None:
    extra = step.amount / 1000 * outlines.units_per_em
    for _, shape in outlines.simple():
        for contour in shape.contours:
            contour.points[:, 0] += extra / 2
    outlines.scale_advances(1, extra)
    outlines.move_anchors(lambda _, x, y: (x + extra / 2, y))


_EDITS: dict[str, Callable] = {
    "weight": change_weight,
    "width": change_width,
    "contrast": change_contrast,
    "x_height": change_x_height,
    "slant": change_slant,
    "round": round_outlines,
    "tracking": change_tracking,
}
