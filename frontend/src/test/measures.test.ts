import { expect, it } from "vitest";

import type { Difference } from "../api/types";
import { baseValue, describeDifferences, formatValue } from "../state/measures";
import { measurements } from "./fixtures";

const gap = (name: Difference["name"], difference: number, font: number | boolean = 1): Difference => ({
  name,
  difference,
  font,
  reference: 1,
  confidence: 1,
  share: 0,
});

it("shows base sizes relative to x-height when the image has no capitals", () => {
  expect(baseValue(measurements, "vertical_stem", "cap_height")).toBe(0.15);
  expect(baseValue(measurements, "vertical_stem", "x_height")).toBeCloseTo(0.2);
  expect(baseValue(measurements, "contrast", "x_height")).toBe(measurements.contrast);
});

it("describes only differences that can be seen", () => {
  expect(describeDifferences([gap("vertical_stem", 1.2), gap("average_width", -0.5), gap("spacing", 0.1)])).toBe(
    "Thicker stems, narrower letters",
  );
  expect(describeDifferences([gap("has_serifs", -2, false)])).toBe("No serifs");
  expect(describeDifferences([gap("contrast", 0.1)])).toBe("Close on everything measured");
});

it("does not print a negative zero for slant", () => {
  expect(formatValue("slant_degrees", -0.01)).toBe("0.0°");
});
