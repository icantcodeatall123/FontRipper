"""How wide each letter usually is, compared with the average letter of the same font."""

import string
from functools import cache
from statistics import median

from fontripper.catalog import store as catalog

LETTERS = frozenset(string.ascii_letters)


@cache
def typical_widths() -> dict[str, float]:
    entries = catalog.entries().values()
    return {c: median(e["letter_widths"][c] / e["measurements"]["average_width"] for e in entries) for c in LETTERS}
