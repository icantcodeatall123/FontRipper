import type { Axis, Base, Location, OutputName, Recipe } from "../api/types";
import { type Edits, toSteps } from "./edits";

export interface AxisControl {
  label: string;
  hint?: string;
  step: number;
  fine: boolean;
}

const KNOWN: Record<string, { label: string; hint?: string; step?: number; fine?: boolean }> = {
  wght: { label: "Weight" },
  wdth: { label: "Width" },
  slnt: { label: "Slant", hint: "Negative values lean right." },
  opsz: { label: "Optical size", hint: "Low values suit small text. High values suit headlines." },
  GRAD: { label: "Grade", hint: "Changes weight without changing letter widths." },
  MONO: { label: "Monospace" },
  CASL: { label: "Casual" },
  CRSV: { label: "Cursive letterforms", hint: "0 is off, 0.5 follows the slant, 1 is on.", step: 0.5 },
  SOFT: { label: "Softness" },
  WONK: { label: "Quirky letterforms", hint: "0 is off, 1 is on.", step: 1 },
  XOPQ: { label: "Thick strokes", fine: true },
  YOPQ: { label: "Thin strokes", fine: true },
  XTRA: { label: "Counter width", fine: true },
  YTUC: { label: "Cap height", fine: true },
  YTLC: { label: "x-height", fine: true },
  YTAS: { label: "Ascender height", fine: true },
  YTDE: { label: "Descender depth", fine: true },
  YTFI: { label: "Figure height", fine: true },
};

export function axisControl(axis: Axis): AxisControl {
  const range = axis.max - axis.min;
  const known = KNOWN[axis.tag];
  return {
    label: known?.label ?? axis.name,
    ...(known?.hint && { hint: known.hint }),
    step: known?.step ?? (range <= 2 ? 0.01 : range <= 20 ? 0.1 : 1),
    fine: known?.fine ?? false,
  };
}

const byTag = (base: Base, value: (axis: Axis) => number): Location =>
  Object.fromEntries(base.axes.map((axis) => [axis.tag, value(axis)]));

export const startLocation = (base: Base): Location => byTag(base, (axis) => axis.start);

export const isAtStart = (base: Base, location: Location): boolean =>
  base.axes.every((axis) => location[axis.tag] === axis.start);

/** The recipe lists every axis that differs from the font's own default, because the exporter fills in the rest. */
export function toRecipe(base: Base, location: Location, edits: Edits, output: OutputName): Recipe {
  const changed = base.axes.filter((axis) => location[axis.tag] !== axis.default);
  return {
    schema_version: 1,
    base: { id: base.id, sha256: base.sha256 },
    steps: [
      ...(changed.length
        ? [
            {
              op: "set_axes" as const,
              location: Object.fromEntries(changed.map((axis) => [axis.tag, location[axis.tag]!])),
            },
          ]
        : []),
      ...toSteps(edits),
    ],
    output,
  };
}

export const locationFromRecipe = (base: Base, recipe: Recipe): Location =>
  Object.assign(
    byTag(base, (axis) => axis.default),
    ...recipe.steps.map((step) => (step.op === "set_axes" ? step.location : {})),
  );

export const variationSettings = (location: Location): string =>
  Object.entries(location)
    .map(([tag, value]) => `"${tag}" ${value}`)
    .join(", ") || "normal";
