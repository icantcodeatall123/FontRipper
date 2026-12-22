"""Decides whether an uploaded font may be used as a base. See hard rule 3 in CLAUDE.md."""

import hashlib
import io
from collections.abc import Collection
from dataclasses import dataclass
from enum import StrEnum

from fontTools.ttLib import TTFont

from fontripper.licensing.notices import License, declared_license

TRUETYPE_SIGNATURES = (b"\x00\x01\x00\x00", b"true")
REQUIRED_TABLES = ("name", "head", "hhea", "maxp", "OS/2", "cmap", "hmtx", "glyf", "post")


class Basis(StrEnum):
    CATALOG = "catalog"
    DECLARED_LICENSE = "declared_license"
    ATTESTATION = "attestation"


class Attestation(StrEnum):
    OWNER = "owner"
    WRITTEN_PERMISSION = "written_permission"


class FontRejected(Exception):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code
        self.message = message


@dataclass(frozen=True)
class Approval:
    basis: Basis
    sha256: str
    license: License
    attestation: Attestation | None = None


def open_truetype(data: bytes) -> TTFont:
    if data[:4] not in TRUETYPE_SIGNATURES:
        raise FontRejected(
            "unsupported_format",
            "FontRipper edits TrueType outlines, so it needs an uncompressed .ttf file. "
            "OpenType CFF (.otf), WOFF, WOFF2, and font collections are not supported.",
        )
    try:
        font = TTFont(io.BytesIO(data), recalcTimestamp=False)
        missing = [tag for tag in REQUIRED_TABLES if tag not in font]
        for tag in REQUIRED_TABLES:
            if tag in font:
                font[tag]
    # fontTools raises struct, assertion, index, and its own errors for damaged files.
    except Exception as error:
        raise FontRejected("invalid_font", "This file is damaged or is not a valid font.") from error
    if missing:
        raise FontRejected("invalid_font", f"This font is missing required tables: {', '.join(missing)}.")
    return font


def evaluate(
    data: bytes,
    *,
    catalog_hashes: Collection[str],
    license_confirmed: bool = False,
    attestation: Attestation | None = None,
) -> Approval:
    font = open_truetype(data)
    sha256 = hashlib.sha256(data).hexdigest()
    declared = declared_license(font)

    if sha256 in catalog_hashes:
        return Approval(Basis.CATALOG, sha256, declared or License.OTHER)
    if declared and license_confirmed:
        return Approval(Basis.DECLARED_LICENSE, sha256, declared)
    if attestation:
        return Approval(Basis.ATTESTATION, sha256, declared or License.OTHER, attestation)
    if declared:
        raise FontRejected(
            "license_not_confirmed",
            f"This font declares the {declared} license. Confirm that this license applies to your copy to use it.",
        )
    raise FontRejected(
        "no_permission",
        "This font is not in the open-font catalog, and its metadata does not declare the "
        "SIL Open Font License or Apache License 2.0. You can use it only if you own it or "
        "have written permission to modify it.",
    )
