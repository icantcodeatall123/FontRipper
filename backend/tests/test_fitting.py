import random

import pytest
from conftest import make_font, make_recipe
from render import png, render
from test_matching import style_of

from fontripper import bases
from fontripper.catalog import store
from fontripper.geometry.build import edited_font
from fontripper.fitting.fit import HELD, CannotFit, fit
from fontripper.geometry.recipe import SetAxes
from fontripper.licensing.gate import open_truetype
from fontripper.matching.rank import compare
from fontripper.measure.font_metrics import measure_font
from fontripper.measure.reference import analyze
from fontripper.measure.style import ReferenceStyle

FONT_IDS = list(store.entries())


def font_of(font_id):
    return open_truetype(bases.from_catalog(font_id).data)


def start_of(font_id):
    return store.entries()[font_id]["measured_at"]


def style_at(font_id, location) -> ReferenceStyle:
    known = measure_font(font_of(font_id), location).to_dict()
    return ReferenceStyle(
        normalized_by="cap_height", measurements={n: {"value": v, "confidence": 1.0} for n, v in known.items()}
    )


def hidden_location(font_id):
    """Settings away from the start that a fit should find its way back to."""
    pick = random.Random(font_id)
    axes = [a for a in store.entries()[font_id]["axes"] if a["tag"] not in HELD]
    return start_of(font_id) | {a["tag"]: a["min"] + (a["max"] - a["min"]) * pick.uniform(0.15, 0.85) for a in axes}


@pytest.mark.parametrize("font_id", FONT_IDS)
def test_fit_recovers_a_known_style(font_id):
    font, start = font_of(font_id), start_of(font_id)
    style = style_at(font_id, hidden_location(font_id))
    result = fit(font, start, style)
    assert result.distance <= 0.05
    assert result.distance < result.start_distance
    limits = {a["tag"]: (a["min"], a["max"]) for a in store.entries()[font_id]["axes"]}
    assert all(limits[tag][0] <= value <= limits[tag][1] for tag, value in result.location.items())

    # What the exporter builds must have the style that the fit promised. Font files store whole units, and
    # rounding a thin stroke by half a unit changes the distance by up to about 0.025.
    base = bases.from_catalog(font_id)
    recipe = make_recipe(base).model_copy(update={"steps": (SetAxes(location=start | result.location),)})
    exported = edited_font(base, recipe)[0]
    assert compare(style, measure_font(exported).to_dict())[0] == pytest.approx(result.distance, abs=0.03)


@pytest.mark.parametrize("font_id", ["roboto-serif", "recursive"])
def test_same_inputs_give_the_same_axis_values(font_id):
    style = style_of("bitter")
    assert fit(font_of(font_id), start_of(font_id), style) == fit(font_of(font_id), start_of(font_id), style)


def test_fit_to_its_own_start_changes_nothing():
    result = fit(font_of("open-sans"), start_of("open-sans"), style_of("open-sans"))
    assert result.location == start_of("open-sans")
    assert result.distance == pytest.approx(0, abs=0.001)


def test_axes_without_a_measured_effect_are_left_out():
    location = fit(font_of("fraunces"), start_of("fraunces"), style_of("newsreader")).location
    assert "WONK" not in location
    assert "wght" in location
    assert "MONO" not in fit(font_of("recursive"), start_of("recursive"), style_of("inter")).location


def test_unsure_measurements_pull_less():
    known = store.entries()["bitter"]["measurements"]["vertical_stem"]
    heavy = {"value": known * 1.8, "confidence": 1.0}
    font, start = font_of("bitter"), start_of("bitter")
    sure = fit(font, start, style_of("bitter", vertical_stem=heavy)).location["wght"]
    unsure = fit(font, start, style_of("bitter", vertical_stem=heavy | {"confidence": 0.02})).location["wght"]
    assert start["wght"] <= unsure < sure


def test_reference_image_to_fitted_font():
    location = {"wght": 640, "wdth": 85}
    text = "Hannah dip\nQuick box"
    result = analyze(png(render("open-sans", text, 120, location)), text)
    style = ReferenceStyle(
        normalized_by=result.normalized_by,
        measurements={n: {"value": m.value, "confidence": m.confidence} for n, m in result.measurements.items()},
    )
    fitted = fit(font_of("open-sans"), start_of("open-sans"), style).location
    assert fitted["wght"] == pytest.approx(location["wght"], abs=25)
    assert fitted["wdth"] == pytest.approx(location["wdth"], abs=3)


def test_fonts_and_references_that_cannot_be_fitted_are_explained():
    with pytest.raises(CannotFit, match="no variable axes"):
        fit(open_truetype(make_font()), {}, style_of("inter"))
    empty = {n: {"value": None, "confidence": 0} for n in store.entries()["inter"]["measurements"]}
    with pytest.raises(CannotFit, match="Nothing was measured"):
        fit(font_of("inter"), start_of("inter"), ReferenceStyle(normalized_by=None, measurements=empty))


def test_fit_endpoint(client):
    base = {"id": "bitter", "sha256": store.entries()["bitter"]["sha256"]}
    reference = style_of("roboto-slab").model_dump(mode="json")
    body = client.post("/api/fit", json={"base": base, "reference": reference}).json()
    assert body.keys() == {"location", "distance", "start_distance", "differences", "start_differences"}
    assert body["distance"] < body["start_distance"]

    stale = client.post("/api/fit", json={"base": base | {"sha256": "0" * 64}, "reference": reference})
    assert (stale.status_code, stale.json()["detail"]["code"]) == (422, "base_mismatch")
