import { expect, it } from "vitest";

import type { Analysis, LetterSegment } from "../api/types";
import { boxOf, canMerge, mergeWithNext, separate, setText } from "../state/letters";

const marks: Analysis["marks"] = [
  { id: 1, box: [10, 40, 20, 90] },
  { id: 2, box: [11, 20, 19, 30] },
  { id: 3, box: [30, 40, 60, 90] },
  { id: 4, box: [0, 120, 30, 170] },
];
const segments: LetterSegment[] = [
  { text: "i", marks: [1, 2], line: 0 },
  { text: "n", marks: [3], line: 0 },
  { text: "x", marks: [4], line: 1 },
];

it("draws one box around all parts of a letter", () => {
  expect(boxOf(segments[0]!, marks)).toEqual([10, 20, 20, 90]);
});

it("merges only within a line", () => {
  expect(canMerge(segments, 0)).toBe(true);
  expect(canMerge(segments, 1)).toBe(false);
  expect(canMerge(segments, 2)).toBe(false);
  expect(mergeWithNext(segments, 0)[0]).toEqual({ text: "in", marks: [1, 2, 3], line: 0 });
});

it("splits parts from left to right and hands out the typed characters", () => {
  const joined = [{ text: "ni", marks: [3, 1], line: 0 }];
  expect(separate(joined, 0, marks)).toEqual([
    { text: "n", marks: [1], line: 0 },
    { text: "i", marks: [3], line: 0 },
  ]);
});

it("changes text without spaces and without touching the original", () => {
  expect(setText(segments, 1, " m ")[1]!.text).toBe("m");
  expect(segments[1]!.text).toBe("n");
});
