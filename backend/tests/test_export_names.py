import pytest
from conftest import make_recipe

from fontripper import bases
from fontripper.export.package import build_package
from fontripper.licensing.reserved_names import NameBlocked, check_export_name


def code(family, style="Regular", reserved=(), protected=()):
    try:
        check_export_name(family, style, reserved=list(reserved), protected=list(protected))
    except NameBlocked as error:
        return error.code


@pytest.mark.parametrize("family", ["Bitter Pro", "My BitterPro Two", "bitter-pro", "BITTERPROX"])
def test_export_blocks_reserved_font_name(family):
    base = bases.from_catalog("bitter")
    with pytest.raises(NameBlocked) as caught:
        build_package(base, make_recipe(base, family=family))
    assert caught.value.code == "reserved_font_name"


def test_reserved_name_split_across_family_and_style_is_blocked():
    assert code("Foo Bitter", "Pro", reserved=["Bitter Pro"]) == "reserved_font_name"


def test_short_reserved_name_matches_whole_words_only():
    assert code("Ed Sans", reserved=["Ed"]) == "reserved_font_name"
    assert code("Medium Rare", reserved=["Ed"]) is None


@pytest.mark.parametrize("family", ["Roboto", "Roboto Remix", "RobotoRemix", "New ROBOTO"])
def test_export_blocks_base_name_and_trademark(family):
    assert code(family, protected=["Roboto Flex", "Roboto"]) == "base_font_name"


def test_base_name_inside_another_word_is_allowed():
    assert code("Winter Light", protected=["Inter"]) is None


@pytest.mark.parametrize("family", ["", " Foo", "9Lives", "Foo  Bar", "Föo", "Fоo", "Foo/../Bar", 'Foo"'])
def test_malformed_names_are_blocked(family):
    assert code(family) == "invalid_name"
