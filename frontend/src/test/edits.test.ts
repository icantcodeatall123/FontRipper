import { expect, it } from "vitest";

import { startLocation, toRecipe } from "../state/axes";
import { editControls, editsFromRecipe, isUnedited, NO_EDITS } from "../state/edits";
import { base } from "./fixtures";

const output = { family: "Quillmark", style: "Regular", version: "1.000" };
const font = base();

it("lists changed edits after the axes, always in the same order", () => {
  const edits = { ...NO_EDITS, tracking: 20, terminals: 40, width: 90 };
  expect(toRecipe(font, startLocation(font), edits, output).steps).toEqual([
    { op: "set_axes", location: { wght: 400 } },
    { op: "width", percent: 90 },
    { op: "round", corners: 0, terminals: 40 },
    { op: "tracking", amount: 20 },
  ]);
});

it("restores the same edits after a round trip", () => {
  const edits = { ...NO_EDITS, weight: -10, contrast: 5, x_height: 104, slant: -8, corners: 30, terminals: 90 };
  expect(editsFromRecipe(toRecipe(font, {}, edits, output))).toEqual(edits);
  const unedited = editsFromRecipe(toRecipe(font, {}, NO_EDITS, output));
  expect(isUnedited(unedited)).toBe(true);
});

it("offers only the edits that the font has no axis for", () => {
  const labels = (edits: typeof font.edits) => editControls(base({ edits })).map((control) => control.label);
  expect(labels(["round", "tracking"])).toEqual(["Corner radius", "Terminal roundness", "Tracking"]);
});
