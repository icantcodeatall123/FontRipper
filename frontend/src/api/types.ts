export interface Axis {
  tag: string;
  name: string;
  min: number;
  default: number;
  max: number;
  /** Where editing begins. Some fonts default to their lightest weight, so this can differ from `default`. */
  start: number;
}

export interface Measurements {
  x_height_ratio: number;
  ascender_ratio: number;
  descender_ratio: number;
  vertical_stem: number;
  horizontal_stem: number;
  contrast: number;
  average_width: number;
  slant_degrees: number;
  spacing: number;
  corner_roundness: number;
  has_serifs: boolean;
}

export type LicenseId = "OFL-1.1" | "Apache-2.0" | "other";
export type StyleClass = "sans" | "serif" | "slab" | "mono" | "rounded";

export interface Base {
  id: string;
  family: string;
  sha256: string;
  license: LicenseId;
  license_file: string;
  basis: "catalog" | "declared_license" | "attestation";
  source_url: string | null;
  style_class: StyleClass | null;
  copyright: string[];
  reserved_font_names: string[];
  trademarks: string[];
  units_per_em: number;
  ascent: number;
  descent: number;
  cap_height: number | null;
  x_height: number | null;
  axes: Axis[];
  /** Outline edits that this font offers. A real axis replaces the matching edit. */
  edits: OutlineStep["op"][];
  measurements: Measurements | null;
}

export interface Glyph {
  index: number;
  name: string;
  label: string;
  codepoint: number | null;
  group: string;
}

export interface Listing<T> {
  items: T[];
  /** Stored files that could not be read, and why. */
  problems: string[];
}

export type Location = Record<string, number>;

export interface OutputName {
  family: string;
  style: string;
  version: string;
}

export type OutlineStep =
  | { op: "weight" | "width" | "contrast" | "x_height"; percent: number }
  | { op: "slant"; degrees: number }
  | { op: "round"; corners: number; terminals: number }
  | { op: "tracking"; amount: number };

export type Step = { op: "set_axes"; location: Location } | OutlineStep;

export interface Recipe {
  schema_version: 1;
  base: { id: string; sha256: string };
  steps: Step[];
  output: OutputName;
}

export interface ProjectDraft {
  name: string;
  recipe: Recipe;
  reference: ReferenceStyle | null;
}

export interface Project extends ProjectDraft {
  id: string;
  updated_at: string;
}

export type Attestation = "owner" | "written_permission";

export type MeasurementName = keyof Measurements;

export interface MeasuredValue {
  value: number | boolean | null;
  confidence: number;
  /** Why there is no value. */
  missing: string | null;
}

export interface ReferenceStyle {
  /** The size that other measurements are relative to. Null if nothing could be measured. */
  normalized_by: "cap_height" | "x_height" | null;
  measurements: Record<MeasurementName, MeasuredValue>;
}

/** Left, top, right, bottom in pixels of the straightened image. */
export type Box = [number, number, number, number];

export interface LetterSegment {
  text: string;
  marks: number[];
  line: number;
}

export interface Analysis extends ReferenceStyle {
  width: number;
  height: number;
  /** Degrees counter-clockwise that straighten the image. */
  angle: number;
  image_width: number;
  image_height: number;
  marks: { id: number; box: Box }[];
  segments: LetterSegment[];
  warnings: string[];
}

export interface Difference {
  name: MeasurementName;
  reference: number | boolean;
  font: number | boolean;
  /** In standard deviations across the catalog. Positive means the font has more. */
  difference: number;
  confidence: number;
  share: number;
}

export interface Match {
  base_id: string;
  distance: number;
  differences: Difference[];
}

export interface Fit {
  /** Only the axes that affect something measured. */
  location: Location;
  distance: number;
  start_distance: number;
  differences: Difference[];
  start_differences: Difference[];
}

export interface Finding {
  /** Errors block the export. */
  severity: "error" | "warning";
  title: string;
  detail: string;
  source: string;
  in_base: boolean;
}

export interface CheckReport {
  blocked: boolean;
  findings: Finding[];
}
