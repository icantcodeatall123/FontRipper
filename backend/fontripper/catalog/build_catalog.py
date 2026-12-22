"""Downloads the pinned base fonts, verifies their licenses, and writes catalog.json.

Run with: uv run python -m fontripper.catalog.build_catalog
"""

import hashlib
import io
import json
import re
import string
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from fontTools.ttLib import TTFont

from fontripper.licensing.notices import (
    COPYRIGHT,
    LICENSE,
    TRADEMARK,
    License,
    declared_license,
    license_of_file,
    name_records,
    reserved_font_names,
    trademark_names,
)
from fontripper.measure.font_metrics import FontMeasurer

HERE = Path(__file__).parent
UPSTREAM_LICENSE_NAMES = ("OFL.txt", "LICENSE.txt", "LICENSE")


class CatalogError(Exception):
    pass


def fetch(url: str) -> bytes:
    with urllib.request.urlopen(url, timeout=60) as response:
        return response.read()


def raw_url(repository: str, commit: str, path: str) -> str:
    slug = repository.removeprefix("https://github.com/")
    return f"https://raw.githubusercontent.com/{slug}/{commit}/{urllib.parse.quote(path)}"


def upstream_license(metadata: str) -> tuple[str, str, str, str]:
    repository = re.search(r'repository_url: "([^"]+)"', metadata)[1]
    commit = re.search(r'commit: "([^"]+)"', metadata)[1]
    for name in UPSTREAM_LICENSE_NAMES:
        url = raw_url(repository, commit, name)
        try:
            return repository, commit, url, fetch(url).decode("utf-8")
        except urllib.error.HTTPError as error:
            if error.code != 404:
                raise
    raise CatalogError(f"no license file in {repository} at {commit}")


def build_entry(source: dict, distribution: dict) -> dict:
    def distributed(name: str) -> str:
        return raw_url(distribution["repository"], distribution["commit"], f"{source['directory']}/{name}")

    data = fetch(distributed(source["file"]))
    font = TTFont(io.BytesIO(data))
    repository, commit, upstream_url, upstream_text = upstream_license(fetch(distributed("METADATA.pb")).decode())

    license_name = "OFL.txt" if source["directory"].startswith("ofl/") else "LICENSE.txt"
    license_bytes = fetch(distributed(license_name))
    license_text = license_bytes.decode("utf-8")

    kinds = {license_of_file(license_text), license_of_file(upstream_text), declared_license(font)}
    if len(kinds) != 1 or kinds == {License.OTHER}:
        raise CatalogError(f"{source['id']}: license sources disagree: {kinds}")

    axes = [
        {
            "tag": a.axisTag,
            "name": font["name"].getDebugName(a.axisNameID),
            "min": a.minValue,
            "default": a.defaultValue,
            "max": a.maxValue,
        }
        for a in font["fvar"].axes
    ]
    # Some fonts default to their lightest master, which would make them look like thin designs when matching.
    location = {a["tag"]: a["default"] for a in axes} | {"wght": 400} | source.get("measure_at", {})

    measurer = FontMeasurer(font, location)

    (HERE / "fonts").mkdir(exist_ok=True)
    (HERE / "fonts" / f"{source['id']}.ttf").write_bytes(data)
    license_path = HERE / "licenses" / source["id"] / license_name
    license_path.parent.mkdir(parents=True, exist_ok=True)
    license_path.write_bytes(license_bytes)

    return {
        "id": source["id"],
        "family": source["family"],
        "style_class": source["style_class"],
        "source_url": repository,
        "source_commit": commit,
        "download_url": distributed(source["file"]),
        "license": kinds.pop(),
        "license_file": license_name,
        "license_verified_at": upstream_url,
        "copyright": name_records(font, COPYRIGHT)[0],
        "reserved_font_names": reserved_font_names(
            license_text, upstream_text, *name_records(font, COPYRIGHT), *name_records(font, LICENSE)
        ),
        "trademarks": trademark_names(*name_records(font, TRADEMARK)),
        "sha256": hashlib.sha256(data).hexdigest(),
        "axes": axes,
        "measured_at": location,
        "measurements": measurer.measure().to_dict(),
        "letter_widths": {c: round(measurer.ink_width(c) / measurer.cap, 4) for c in string.ascii_letters},
    }


def main() -> None:
    sources = json.loads((HERE / "sources.json").read_text("utf-8"))
    with ThreadPoolExecutor(6) as pool:
        entries = list(pool.map(lambda s: build_entry(s, sources["distribution"]), sources["fonts"]))
    (HERE / "catalog.json").write_text(json.dumps(entries, indent=2, ensure_ascii=False) + "\n", "utf-8", newline="\n")
    print(f"Wrote {len(entries)} fonts to catalog.json")


if __name__ == "__main__":
    main()
