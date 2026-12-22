import io

import pytest
from fontTools.ttLib import TTFont

from fontripper.catalog import store
from fontripper.licensing.notices import declared_license, license_of_file


def test_catalog_covers_the_required_styles():
    entries = store.entries().values()
    assert 8 <= len(entries) <= 12
    assert {e["style_class"] for e in entries} == {"sans", "serif", "slab", "mono", "rounded"}
    assert "roboto-flex" in store.entries()


@pytest.mark.parametrize("font_id", store.entries())
def test_entry_matches_its_files(font_id):
    entry = store.entries()[font_id]
    font = TTFont(io.BytesIO(store.font_bytes(font_id)))
    assert declared_license(font) == entry["license"] == license_of_file(store.license_bytes(font_id).decode())
    assert [a.axisTag for a in font["fvar"].axes] == [a["tag"] for a in entry["axes"]]
    assert entry["source_url"].startswith("https://github.com/")
    assert entry["measurements"]["has_serifs"] == (entry["style_class"] in ("serif", "slab"))


def test_tampered_font_file_is_refused(monkeypatch):
    entry = store.entries()["fredoka"] | {"sha256": "0" * 64}
    monkeypatch.setattr(store, "entries", lambda: {"fredoka": entry})
    with pytest.raises(store.CatalogIntegrityError):
        store.font_bytes.__wrapped__("fredoka")
