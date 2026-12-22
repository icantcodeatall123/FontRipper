import pytest
from conftest import OFL_TEXT, OFL_URL, make_font

from fontripper.catalog import store
from fontripper.licensing.gate import Attestation, Basis, FontRejected, evaluate
from fontripper.licensing.notices import License, reserved_font_names, trademark_names

PROPRIETARY = dict(
    licenseDescription="This font is the property of Test Foundry. Modification is prohibited.",
    licenseInfoURL="https://example.com/eula",
)


def judge(data, **kwargs):
    return evaluate(data, catalog_hashes=store.ids_by_hash(), **kwargs)


def rejection(data, **kwargs) -> str:
    with pytest.raises(FontRejected) as caught:
        judge(data, **kwargs)
    assert caught.value.message
    return caught.value.code


@pytest.mark.parametrize("confirmed", [False, True])
def test_unknown_proprietary_font_is_rejected(confirmed):
    assert rejection(make_font(**PROPRIETARY), license_confirmed=confirmed) == "no_permission"


def test_font_without_license_metadata_is_rejected():
    assert rejection(make_font(), license_confirmed=True) == "no_permission"


def test_catalog_font_is_accepted_by_hash_alone():
    assert judge(store.font_bytes("fredoka")).basis is Basis.CATALOG


def test_altered_catalog_font_is_not_accepted_by_hash():
    altered = store.font_bytes("fredoka") + b"\0"
    assert rejection(altered) == "license_not_confirmed"


def test_declared_ofl_needs_confirmation():
    font = make_font(licenseDescription=OFL_TEXT, licenseInfoURL=OFL_URL)
    assert rejection(font) == "license_not_confirmed"
    approval = judge(font, license_confirmed=True)
    assert (approval.basis, approval.license) == (Basis.DECLARED_LICENSE, License.OFL)


def test_declared_apache_is_accepted_when_confirmed():
    font = make_font(licenseDescription="Licensed under the Apache License, Version 2.0")
    assert judge(font, license_confirmed=True).license is License.APACHE


@pytest.mark.parametrize(
    "names",
    [
        dict(licenseDescription="This font is not licensed under the SIL Open Font License."),
        dict(licenseDescription="All rights reserved.", licenseInfoURL=OFL_URL),
        dict(licenseDescription=OFL_TEXT, licenseInfoURL="http://www.apache.org/licenses/LICENSE-2.0"),
        dict(licenseInfoURL="https://example.com/?next=https://openfontlicense.org"),
    ],
    ids=["negated", "proprietary-text-with-ofl-url", "conflicting", "url-only-mentions-ofl"],
)
def test_misleading_declarations_are_not_accepted(names):
    assert rejection(make_font(**names), license_confirmed=True) == "no_permission"


@pytest.mark.parametrize("attestation", Attestation)
def test_attestation_is_accepted_and_recorded(attestation):
    approval = judge(make_font(**PROPRIETARY), attestation=attestation)
    assert (approval.basis, approval.license, approval.attestation) == (
        Basis.ATTESTATION,
        License.OTHER,
        attestation,
    )


def test_attesting_does_not_drop_a_declared_ofl():
    font = make_font(licenseDescription=OFL_TEXT)
    assert judge(font, attestation=Attestation.OWNER).license is License.OFL


@pytest.mark.parametrize(
    ("data", "code"),
    [
        (b"OTTO" + b"\0" * 100, "unsupported_format"),
        (b"\x89PNG", "unsupported_format"),
        (b"\x00\x01\x00\x00" + b"\xff" * 100, "invalid_font"),
        (b"\x00\x01\x00\x00", "invalid_font"),
    ],
)
def test_unusable_files_are_rejected(data, code):
    assert rejection(data, attestation=Attestation.OWNER) == code


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        (
            'Copyright 2011 X (http://x.com)\nwith Reserved Font Name "Bitter Pro".\n\nThis Font Software',
            ["Bitter Pro"],
        ),
        ("(http://www.adobe.com/), with Reserved Font Name 'Source'. All Rights Reserved. Source is", ["Source"]),
        ('with Reserved Font Names "Foo", "Foo Sans" and "Bar".', ["Foo", "Foo Sans", "Bar"]),
        ("Copyright (c) 2010, Someone, with Reserved Font Name Lobster.", ["Lobster"]),
        ("with Reserved Font Names Alpha and Beta.\nThis Font Software is licensed", ["Alpha", "Beta"]),
        ("Copyright 2020 The Inter Project Authors", []),
    ],
)
def test_reserved_names_are_parsed(text, expected):
    assert reserved_font_names(text) == expected


def test_ofl_body_does_not_yield_reserved_names():
    assert reserved_font_names(store.license_bytes("inter").decode()) == []


def test_trademarks_are_parsed():
    assert trademark_names("Inter UI and Inter is a trademark of rsms.") == ["Inter UI", "Inter"]
    assert trademark_names("Roboto is a registered trademark of Google, Inc.") == ["Roboto"]
