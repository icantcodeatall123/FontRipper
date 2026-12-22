import { describe, expect, it } from "vitest";

import { guideLayout } from "../components/PreviewBoard";
import { axisControl, locationFromRecipe, startLocation, toRecipe, variationSettings } from "../state/axes";
import { NO_EDITS } from "../state/edits";
import { axis, base } from "./fixtures";

const output = { family: "Quillmark", style: "Regular", version: "1.000" };
const font = base({ axes: [axis("wght", 100, 400, 900, 100), axis("wdth", 75, 100, 125)] });

describe("recipes", () => {
  it("records a start value that differs from the font's default", () => {
    // Without this, a font that defaults to Thin would export as Thin while previewing as Regular.
    expect(toRecipe(font, startLocation(font), NO_EDITS, output).steps).toEqual([{ op: "set_axes", location: { wght: 400 } }]);
  });

  it("has no steps when every axis is at the font's default", () => {
    expect(toRecipe(font, { wght: 100, wdth: 100 }, NO_EDITS, output).steps).toEqual([]);
  });

  it("restores the same location after a round trip", () => {
    for (const location of [{ wght: 100, wdth: 80 }, { wght: 650, wdth: 100 }, startLocation(font)]) {
      expect(locationFromRecipe(font, toRecipe(font, location, NO_EDITS, output))).toEqual(location);
    }
  });
});

it("writes CSS variation settings", () => {
  expect(variationSettings({ wght: 650, slnt: -7.5 })).toBe('"wght" 650, "slnt" -7.5');
  expect(variationSettings({})).toBe("normal");
});

it("labels known axes and falls back to the font's own name", () => {
  expect(axisControl(axis("YTLC", 416, 514, 570))).toMatchObject({ label: "x-height", fine: true, step: 1 });
  expect(axisControl(axis("ZZZZ", 0, 0, 1))).toEqual({ label: "ZZZZ axis", fine: false, step: 0.01 });
});

it("places guides from the font's metrics and skips unknown heights", () => {
  // Line height 130 leaves 5 px above the 120 px content area, so the baseline is at 5 + 93.5.
  expect(guideLayout(font, 100)).toEqual({
    lineHeight: 130,
    lines: [
      { label: "Cap height", y: 29 },
      { label: "x-height", y: 47 },
      { label: "Baseline", y: 99 },
    ],
  });
  expect(guideLayout(base({ cap_height: null, x_height: null }), 100).lines.map((l) => l.label)).toEqual(["Baseline"]);
});
