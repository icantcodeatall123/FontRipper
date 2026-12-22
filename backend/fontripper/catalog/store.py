import hashlib
import json
from functools import cache
from pathlib import Path

HERE = Path(__file__).parent


class CatalogIntegrityError(Exception):
    pass


@cache
def entries() -> dict[str, dict]:
    return {e["id"]: e for e in json.loads((HERE / "catalog.json").read_text("utf-8"))}


@cache
def ids_by_hash() -> dict[str, str]:
    return {e["sha256"]: e["id"] for e in entries().values()}


@cache
def font_bytes(font_id: str) -> bytes:
    data = (HERE / "fonts" / f"{font_id}.ttf").read_bytes()
    # The hash is what ties this file to its verified license.
    if hashlib.sha256(data).hexdigest() != entries()[font_id]["sha256"]:
        raise CatalogIntegrityError(f"{font_id}.ttf does not match its catalog hash")
    return data


def license_bytes(font_id: str) -> bytes:
    return (HERE / "licenses" / font_id / entries()[font_id]["license_file"]).read_bytes()
