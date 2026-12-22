import json

import pytest
from conftest import make_recipe
from render import png, render

from fontripper import bases
from fontripper.catalog import store
from fontripper.matching.rank import font_value, rank
from fontripper.measure.reference import analyze
from fontripper.measure.style import ReferenceStyle


def style_of(font_id, normalized_by="cap_height", **changes) -> ReferenceStyle:
    known = store.entries()[font_id]["measurements"]
    measurements = {n: {"value": font_value(known, n, normalized_by), "confidence": 1.0} for n in known}
    if normalized_by == "x_height":
        measurements["x_height_ratio"] = {"value": None, "confidence": 0}
    return ReferenceStyle(normalized_by=normalized_by, measurements=measurements | changes)


@pytest.mark.parametrize("normalized_by", ["cap_height", "x_height"])
@pytest.mark.parametrize("font_id", store.entries())
def test_a_font_matches_itself_exactly(font_id, normalized_by):
    results = rank(style_of(font_id, normalized_by))
    assert len(results) == 5
    assert (results[0]["base_id"], results[0]["distance"]) == (font_id, 0)
    assert [r["distance"] for r in results] == sorted(r["distance"] for r in results)


@pytest.mark.parametrize("font_id", store.entries())
def test_the_font_in_a_picture_ranks_first(font_id):
    text = "Hannah dip\nQuick box"
    result = analyze(png(render(font_id, text, 100)), text)
    style = ReferenceStyle(
        normalized_by=result.normalized_by,
        measurements={n: {"value": m.value, "confidence": m.confidence} for n, m in result.measurements.items()},
    )
    assert rank(style)[0]["base_id"] == font_id


def test_low_confidence_values_count_for_less():
    wrong = {"value": 0.4, "confidence": 1.0}
    sure = rank(style_of("inter", vertical_stem=wrong))
    unsure = rank(style_of("inter", vertical_stem=wrong | {"confidence": 0.05}))
    assert unsure[0]["base_id"] == "inter"
    assert unsure[0]["distance"] < sure[0]["distance"]


def test_breakdown_explains_the_distance():
    differences = rank(style_of("inter"))[1]["differences"]
    assert sum(d["share"] for d in differences) == pytest.approx(1, abs=0.01)
    assert [d["share"] for d in differences] == sorted((d["share"] for d in differences), reverse=True)


def test_nothing_measured_gives_no_matches():
    empty = {n: {"value": None, "confidence": 0} for n in store.entries()["inter"]["measurements"]}
    assert rank(ReferenceStyle(normalized_by=None, measurements=empty)) == []


def test_match_endpoint_and_project_storage(client):
    style = style_of("bitter").model_dump(mode="json")
    assert client.post("/api/match", json=style).json()[0]["base_id"] == "bitter"
    recipe = make_recipe(bases.from_catalog("bitter")).model_dump(mode="json")
    client.post("/api/projects", json={"name": "With reference", "recipe": recipe, "reference": style})
    assert client.get("/api/projects").json()[0]["reference"] == style

    broken = style | {"measurements": {"outline": {"value": 1, "confidence": 1}}}
    assert client.post("/api/match", json=broken).status_code == 422


def test_reference_image_is_never_written_to_disk(client, tmp_path):
    before = {p: p.stat().st_size for p in tmp_path.rglob("*")}
    data = png(render("open-sans", "Hann", 60))
    first = client.post("/api/reference", files={"image": ("r.png", data)}, data={"text": "Hann"}).json()
    correction = {"angle": first["angle"], "segments": first["segments"]}
    form = {"text": "Hann", "correction": json.dumps(correction)}
    second = client.post("/api/reference", files={"image": ("r.png", data)}, data=form).json()
    assert second["measurements"] == first["measurements"]
    assert {p: p.stat().st_size for p in tmp_path.rglob("*")} == before


def test_older_project_database_gains_the_reference_column(tmp_path):
    import sqlite3

    from fontripper.projects import ProjectStore
    from fontripper.storage import Database

    recipe = make_recipe(bases.from_catalog("bitter")).model_dump_json()
    with sqlite3.connect(tmp_path / "fontripper.db") as db:
        db.execute("CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT, recipe TEXT, updated_at TEXT)")
        db.execute("INSERT INTO projects VALUES ('a', 'Old', ?, '2026-12-21')", (recipe,))
    db.close()
    project = ProjectStore(Database(tmp_path)).get("a")
    assert (project.name, project.reference) == ("Old", None)
