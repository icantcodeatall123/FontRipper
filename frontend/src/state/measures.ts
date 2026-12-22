import type { Difference, MeasurementName, Measurements, ReferenceStyle } from "../api/types";

const percent = (value: number) => `${(value * 100).toFixed(1)}%`;

interface Measure {
  label: string;
  format: (value: number) => string;
  /** How a font with more, or less, of this than the reference is described. */
  more: string;
  less: string;
  relativeToCaps?: boolean;
}

export const MEASURES: Record<Exclude<MeasurementName, "has_serifs">, Measure> = {
  x_height_ratio: { label: "x-height", format: percent, more: "taller x-height", less: "shorter x-height" },
  ascender_ratio: { label: "Ascenders", format: percent, more: "taller ascenders", less: "shorter ascenders", relativeToCaps: true },
  descender_ratio: { label: "Descenders", format: percent, more: "deeper descenders", less: "shallower descenders", relativeToCaps: true },
  vertical_stem: { label: "Vertical stems", format: percent, more: "thicker stems", less: "thinner stems", relativeToCaps: true },
  horizontal_stem: { label: "Horizontal stems", format: percent, more: "thicker crossbars", less: "thinner crossbars", relativeToCaps: true },
  contrast: { label: "Stroke contrast", format: (v) => `${v.toFixed(2)}:1`, more: "more stroke contrast", less: "less stroke contrast" },
  average_width: { label: "Average letter width", format: percent, more: "wider letters", less: "narrower letters", relativeToCaps: true },
  slant_degrees: { label: "Slant", format: (v) => `${(Math.abs(v) < 0.05 ? 0 : v).toFixed(1)}°`, more: "more slant", less: "less slant" },
  spacing: { label: "Letter spacing", format: percent, more: "looser spacing", less: "tighter spacing", relativeToCaps: true },
  corner_roundness: { label: "Corner roundness", format: percent, more: "rounder corners", less: "squarer corners" },
};

export const MEASUREMENT_NAMES = [...Object.keys(MEASURES), "has_serifs"] as MeasurementName[];

export const labelOf = (name: MeasurementName) => (name === "has_serifs" ? "Serifs" : MEASURES[name].label);

export function formatValue(name: MeasurementName, value: number | boolean): string {
  if (name === "has_serifs") return value ? "Yes" : "No";
  return MEASURES[name].format(Number(value));
}

/** A font's value in the same unit as the reference, which uses x-height when the image has no capitals. */
export function baseValue(
  measurements: Measurements,
  name: MeasurementName,
  normalizedBy: ReferenceStyle["normalized_by"],
): number | boolean {
  if (name === "has_serifs" || normalizedBy !== "x_height" || !MEASURES[name].relativeToCaps) return measurements[name];
  return measurements[name] / measurements.x_height_ratio;
}

/** Below a third of the usual variation between fonts, a difference is hard to see. */
const NOTICEABLE = 0.33;

export function describeDifferences(differences: Difference[]): string {
  const words = differences
    .filter((d) => Math.abs(d.difference) >= NOTICEABLE)
    .slice(0, 3)
    .map((d) => {
      if (d.name === "has_serifs") return d.font ? "has serifs" : "no serifs";
      return d.difference > 0 ? MEASURES[d.name].more : MEASURES[d.name].less;
    });
  if (words.length === 0) return "Close on everything measured";
  const sentence = words.join(", ");
  return sentence[0]!.toUpperCase() + sentence.slice(1);
}
