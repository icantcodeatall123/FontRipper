import io

from conftest import OFL_TEXT, make_font, make_recipe, unzip
from fontTools.ttLib import TTFont

from fontripper import bases


def upload(client, data, **form):
    files = {"font": ("font.ttf", data)}
    if license_file := form.pop("license_file", None):
        files["license_file"] = ("OFL.txt", license_file.encode())
    return client.post("/api/uploads", files=files, data=form)


def export(client, summary, family="Quillmark"):
    recipe = {"base": {k: summary[k] for k in ("id", "sha256")}, "output": {"family": family}}
    return client.post("/api/export", json=recipe)


def test_rejected_upload_explains_why_and_stores_nothing(client, tmp_path):
    response = upload(client, make_font(licenseDescription="All rights reserved."), license_confirmed="true")
    assert response.status_code == 422
    assert response.json()["detail"]["code"] == "no_permission"
    assert "written permission" in response.json()["detail"]["message"]
    assert list((tmp_path / "uploads").iterdir()) == []


def test_confirmed_ofl_upload_exports_under_the_ofl(client):
    copyright = 'Copyright 2024 Test Foundry, with Reserved Font Name "Testface".'
    data = make_font(copyright=copyright, licenseDescription=OFL_TEXT)
    summary = upload(client, data, license_confirmed="true").json()
    assert summary["reserved_font_names"] == ["Testface"]
    assert export(client, summary, "Testface Two").json()["detail"]["code"] == "reserved_font_name"

    files = unzip(export(client, summary).content)
    ofl = files["OFL.txt"].decode()
    assert copyright in ofl and "SIL OPEN FONT LICENSE Version 1.1" in ofl
    font = TTFont(io.BytesIO(files["Quillmark-Regular.ttf"]))
    assert font["name"].getDebugName(0) == copyright
    assert font["name"].getDebugName(13) == OFL_TEXT
    assert "Converted to a static font" not in files["FONTLOG.txt"].decode()


def test_reserved_name_from_supplied_license_file_is_enforced(client):
    ofl = bases.from_catalog("bitter").license_text.decode()
    data = make_font(licenseDescription=OFL_TEXT)
    summary = upload(client, data, license_confirmed="true", license_file=ofl).json()
    assert summary["reserved_font_names"] == ["Bitter Pro"]


def test_wrong_license_file_is_refused(client):
    data = make_font(licenseDescription=OFL_TEXT)
    response = upload(client, data, license_confirmed="true", license_file="Do whatever you like.")
    assert response.json()["detail"]["code"] == "license_file_mismatch"


def test_attested_upload_keeps_its_notices(client):
    data = make_font(copyright="Copyright 2024 Me", licenseDescription="Private license.")
    summary = upload(client, data, attestation="owner").json()
    files = unzip(export(client, summary).content)
    assert "Copyright 2024 Me" in files["LICENSE.txt"].decode()
    assert "Private license." in files["LICENSE.txt"].decode()


def test_uploaded_catalog_font_resolves_to_the_catalog_entry(client):
    assert upload(client, bases.from_catalog("fredoka").data).json()["id"] == "fredoka"


def test_catalog_export_round_trip(client):
    assert len(client.get("/api/catalog").json()) == 12
    base = bases.from_catalog("fredoka")
    assert client.get("/api/bases/fredoka/license").content == base.license_text
    response = client.post("/api/export", json=make_recipe(base, {"wght": 500}).model_dump(mode="json"))
    assert response.status_code == 200
    assert 'filename="Quillmark-Regular.zip"' in response.headers["content-disposition"]


def test_recipe_for_a_different_base_file_is_refused(client):
    response = export(client, {"id": "fredoka", "sha256": "0" * 64})
    assert response.json()["detail"]["code"] == "base_mismatch"


def test_unknown_base_is_reported(client):
    assert export(client, {"id": "missing", "sha256": "0" * 64}).status_code == 404
