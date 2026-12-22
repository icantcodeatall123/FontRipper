from dataclasses import dataclass
from enum import StrEnum


class Severity(StrEnum):
    ERROR = "error"
    """Blocks the export."""
    WARNING = "warning"


@dataclass(frozen=True)
class Finding:
    severity: Severity
    title: str
    detail: str
    source: str
    in_base: bool = False
    """The unmodified base font has the same problem."""


def listed(names: list[str], shown: int = 10) -> str:
    extra = len(names) - shown
    return ", ".join(names[:shown]) + (f", and {extra} more" if extra > 0 else "")
