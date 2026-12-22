import math

from fontTools.ttLib import TTFont
from fontTools.varLib import instancer


class InvalidLocation(ValueError):
    pass


def instantiate(font: TTFont, location: dict[str, float]) -> TTFont:
    """Return a static font at the location. Axes that are not listed stay at their defaults."""
    axes = {a.axisTag: a for a in font["fvar"].axes} if "fvar" in font else {}
    for tag, value in location.items():
        if tag not in axes:
            raise InvalidLocation(f'The base font has no "{tag}" axis.')
        low, high = axes[tag].minValue, axes[tag].maxValue
        # The instancer clamps silently, which would make the saved recipe disagree with the output.
        if not math.isfinite(value) or not low <= value <= high:
            raise InvalidLocation(f'"{tag}" must be between {low:g} and {high:g}.')
    if not axes:
        return font
    full = {tag: location.get(tag, axis.defaultValue) for tag, axis in axes.items()}
    return instancer.instantiateVariableFont(font, full)
