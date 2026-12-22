import cv2
import numpy as np
import pytest
from render import png, render

from fontripper.catalog import store
from fontripper.measure.page import UnreadableImage
from fontripper.measure.reference import MEASUREMENTS, Correction, InvalidCorrection, analyze
from fontripper.measure.segment import Segment

FONT_IDS = list(store.entries())
# Uses every letter, because average width is defined over the whole alphabet.
SPECIMEN = "ABCDEFGHIJKLM\nNOPQRSTUVWXYZ\nabcdefghijklmn\nopqrstuvwxyz\nHann mini"
RATIOS = [m for m in MEASUREMENTS if m not in ("slant_degrees", "corner_roundness", "has_serifs")]


def rotated(image, degrees):
    height, width = image.shape
    matrix = cv2.getRotationMatrix2D((width / 2, height / 2), degrees, 1)
    pad = 60
    matrix[:, 2] += pad
    return cv2.warpAffine(image, matrix, (width + 2 * pad, height + 2 * pad), flags=cv2.INTER_CUBIC, borderValue=255)


def values(result):
    return {name: m.value for name, m in result.measurements.items()}


def boxes(result):
    return [s.text for s in result.segments]


@pytest.mark.parametrize("font_id", FONT_IDS)
def test_measurements_match_known_values_at_200_px(font_id):
    known = store.entries()[font_id]["measurements"]
    result = analyze(png(render(font_id, SPECIMEN, 200)), SPECIMEN)
    measured = values(result)
    for name in RATIOS:
        assert measured[name] == pytest.approx(known[name], rel=0.05), name
    assert measured["slant_degrees"] == pytest.approx(known["slant_degrees"], abs=0.5)
    # A percentage has no meaning for the many fonts whose corners are perfectly square.
    assert measured["corner_roundness"] == pytest.approx(known["corner_roundness"], abs=0.05)
    assert measured["has_serifs"] == known["has_serifs"]


@pytest.mark.parametrize("slant", [-4, -10])
def test_slant_is_measured_and_does_not_disturb_widths(slant):
    text = "Hann box dip"
    upright, leaning = (values(analyze(png(render("roboto-flex", text, 150, {"slnt": s})), text)) for s in (0, slant))
    assert leaning["slant_degrees"] == pytest.approx(-slant, abs=0.5)
    for name in ("vertical_stem", "spacing", "x_height_ratio"):
        assert leaning[name] == pytest.approx(upright[name], rel=0.05), name


@pytest.mark.parametrize("degrees", [-7, 3.3])
def test_tilted_image_is_straightened(degrees):
    text = "Hann box dip"
    known = store.entries()["open-sans"]["measurements"]
    result = analyze(png(rotated(render("open-sans", text, 120), degrees)), text)
    assert result.angle == pytest.approx(-degrees, abs=0.2)
    measured = values(result)
    assert measured["slant_degrees"] == pytest.approx(0, abs=0.5)
    for name in ("x_height_ratio", "ascender_ratio", "vertical_stem", "horizontal_stem", "contrast"):
        assert measured[name] == pytest.approx(known[name], rel=0.05), name


def test_uneven_light_noise_and_jpeg_are_tolerated():
    text = "Hann box dip"
    image = render("roboto-flex", text, 150).astype(float)
    height, width = image.shape
    y, x = np.mgrid[0:height, 0:width]
    image = (cv2.GaussianBlur(image, (0, 0), 1.2) * 0.75 + 30) * (1 - 0.35 * x / width - 0.15 * y / height)
    image += np.random.default_rng(1).normal(0, 4, image.shape)
    data = cv2.imencode(".jpg", np.clip(image, 0, 255).astype(np.uint8), [cv2.IMWRITE_JPEG_QUALITY, 75])[1].tobytes()
    measured = values(analyze(data, text))
    known = store.entries()["roboto-flex"]["measurements"]
    for name in ("x_height_ratio", "ascender_ratio", "descender_ratio", "vertical_stem", "contrast"):
        assert measured[name] == pytest.approx(known[name], rel=0.05), name


def test_light_text_on_dark_and_on_transparency_give_the_same_result():
    text = "Hann box"
    image = render("open-sans", text, 100)
    expected = values(analyze(png(image), text))
    assert values(analyze(png(255 - image), text)) == pytest.approx(expected, abs=1e-3)
    transparent = np.dstack([np.full((*image.shape, 3), 255, np.uint8), 255 - image])
    assert values(analyze(png(transparent), text)) == pytest.approx(expected, abs=1e-3)


@pytest.mark.parametrize("text", ["Lijst: jij!", 'He said "no"?', "Über façade", "Two\nlines ij"])
def test_multi_part_characters_are_grouped(text):
    result = analyze(png(render("open-sans", text, 120)), text)
    assert boxes(result) == [c for c in text if not c.isspace()]
    assert result.warnings == []


