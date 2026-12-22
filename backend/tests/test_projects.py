from conftest import make_recipe

from fontripper import bases


def draft(name="Poster face", **location):
    recipe = make_recipe(bases.from_catalog("fredoka"), location)
    return {"name": name, "recipe": recipe.model_dump(mode="json")}


def test_project_round_trip(client):
    created = client.post("/api/projects", json=draft(wght=500)).json()
    assert created["recipe"] == draft(wght=500)["recipe"]

    updated = client.put(f"/api/projects/{created['id']}", json=draft("Renamed", wght=600)).json()
    assert updated["id"] == created["id"]
    listed = client.get("/api/projects").json()
    assert [(p["name"], p["recipe"]["steps"][0]["location"]) for p in listed] == [("Renamed", {"wght": 600})]

    assert client.delete(f"/api/projects/{created['id']}").status_code == 204
    assert client.get("/api/projects").json() == []


def test_missing_project_is_reported(client):
    assert client.put("/api/projects/nope", json=draft()).json()["detail"]["code"] == "project_not_found"
    assert client.delete("/api/projects/nope").status_code == 404


def test_project_needs_a_name(client):
    assert client.post("/api/projects", json=draft("")).status_code == 422
