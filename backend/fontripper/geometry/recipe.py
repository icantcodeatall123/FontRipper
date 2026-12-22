"""The ordered, non-destructive list of edits that turns a base font into the output."""

import hashlib
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field, model_validator


class _Model(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, allow_inf_nan=False)


class BaseRef(_Model):
    id: str
    sha256: str = Field(pattern=r"^[0-9a-f]{64}$")


class SetAxes(_Model):
    op: Literal["set_axes"] = "set_axes"
    # Out-of-range numbers, including infinity, get a message that names the axis when the font is instantiated.
    location: dict[str, Annotated[float, Field(allow_inf_nan=True)]]


class Weight(_Model):
    """Percent change in the thickness of vertical and horizontal strokes."""

    op: Literal["weight"] = "weight"
    percent: float = Field(ge=-40, le=60)


class Width(_Model):
    """Letter widths as a percentage of the base font's. Stems keep their thickness."""

    op: Literal["width"] = "width"
    percent: float = Field(ge=75, le=130)


class Contrast(_Model):
    """Percent by which horizontal strokes get thinner. Negative values make them thicker."""

    op: Literal["contrast"] = "contrast"
    percent: float = Field(ge=-60, le=60)


class XHeight(_Model):
    """Height of lowercase letters as a percentage of the base font's. Ascenders stay where they are."""

    op: Literal["x_height"] = "x_height"
    percent: float = Field(ge=85, le=115)


class Slant(_Model):
    """Degrees, with the sign convention of the "slnt" axis: negative leans right."""

    op: Literal["slant"] = "slant"
    degrees: float = Field(ge=-20, le=10)


class Round(_Model):
    """Percent of the roundest possible: 100 makes the end of a main stem a half circle."""

    op: Literal["round"] = "round"
    corners: float = Field(default=0, ge=0, le=100)
    terminals: float = Field(default=0, ge=0, le=100)


class Tracking(_Model):
    """Space added to every letter, in thousandths of an em."""

    op: Literal["tracking"] = "tracking"
    amount: float = Field(ge=-100, le=200)


OutlineStep = Weight | Width | Contrast | XHeight | Slant | Round | Tracking
Step = Annotated[SetAxes | OutlineStep, Field(discriminator="op")]


class OutputName(_Model):
    family: str = Field(max_length=40)
    style: str = Field(default="Regular", max_length=20)
    version: str = Field(default="1.000", pattern=r"^\d{1,3}\.\d{3}$")


class Recipe(_Model):
    schema_version: Literal[1] = 1
    base: BaseRef
    steps: tuple[Step, ...] = Field(default=(), max_length=20)
    output: OutputName

    @model_validator(mode="after")
    def _axes_come_first(self) -> "Recipe":
        # Outlines are edited after the variable font becomes static, when no axes are left to set.
        edited = False
        for step in self.steps:
            if edited and isinstance(step, SetAxes):
                raise ValueError("Axis settings must come before outline edits.")
            edited |= not isinstance(step, SetAxes)
        return self

    @property
    def location(self) -> dict[str, float]:
        merged: dict[str, float] = {}
        for step in self.steps:
            if isinstance(step, SetAxes):
                merged |= step.location
        return merged

    @property
    def outline_steps(self) -> tuple[OutlineStep, ...]:
        return tuple(step for step in self.steps if not isinstance(step, SetAxes))

    def to_json(self) -> str:
        return self.model_dump_json(indent=2) + "\n"

    @property
    def digest(self) -> str:
        return hashlib.sha256(self.model_dump_json().encode()).hexdigest()
