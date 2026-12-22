"""Builds, checks, and packs the exported font. The same base and recipe always produce the same bytes."""

import io
import threading
import zipfile
from dataclasses import dataclass
from functools import lru_cache

from fontTools.ttLib import TTFont

from fontripper.bases import Base
from fontripper.checks.bakery import check_with_fontbakery
from fontripper.checks.findings import Finding, Severity
from fontripper.checks.outlines import SOURCE, check_outlines
from fontripper.export.fontlog import fontlog
from fontripper.export.naming import fit_windows_metrics, postscript_name, rename
from fontripper.geometry.build import base_at_axes, clean_base, edited_font
from fontripper.geometry.recipe import Recipe
from fontripper.licensing.gate import open_truetype
from fontripper.licensing.reserved_names import check_export_name

ZIP_EPOCH = (1980, 1, 1, 0, 0, 0)


class ChecksFailed(ValueError):
    pass


@dataclass(frozen=True)
class Package:
    filename: str
    ttf: bytes
    archive: bytes
    notes: tuple[str, ...]


def _save(font: TTFont, flavor: str | None = None) -> bytes:
    buffer = io.BytesIO()
    font.flavor = flavor
    font.save(buffer)
    return buffer.getvalue()


def build_package(base: Base, recipe: Recipe) -> Package:
    """Raises NameBlocked before doing any font work. Use `export` for fonts that leave the app."""
    out = recipe.output
    check_export_name(
        out.family, out.style, reserved=base.reserved_font_names, protected=[base.family, *base.trademarks]
    )
    was_variable = "fvar" in open_truetype(base.data)
    font, notes = edited_font(base, recipe)
    metric_changes = fit_windows_metrics(font)
    rename(font, base, recipe)

    stem = postscript_name(out.family, out.style)
    ttf = _save(font)
    files = {
        f"{stem}.ttf": ttf,
        f"{stem}.woff2": _save(TTFont(io.BytesIO(ttf), recalcTimestamp=False), "woff2"),
        base.license_file: base.license_text,
        "FONTLOG.txt": fontlog(base, recipe, notes + metric_changes, was_variable=was_variable).encode("utf-8"),
        "recipe.json": recipe.to_json().encode("utf-8"),
    }
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        for name, data in files.items():
            info = zipfile.ZipInfo(name, ZIP_EPOCH)
            info.compress_type = zipfile.ZIP_DEFLATED
            # Zip entries otherwise record the operating system that wrote them.
            info.create_system = 3
            info.external_attr = 0o644 << 16
            archive.writestr(info, data)
    return Package(f"{stem}.zip", ttf, buffer.getvalue(), tuple(notes))


def check_package(base: Base, recipe: Recipe, package: Package) -> list[Finding]:
    findings = check_outlines(
        TTFont(io.BytesIO(package.ttf)),
        TTFont(io.BytesIO(clean_base(base, recipe))),
    )
    findings += [Finding(Severity.WARNING, "Edits held back", note, SOURCE) for note in package.notes]
    findings += check_with_fontbakery(package.ttf, package.filename.replace(".zip", ".ttf"), base_at_axes(base, recipe))
    return sorted(findings, key=lambda f: f.severity is not Severity.ERROR)


_checking = threading.Lock()


# The interface checks a font and then exports it, and the second step should not repeat the first.
@lru_cache(maxsize=4)
def _checked(base: "_Hashable", recipe: str) -> tuple[Package, list[Finding]]:
    parsed = Recipe.model_validate_json(recipe)
    package = build_package(base.base, parsed)
    return package, check_package(base.base, parsed, package)


class _Hashable:
    """Lets a base font be a cache key. Its license record counts, because it ends up in the package."""

    def __init__(self, base: Base):
        self.base = base
        self._key = (base.id, base.sha256, base.license, base.license_text, tuple(base.reserved_font_names))

    def __hash__(self) -> int:
        return hash(self._key)

    def __eq__(self, other: object) -> bool:
        return isinstance(other, _Hashable) and self._key == other._key


def checked_package(base: Base, recipe: Recipe) -> tuple[Package, list[Finding]]:
    # One at a time, because each run already uses two processes and a repeated click would double the work.
    with _checking:
        return _checked(_Hashable(base), recipe.model_dump_json())


def export(base: Base, recipe: Recipe) -> Package:
    package, findings = checked_package(base, recipe)
    errors = [f.title for f in findings if f.severity is Severity.ERROR]
    if errors:
        raise ChecksFailed(f"This font can't be exported until these problems are fixed: {', '.join(errors)}.")
    return package
