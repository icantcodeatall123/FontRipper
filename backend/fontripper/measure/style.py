"""The aggregate numbers that describe a reference image. This is all that is kept of it."""

from typing import Literal

from pydantic import BaseModel, ConfigDict, Field, field_validator

from fontripper.measure.reference import MEASUREMENTS


class MeasuredValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, allow_inf_nan=False)

    value: bool | float | None
    confidence: float = Field(ge=0, le=1)
    missing: str | None = Field(default=None, max_length=200)


class ReferenceStyle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True)

    normalized_by: Literal["cap_height", "x_height"] | None
    measurements: dict[str, MeasuredValue]

    @field_validator("measurements")
    @classmethod
    def _known_names(cls, value: dict[str, MeasuredValue]) -> dict[str, MeasuredValue]:
        if value.keys() != set(MEASUREMENTS):
            raise ValueError("measurements must list every known measurement exactly once")
        return value
