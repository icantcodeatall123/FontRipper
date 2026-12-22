import type { Base, OutlineStep, Recipe } from "../api/types";

export type Edits = Record<EditName, number>;
export type EditName = (typeof CONTROLS)[number]["name"];

/**
 * In the order that the edits run. Stroke changes come before rounding, so corners keep an even radius,
 * and slant comes after everything that relies on upright stems.
 */
const CONTROLS = [
  { name: "weight", op: "weight", label: "Weight", hint: "Percent change in stroke thickness.", min: -40, start: 0, max: 60 },
  { name: "width", op: "width", label: "Width", min: 75, start: 100, max: 130 },
  {
    name: "contrast",
    op: "contrast",
    label: "Contrast",
    hint: "Higher values thin the horizontal strokes.",
    min: -60,
    start: 0,
    max: 60,
  },
  { name: "x_height", op: "x_height", label: "x-height", min: 85, start: 100, max: 115 },
  { name: "slant", op: "slant", label: "Slant", hint: "Negative values lean right.", min: -20, start: 0, max: 10 },
  { name: "corners", op: "round", label: "Corner radius", min: 0, start: 0, max: 100 },
  {
    name: "terminals",
    op: "round",
    label: "Terminal roundness",
    hint: "Rounds only the ends of strokes.",
    min: 0,
    start: 0,
    max: 100,
  },
  {
    name: "tracking",
    op: "tracking",
    label: "Tracking",
    hint: "Space added to each letter, in thousandths of the font size.",
    min: -100,
    start: 0,
    max: 200,
  },
] as const satisfies readonly {
  name: string;
  op: OutlineStep["op"];
  label: string;
  hint?: string;
  min: number;
  start: number;
  max: number;
}[];

export const NO_EDITS = Object.fromEntries(CONTROLS.map(({ name, start }) => [name, start])) as Edits;

export const editControls = (base: Base) => CONTROLS.filter(({ op }) => base.edits.includes(op));

export const isUnedited = (edits: Edits): boolean => CONTROLS.every(({ name, start }) => edits[name] === start);

export function toSteps(edits: Edits): OutlineStep[] {
  const { corners, terminals } = edits;
  const steps: OutlineStep[] = [
    { op: "weight", percent: edits.weight },
    { op: "width", percent: edits.width },
    { op: "contrast", percent: edits.contrast },
    { op: "x_height", percent: edits.x_height },
    { op: "slant", degrees: edits.slant },
    { op: "round", corners, terminals },
    { op: "tracking", amount: edits.tracking },
  ];
  return steps.filter(({ op }) => CONTROLS.some((c) => c.op === op && edits[c.name] !== c.start));
}

export function editsFromRecipe(recipe: Recipe): Edits {
  const edits = { ...NO_EDITS };
  for (const step of recipe.steps) {
    if (step.op === "slant") edits.slant = step.degrees;
    else if (step.op === "tracking") edits.tracking = step.amount;
    else if (step.op === "round") Object.assign(edits, { corners: step.corners, terminals: step.terminals });
    else if (step.op !== "set_axes") edits[step.op] = step.percent;
  }
  return edits;
}