def test_touching_letters_are_reported_and_skipped():
    image = render("open-sans", "Hnx", 120)
    ink = np.flatnonzero((image < 128).any(axis=0))
    end_of_h, start_of_n = next((a, b) for a, b in zip(ink, ink[1:]) if b - a > 1)
    # Joins the H and n with a bar above the baseline, which sits at 180.
    image[150:156, end_of_h - 5 : start_of_n + 5] = 0
    result = analyze(png(image), "Hnx")
    assert boxes(result) == ["Hn", "x"]
    assert any("Hn" in w for w in result.warnings)
    assert result.measurements["vertical_stem"].value is None


def test_wrong_text_is_reported():
    image = png(render("roboto-serif", "Hannah dip", 90))
    result = analyze(image, "Hamah dip")
    assert boxes(result).count("") == 1
    assert result.warnings == ["1 mark could not be matched to a letter."]


def test_letter_in_an_unusual_number_of_parts_is_reported():
    image = render("open-sans", "Hno", 120)
    # Cuts the o in half.
    image[130:136, np.flatnonzero((image < 128).any(axis=0))[-1] - 100 :] = 255
    assert any("unusual number of parts" in w for w in analyze(png(image), "Hno").warnings)


def test_missing_letters_give_no_value_instead_of_a_guess():
    result = analyze(png(render("open-sans", "vvv", 120)), "vvv")
    for name in ("x_height_ratio", "ascender_ratio", "descender_ratio", "contrast", "spacing", "has_serifs"):
        m = result.measurements[name]
        assert (m.value, m.confidence) == (None, 0), name
        assert m.missing


def test_without_capitals_values_use_x_height_with_lower_confidence():
    known = store.entries()["open-sans"]["measurements"]
    lower = analyze(png(render("open-sans", "hannah dip", 150)), "hannah dip")
    mixed = analyze(png(render("open-sans", "Hannah dip", 150)), "Hannah dip")
    assert (lower.normalized_by, mixed.normalized_by) == ("x_height", "cap_height")
    assert lower.measurements["x_height_ratio"].value is None
    expected = known["ascender_ratio"] / known["x_height_ratio"]
    assert lower.measurements["ascender_ratio"].value == pytest.approx(expected, rel=0.05)
    for name in ("ascender_ratio", "spacing", "vertical_stem"):
        assert lower.measurements[name].confidence < mixed.measurements[name].confidence


def test_confidence_falls_with_image_size():
    small, large = (
        analyze(png(render("open-sans", "Hann box", size)), "Hann box").measurements["vertical_stem"].confidence
        for size in (20, 200)
    )
    assert small < 0.5 < large


def test_corrected_mapping_replaces_the_automatic_one():
    data = png(render("open-sans", "Hann box", 120))
    wrong = analyze(data, "Hamm box")
    right = analyze(data, "Hann box")
    fixed = [Segment(good.text, s.marks, s.line) for s, good in zip(wrong.segments, right.segments)]
    assert values(analyze(data, "Hamm box", Correction(wrong.angle, fixed))) == values(right)

    ignored = analyze(data, "Hann box", Correction(right.angle, [Segment("H", right.segments[0].marks, 0)]))
    assert ignored.measurements["contrast"].value is None


@pytest.mark.parametrize("marks", [[(999,)], [(1,), (1,)], [()]])
def test_impossible_corrections_are_refused(marks):
    data = png(render("open-sans", "Hann", 60))
    with pytest.raises(InvalidCorrection):
        analyze(data, "Hann", Correction(0.0, [Segment("H", m, 0) for m in marks]))


@pytest.mark.parametrize(
    "data",
    [b"GIF89a", b"\x89PNG\r\n\x1a\n broken", png(np.full((100, 100), 255, np.uint8)), png(np.zeros((4, 4), np.uint8))],
    ids=["gif", "damaged", "blank", "tiny"],
)
def test_unusable_images_are_explained(data):
    with pytest.raises(UnreadableImage) as caught:
        analyze(data, "Hann")
    assert str(caught.value)


def test_result_contains_no_letter_shapes(client):
    data = png(render("open-sans", "Hann", 60))
    body = client.post("/api/reference", files={"image": ("r.png", data)}, data={"text": "Hann"}).json()
    page = {"width", "height", "angle", "image_width", "image_height", "marks", "segments", "warnings"}
    assert body.keys() == page | {"normalized_by", "measurements"}
    assert all(m.keys() == {"id", "box"} and len(m["box"]) == 4 for m in body["marks"])
    assert all(s.keys() == {"text", "marks", "line"} for s in body["segments"])
    assert all(m.keys() == {"value", "confidence", "missing"} for m in body["measurements"].values())
