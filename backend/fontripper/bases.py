"""An approved base font together with the license terms that follow it into the export."""

from dataclasses import dataclass
from pathlib import Path

from fontripper.catalog import store as catalog
from fontripper.licensing.gate import Approval, Basis, FontRejected, open_truetype
from fontripper.licensing.notices import (
    COPYRIGHT,
    LICENSE,
    LICENSE_URL,
    TRADEMARK,
    License,
    license_of_file,
    name_records,
    reserved_font_names,
    trademark_names,
)

LICENSE_TEXTS = Path(__file__).parent / "licensing" / "texts"


@dataclass(frozen=True)
class Base:
    id: str
    family: str
    sha256: str
    data: bytes
    license: License
    license_file: str
    license_text: bytes
    copyright: list[str]
    reserved_font_names: list[str]
    trademarks: list[str]
    basis: Basis
    source_url: str | None = None


def from_catalog(font_id: str) -> Base:
    entry = catalog.entries()[font_id]
    return Base(
        id=font_id,
        family=entry["family"],
        sha256=entry["sha256"],
        data=catalog.font_bytes(font_id),
        license=License(entry["license"]),
        license_file=entry["license_file"],
        license_text=catalog.license_bytes(font_id),
        copyright=[entry["copyright"]],
        reserved_font_names=entry["reserved_font_names"],
        trademarks=entry["trademarks"],
        basis=Basis.CATALOG,
        source_url=entry["source_url"],
    )


def _license_text(approval: Approval, copyright: list[str], notices: list[str], supplied: str | None) -> str:
    if approval.license is not License.OTHER:
        if supplied and license_of_file(supplied) is not approval.license:
            raise FontRejected(
                "license_file_mismatch",
                f"The font declares {approval.license}, but the license file you added is not that license.",
            )
        text = supplied or (LICENSE_TEXTS / f"{approval.license}.txt").read_text("utf-8")
        missing = [c for c in copyright if c not in text]
        return "\n".join(missing) + "\n\n" + text if missing else text
    parts = ["Notices from the base font:", *(notices or ["The base font contains no license notices."])]
    if supplied:
        parts += ["License supplied with the base font:", supplied]
    return "\n\n".join(parts) + "\n"


def from_upload(data: bytes, approval: Approval, supplied_license: str | None = None) -> Base:
    font = open_truetype(data)
    family = font["name"].getBestFamilyName() or "Unnamed font"
    copyright = name_records(font, COPYRIGHT)
    notices = [n for name_id in (COPYRIGHT, TRADEMARK, LICENSE, LICENSE_URL) for n in name_records(font, name_id)]
    reserved = reserved_font_names(*copyright, *name_records(font, LICENSE), supplied_license or "")
    # Name tables often omit the reservation that the project's OFL.txt makes, as Bitter's does.
    for entry in catalog.entries().values():
        if entry["family"].casefold() == family.casefold():
            reserved = list(dict.fromkeys(reserved + entry["reserved_font_names"]))
    return Base(
        id=f"upload-{approval.sha256[:16]}",
        family=family,
        sha256=approval.sha256,
        data=data,
        license=approval.license,
        license_file="OFL.txt" if approval.license is License.OFL else "LICENSE.txt",
        license_text=_license_text(approval, copyright, notices, supplied_license).encode("utf-8"),
        copyright=copyright,
        reserved_font_names=reserved,
        trademarks=trademark_names(*name_records(font, TRADEMARK)),
        basis=approval.basis,
    )
