"""Style measurements taken from a font's own outlines, normalized by cap height."""

import math
import string
from dataclasses import asdict, dataclass
from statistics import mean

from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

from fontripper.measure import primitives
from fontripper.measure.shapes import FlattenPen, OutlineGlyph


class CannotMeasure(ValueError):
    pass


@dataclass(frozen=True)
class StyleMeasurements:
    x_height_ratio: float
    ascender_ratio: float
    descender_ratio: float
    vertical_stem: float
    horizontal_stem: float
    contrast: float
    average_width: float
    slant_degrees: float
    spacing: float
    corner_roundness: float
    has_serifs: bool

    def to_dict(self) -> dict[str, float | bool]:
        return {k: v if isinstance(v, bool) else round(v, 4) for k, v in asdict(self).items()}


def _required[T](value: T | None) -> T:
    if value is None:
        raise CannotMeasure("A basic Latin letter has an unexpected shape.")
    return value


class FontMeasurer:
    def __init__(self, font: TTFont, location: dict[str, float] | None = None):
        self._glyphs = font.getGlyphSet(location=location or None)
        self._cmap = font.getBestCmap()
        # Rounded designs let stems overshoot y=0. An image only shows where the stems end,
        # so the baseline is the foot of the H rather than the font's origin.
        self._baseline = 0.0
        self._baseline = self.letter("H").bounds[1]
        self.cap = self.letter("H").bounds[3]
        self.slant = _required(primitives.slant(self.letter("H"), self.cap))

    def letter(self, char: str) -> OutlineGlyph:
        pen = FlattenPen(self._glyphs)
        self._glyphs[self._cmap[ord(char)]].draw(pen)
        if not pen.contours:
            raise CannotMeasure(f'The letter "{char}" is empty.')
        return OutlineGlyph(pen.contours).map(lambda x, y: (x, y - self._baseline))

    def upright(self, char: str) -> OutlineGlyph:
        return self.letter(char).upright(self.slant)

    def ink_width(self, char: str) -> float:
        # Fitting axes measures the whole alphabet hundreds of times, and exact bounds are much quicker than flattening.
        pen = BoundsPen(self._glyphs)
        shear = (1, 0, -math.tan(math.radians(self.slant)), 1, 0, 0)
        self._glyphs[self._cmap[ord(char)]].draw(TransformPen(pen, shear))
        if pen.bounds is None:
            raise CannotMeasure(f'The letter "{char}" is empty.')
        x0, _, x1, _ = pen.bounds
        return x1 - x0

    def measure(self) -> StyleMeasurements:
        cap, h = self.cap, self.upright("H")
        n_gap = self._glyphs[self._cmap[ord("n")]].width - self.ink_width("n")
        return StyleMeasurements(
            x_height_ratio=self.letter("x").bounds[3] / cap,
            ascender_ratio=self.letter("d").bounds[3] / cap,
            descender_ratio=-self.letter("p").bounds[1] / cap,
            vertical_stem=_required(primitives.stem_width(h, cap)) / cap,
            horizontal_stem=_required(primitives.bar_thickness(h, 0.5)) / cap,
            contrast=_required(primitives.stroke_contrast(self.upright("o"))),
            average_width=mean(self.ink_width(c) for c in string.ascii_letters) / cap,
            slant_degrees=self.slant,
            spacing=n_gap / cap,
            corner_roundness=_required(primitives.corner_roundness(h, cap)),
            has_serifs=_required(primitives.has_serif(h, cap)),
        )


def measure_font(font: TTFont, location: dict[str, float] | None = None) -> StyleMeasurements:
    return FontMeasurer(font, location).measure()
