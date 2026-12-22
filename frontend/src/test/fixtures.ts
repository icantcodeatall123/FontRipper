import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { vi } from "vitest";

import type { Analysis, Axis, Base, Glyph, MeasurementName, Measurements } from "../api/types";

export const axis = (tag: string, min: number, start: number, max: number, defaultValue = start): Axis => ({
  tag,
  name: `${tag} axis`,
  min,
  start,
  max,
  default: defaultValue,
});

export const base = (overrides: Partial<Base> = {}): Base => ({
  id: "bitter",
  family: "Bitter",
  sha256: "a".repeat(64),
  license: "OFL-1.1",
  license_file: "OFL.txt",
  basis: "catalog",
  source_url: "https://github.com/googlefonts/BitterPro",
  style_class: "slab",
  copyright: ["Copyright 2011 The Bitter Project Authors"],
  reserved_font_names: ["Bitter Pro"],
  trademarks: ["Bitter"],
  units_per_em: 1000,
  ascent: 935,
  descent: 265,
  cap_height: 700,
  x_height: 520,
  axes: [axis("wght", 100, 400, 900, 100)],
  edits: ["width", "contrast", "x_height", "slant", "round", "tracking"],
  measurements: null,
  ...overrides,
});

export const measurements: Measurements = {
  x_height_ratio: 0.75,
  ascender_ratio: 1.05,
  descender_ratio: 0.3,
  vertical_stem: 0.15,
  horizontal_stem: 0.12,
  contrast: 1.4,
  average_width: 0.7,
  slant_degrees: 0,
  spacing: 0.2,
  corner_roundness: 0,
  has_serifs: true,
};

/** An image reading "Hn" where the app took the "n" for touching letters. */
export function analysis(overrides: Partial<Analysis> = {}): Analysis {
  const measured = Object.fromEntries(
    Object.entries(measurements).map(([name, value]) => [name, { value, confidence: 0.9, missing: null }]),
  ) as Analysis["measurements"];
  const missing = { value: null, confidence: 0, missing: "Needs p, q, g, y, or j." };
  return {
    width: 200,
    height: 100,
    angle: 0,
    image_width: 200,
    image_height: 100,
    marks: [
      { id: 1, box: [10, 10, 60, 80] },
      { id: 2, box: [70, 30, 110, 80] },
    ],
    segments: [
      { text: "H", marks: [1], line: 0 },
      { text: "rn", marks: [2], line: 0 },
    ],
    warnings: ["These letters touch, so they are not measured: rn."],
    normalized_by: "cap_height",
    measurements: { ...measured, ["descender_ratio" satisfies MeasurementName]: missing },
    ...overrides,
  };
}

export const glyphs: Glyph[] = [
  { index: 0, name: ".notdef", label: ".notdef", codepoint: null, group: "Alternates and unencoded" },
  { index: 1, name: "A", label: "Latin capital letter A", codepoint: 65, group: "Uppercase" },
  { index: 2, name: "uni0026", label: "Ampersand", codepoint: 38, group: "Punctuation and symbols" },
];

type Answer = unknown | ((args: any) => unknown);

/** What an app command throws. */
export const failure = (code: string, message: string) => () => {
  throw { code, message };
};

/** Replaces the Rust side. Each key is a command; a function receives its arguments. Returns every call. */
export function stubApp(commands: Record<string, Answer>) {
  const calls: { command: string; args: any }[] = [];
  mockWindows("main");
  mockIPC(
    (command, args) => {
      calls.push({ command, args });
      if (!(command in commands)) throw new Error(`Unexpected command: ${command}`);
      const answer = commands[command];
      return typeof answer === "function" ? answer(args) : answer;
    },
    { shouldMockEvents: true },
  );
  return calls;
}

/** Reads a message that carries files, the way payload.rs does. */
export function unpack(message: Uint8Array) {
  const start = 4 + new DataView(message.buffer).getUint32(0, true);
  const { details, sizes } = JSON.parse(new TextDecoder().decode(message.slice(4, start)));
  let end = start;
  const files = (sizes as number[]).map((size) => new TextDecoder().decode(message.slice(end, (end += size))));
  return { details, files };
}

export function stubFontLoading() {
  vi.stubGlobal(
    "FontFace",
    class {
      constructor(readonly family: string) {}
      load = async () => this;
    },
  );
  const fonts = new Set<FontFace>();
  Object.defineProperty(document, "fonts", { configurable: true, value: fonts });
  return fonts;
}
