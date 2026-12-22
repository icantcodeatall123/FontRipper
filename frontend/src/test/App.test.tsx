import { emit } from "@tauri-apps/api/event";
import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

import { App } from "../App";
import type { CheckReport, Finding, Fit, Match, Project, ProjectDraft } from "../api/types";
import { analysis, axis, base, failure, glyphs, stubApp, stubFontLoading, unpack } from "./fixtures";

const bitter = base();
const fredoka = base({ id: "fredoka", family: "Fredoka", sha256: "b".repeat(64), style_class: "rounded",
  reserved_font_names: [], trademarks: [], axes: [axis("wght", 300, 400, 700, 300)] });

const commands = {
  list_bases: { items: [bitter, fredoka], problems: [] },
  list_glyphs: glyphs,
  base_font: new ArrayBuffer(4),
};

const weight = () => screen.getByRole<HTMLInputElement>("slider", { name: "Weight" });
const setWeight = (value: number) => fireEvent.change(weight(), { target: { value } });

beforeEach(stubFontLoading);

async function open(extra = {}) {
  const calls = stubApp({ ...commands, ...extra });
  render(<App />);
  await screen.findByRole("button", { name: "Ampersand" });
  return calls;
}

it("always shows the base font and its license", async () => {
  await open();
  expect(screen.getByRole("banner").textContent).toContain("Base font: BitterSIL Open Font License 1.1");
  await userEvent.click(screen.getByRole("button", { name: "Change" }));
  await userEvent.click(screen.getByRole("radio", { name: "Fredoka" }));
  expect(screen.getByRole("banner").textContent).toContain("Base font: Fredoka");
});

it("keeps each base font's adjustments when switching between them", async () => {
  await open();
  setWeight(800);
  await userEvent.click(screen.getByRole("button", { name: "Change" }));
  await userEvent.click(screen.getByRole("radio", { name: "Fredoka" }));
  expect(weight().value).toBe("400");
  await userEvent.click(screen.getByRole("radio", { name: "Bitter" }));
  expect(weight().value).toBe("800");
});

it("applies slider values to the preview and resets them together", async () => {
  await open();
  setWeight(800);
  const main = screen.getByRole("main");
  expect(main.style.getPropertyValue("--cut")).toBe('"wght" 800');
  expect(main.style.getPropertyValue("--uncut")).toBe('"wght" 400');
  await userEvent.click(screen.getByRole("button", { name: "Reset all" }));
  expect(main.style.getPropertyValue("--cut")).toBe('"wght" 400');
});

it("shows every glyph and filters them", async () => {
  await open();
  const grid = screen.getByRole("region", { name: "Glyphs" });
  expect(within(grid).getByText("3 of 3")).toBeTruthy();
  await userEvent.type(screen.getByRole("searchbox"), "&");
  expect(await within(grid).findByText("1 of 3")).toBeTruthy();
  expect(within(grid).queryByRole("button", { name: "Latin capital letter A" })).toBeNull();
});

it("shows the reason when an export name is blocked", async () => {
  const message = '"Bitter Pro" is a Reserved Font Name of the base font.';
  const calls = await open({ check_font: failure("reserved_font_name", message) });
  setWeight(650);
  await userEvent.click(screen.getByRole("button", { name: "Export font" }));
  const dialog = screen.getByRole("dialog");
  await userEvent.clear(within(dialog).getByLabelText(/Family name/));
  await userEvent.type(within(dialog).getByLabelText(/Family name/), "Bitter Pro");
  await userEvent.click(within(dialog).getByRole("button", { name: "Export font" }));
  expect(await within(dialog).findByText(message)).toBeTruthy();
  expect(calls.at(-1)!.args.recipe).toMatchObject({
    base: { id: "bitter", sha256: bitter.sha256 },
    steps: [{ op: "set_axes", location: { wght: 650 } }],
    output: { family: "Bitter Pro" },
  });
});

it("offers the attestation only after a font is rejected, and sends the answer", async () => {
  const uploaded = base({ id: "upload-1", family: "House Sans", sha256: "c".repeat(64), license: "other",
    basis: "attestation", style_class: null, axes: [] });
  const reject = failure("no_permission", "This font is not in the catalog.");
  const calls = await open({
    upload_font: (message: Uint8Array) =>
      unpack(message).details.attestation === "owner" ? uploaded : reject(),
  });
  await userEvent.click(screen.getByRole("button", { name: "Change" }));
  await userEvent.click(screen.getByRole("button", { name: "Upload a font" }));
  const dialog = screen.getByRole("dialog");
  const submit = within(dialog).getByRole<HTMLButtonElement>("button", { name: "Upload font" });
  expect(submit.disabled).toBe(true);
  expect(within(dialog).queryByRole("radio")).toBeNull();

  await userEvent.upload(within(dialog).getByLabelText(/Font file/), new File(["font ü"], "house.ttf"));
  await userEvent.upload(within(dialog).getByLabelText(/License file/), new File(["terms"], "LICENSE.txt"));
  await userEvent.click(submit);
  await within(dialog).findByText("This font is not in the catalog.");
  expect(submit.disabled).toBe(true);

  await userEvent.click(within(dialog).getByRole("radio", { name: "I own this font" }));
  await userEvent.click(submit);
  await vi.waitFor(() => expect(screen.getByRole("banner").textContent).toContain("House Sans"));
  expect(screen.queryByRole("slider", { name: "Weight" })).toBeNull();
  expect(screen.getByRole("slider", { name: "Width" })).toBeTruthy();
  const uploads = calls.filter(({ command }) => command === "upload_font").map(({ args }) => unpack(args));
  expect(uploads).toEqual([
    { details: { license_confirmed: false, attestation: null }, files: ["font ü", "terms"] },
    { details: { license_confirmed: false, attestation: "owner" }, files: ["font ü", "terms"] },
  ]);
});

it("saves a project and reopens it with the same settings", async () => {
  let stored: Project | undefined;
  await open({
    save_project: ({ draft }: { draft: ProjectDraft }) =>
      (stored = { ...draft, id: "p1", updated_at: "2026-12-21T12:00:00Z" }),
    list_projects: () => ({ items: [stored], problems: [] }),
    confirm_discard: true,
  });
  setWeight(700);
  expect(screen.getByText("Unsaved changes")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Save" }));
  expect(await screen.findByText("Saved")).toBeTruthy();

  setWeight(200);
  await userEvent.click(screen.getByRole("button", { name: "Projects" }));
  await userEvent.click(await screen.findByRole("button", { name: /Untitled project.*Bitter, saved/ }));
  await vi.waitFor(() => expect(weight().value).toBe("700"));
  expect(screen.getByText("Saved")).toBeTruthy();
});

const match = (base_id: string, distance: number): Match => ({
  base_id,
  distance,
  differences: [{ name: "vertical_stem", reference: 0.15, font: 0.2, difference: 1, confidence: 0.9, share: 1 }],
});

async function measureImage(extra = {}) {
  vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: () => "blob:image", revokeObjectURL: () => {} }));
  const calls = await open({
    analyze_reference: analysis(),
    match_bases: [match("fredoka", 0.41), match("bitter", 0.9)],
    ...extra,
  });
  await userEvent.upload(screen.getByLabelText(/Image \(PNG or JPG\)/), new File(["x"], "sign.png", { type: "image/png" }));
  await userEvent.type(screen.getByLabelText(/Text in the image/), "Hrn");
  await userEvent.click(screen.getByRole("button", { name: "Measure image" }));
  await screen.findByRole("button", { name: "Use Fredoka" });
  return calls;
}

it("measures a reference, explains gaps, and offers the closest fonts", async () => {
  await measureImage();
  const table = within(screen.getByRole("region", { name: "Measurements" }));
  expect(table.getByRole("row", { name: /Vertical stems/ }).textContent).toBe("Vertical stems15.0%90%Unknown");
  expect(table.getByRole("row", { name: /Descenders/ }).textContent).toContain("Needs p, q, g, y, or j.");
  expect(screen.getByText(/These letters touch/)).toBeTruthy();

  const matches = within(screen.getByRole("region", { name: "Closest base fonts" }));
  expect(matches.getAllByText("Thicker stems")).toHaveLength(2);
  expect(matches.getByRole<HTMLButtonElement>("button", { name: "Bitter is in use" }).disabled).toBe(true);
  await userEvent.click(matches.getByRole("button", { name: "Use Fredoka" }));
  expect(screen.getByRole("banner").textContent).toContain("Base font: Fredoka");
});

it("sends corrected letters with the image and the angle they were made for", async () => {
  const calls = await measureImage({ analyze_reference: analysis({ angle: 2.5 }) });
  await userEvent.click(screen.getByRole("button", { name: "Correct letters" }));
  const dialog = within(screen.getByRole("dialog"));
  await userEvent.click(dialog.getByRole("button", { name: "Letter rn" }));
  const input = dialog.getByLabelText("Letter in this box");
  await userEvent.clear(input);
  await userEvent.type(input, "m");
  await userEvent.click(dialog.getByRole("button", { name: "Measure again" }));
  await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  const { args } = calls.filter(({ command }) => command === "analyze_reference").at(-1)!;
  expect(unpack(args)).toEqual({
    files: ["x"],
    details: {
      text: "Hrn",
      correction: {
        angle: 2.5,
        segments: [
          { text: "H", marks: [1], line: 0 },
          { text: "m", marks: [2], line: 0 },
        ],
      },
    },
  });
});

it("shows why an image can't be used", async () => {
  const message = "No text was found in this image.";
  await open({ analyze_reference: failure("unusable_reference", message) });
  vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: () => "blob:image", revokeObjectURL: () => {} }));
  await userEvent.upload(screen.getByLabelText(/Image \(PNG or JPG\)/), new File(["x"], "a.png", { type: "image/png" }));
  await userEvent.type(screen.getByLabelText(/Text in the image/), "H");
  await userEvent.click(screen.getByRole("button", { name: "Measure image" }));
  expect(await screen.findByText(message)).toBeTruthy();
});

it("saves only the measurements of a reference with a project", async () => {
  let stored: Project | undefined;
  await measureImage({
    save_project: ({ draft }: { draft: ProjectDraft }) =>
      (stored = { ...draft, id: "p1", updated_at: "2026-12-21T12:00:00Z" }),
    list_projects: () => ({ items: [stored], problems: [] }),
  });
  await userEvent.click(screen.getByRole("button", { name: "Save" }));
  await screen.findByText("Saved");
  expect(Object.keys(stored!.reference!)).toEqual(["normalized_by", "measurements"]);

  await userEvent.click(screen.getByRole("button", { name: "Projects" }));
  await userEvent.click(await screen.findByRole("button", { name: /Untitled project.*Bitter, saved/ }));
  expect(await screen.findByText(/came from an image that is no longer open/)).toBeTruthy();
  expect(screen.getByText("Saved")).toBeTruthy();
});

const fit = (wght: number): Fit => ({
  location: { wght },
  distance: 0.1,
  start_distance: 0.6,
  differences: [{ name: "vertical_stem", reference: 0.15, font: 0.151, difference: 0.05, confidence: 0.9, share: 1 }],
  start_differences: [{ name: "vertical_stem", reference: 0.15, font: 0.12, difference: -1, confidence: 0.9, share: 1 }],
});

it("fits the sliders to the image, reports the change, and can undo it", async () => {
  const calls = await measureImage({ fit_axes: fit(630) });
  setWeight(500);
  await userEvent.click(screen.getByRole("button", { name: "Fit sliders to image" }));
  expect(await screen.findByText("Distance from the image went from 0.60 to 0.10.")).toBeTruthy();
  expect(weight().value).toBe("630");
  expect(screen.getByRole("main").style.getPropertyValue("--cut")).toBe('"wght" 630');
  const sent = calls.find(({ command }) => command === "fit_axes")!.args;
  expect(sent.base).toEqual({ id: "bitter", sha256: bitter.sha256 });
  expect(Object.keys(sent.style)).toEqual(["normalized_by", "measurements"]);

  await userEvent.click(screen.getByRole("button", { name: "Undo fit" }));
  expect(weight().value).toBe("500");
  expect(screen.queryByText(/Distance from the image/)).toBeNull();
});

it("stops describing a fit once a slider moves", async () => {
  await measureImage({ fit_axes: fit(630) });
  await userEvent.click(screen.getByRole("button", { name: "Fit sliders to image" }));
  await screen.findByText(/Distance from the image/);
  setWeight(700);
  expect(screen.queryByText(/Distance from the image/)).toBeNull();
  expect(screen.getByRole("button", { name: "Fit sliders to image" })).toBeTruthy();
});

it("ignores a fit that finishes after another base font is chosen", async () => {
  let finish = () => {};
  await measureImage({ fit_axes: () => new Promise((resolve) => (finish = () => resolve(fit(630)))) });
  await userEvent.click(screen.getByRole("button", { name: "Fit sliders to image" }));
  await userEvent.click(screen.getByRole("button", { name: "Use Fredoka" }));
  finish();
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(weight().value).toBe("400");
  await userEvent.click(screen.getByRole("button", { name: "Use Bitter" }));
  expect(weight().value).toBe("400");
});

it("offers no fit without a reference", async () => {
  await open();
  expect(screen.queryByRole("button", { name: "Fit sliders to image" })).toBeNull();
});

const edited = { edited_font: new ArrayBuffer(4) };
const setSlider = (name: string, value: number) =>
  fireEvent.change(screen.getByRole("slider", { name }), { target: { value } });
const familyOf = (name: string) => screen.getByRole("main").style.getPropertyValue(name);

it("previews the latest outline edits, building one font at a time, and compares with the base", async () => {
  const fonts = stubFontLoading();
  const calls = await open(edited);
  const built = () => calls.filter(({ command }) => command === "edited_font");
  const plain = familyOf("--base-family");
  expect(familyOf("--family")).toBe(plain);

  for (const radius of [50, 60, 70, 80]) setSlider("Corner radius", radius);
  await vi.waitFor(() => expect(built()).toHaveLength(2));
  await vi.waitFor(() => expect(familyOf("--family")).toMatch(/^edited-/));
  expect(familyOf("--base-family")).toBe(plain);

  expect(built().map(({ args }) => args.recipe.steps.at(-1).corners)).toEqual([50, 80]);
  expect(built()[1]!.args.recipe.steps).toEqual([
    { op: "set_axes", location: { wght: 400 } },
    { op: "round", corners: 80, terminals: 0 },
  ]);

  await userEvent.click(screen.getByRole("button", { name: "Reset all" }));
  expect(familyOf("--family")).toBe(plain);
  // The base font and the edited font from the last change.
  expect(fonts.size).toBeLessThanOrEqual(2);
});

it("says why an edit can't be shown and keeps the base font on screen", async () => {
  const message = "This edit needs the letters H, x, d, and p.";
  await open({ edited_font: failure("cannot_edit", message) });
  setSlider("Width", 90);
  expect(await screen.findByText(message)).toBeTruthy();
  expect(familyOf("--family")).toBe(familyOf("--base-family"));
});

it("saves outline edits with a project and restores them", async () => {
  let stored: Project | undefined;
  await open({
    ...edited,
    save_project: ({ draft }: { draft: ProjectDraft }) =>
      (stored = { ...draft, id: "p1", updated_at: "2026-12-21T12:00:00Z" }),
    list_projects: () => ({ items: [stored], problems: [] }),
    confirm_discard: true,
  });
  setSlider("Slant", -9);
  await userEvent.click(screen.getByRole("button", { name: "Save" }));
  await screen.findByText("Saved");
  expect(stored!.recipe.steps.at(-1)).toEqual({ op: "slant", degrees: -9 });
  setSlider("Slant", 4);
  await userEvent.click(screen.getByRole("button", { name: "Projects" }));
  await userEvent.click(await screen.findByRole("button", { name: /Untitled project.*Bitter, saved/ }));
  const slant = screen.getByRole<HTMLInputElement>("slider", { name: "Slant" });
  await vi.waitFor(() => expect(slant.value).toBe("-9"));
  expect(screen.getByText("Saved")).toBeTruthy();
});

const finding = (overrides: Partial<Finding>): Finding => ({
  severity: "warning",
  title: "Kerned figures",
  detail: "Columns of numbers may not line up.",
  source: "Fontspector",
  in_base: false,
  ...overrides,
});

async function openExport(report: CheckReport, path: string | null = "C:\\Fonts\\Quillmark-Regular.zip") {
  const calls = await open({ check_font: report, export_font: path });
  await userEvent.click(screen.getByRole("button", { name: "Export font" }));
  const exported = () => calls.some(({ command }) => command === "export_font");
  return { dialog: within(screen.getByRole("dialog")), exported };
}

it("does not export a font that fails a check", async () => {
  const error = finding({ severity: "error", title: "Closed counters", source: "FontRipper" });
  const { dialog, exported } = await openExport({ blocked: true, findings: [error, finding({})] });
  await userEvent.click(dialog.getByRole("button", { name: "Export font" }));
  expect(await dialog.findByText("This font can't be exported until these problems are fixed.")).toBeTruthy();
  expect(dialog.getByText("Closed counters")).toBeTruthy();
  expect(dialog.getByText("Warnings (1)")).toBeTruthy();
  expect(exported()).toBe(false);

  await userEvent.type(dialog.getByLabelText(/Family name/), "x");
  expect(dialog.queryByText("Closed counters")).toBeNull();
});

it("exports with warnings and separates the ones that the base font already has", async () => {
  const { dialog, exported } = await openExport({
    blocked: false,
    findings: [finding({}), finding({ title: "Missing case pairs", in_base: true })],
  });
  await userEvent.click(dialog.getByRole("button", { name: "Check font" }));
  expect(await dialog.findByText("No problems that block the export.")).toBeTruthy();
  expect(dialog.getByText("Problems that Bitter already has (1)")).toBeTruthy();
  expect(exported()).toBe(false);

  await userEvent.click(dialog.getByRole("button", { name: "Export font" }));
  expect(await dialog.findByText("Exported to C:\\Fonts\\Quillmark-Regular.zip")).toBeTruthy();
  expect(exported()).toBe(true);
});

it("claims no export when the user cancels the save dialog", async () => {
  const { dialog, exported } = await openExport({ blocked: false, findings: [] }, null);
  const button = dialog.getByRole<HTMLButtonElement>("button", { name: "Export font" });
  await userEvent.click(button);
  await vi.waitFor(() => expect(exported()).toBe(true));
  await vi.waitFor(() => expect(button.disabled).toBe(false));
  expect(dialog.queryByText(/Exported/)).toBeNull();
});

it("keeps unsaved changes when the user decides not to discard them", async () => {
  let answer = false;
  const calls = await open({ confirm_discard: () => answer, list_projects: { items: [], problems: [] } });
  const asked = () => calls.filter(({ command }) => command === "confirm_discard").length;
  const startNew = async () => userEvent.click(await screen.findByRole("button", { name: "New project" }));
  setWeight(700);
  await userEvent.click(screen.getByRole("button", { name: "Projects" }));
  await startNew();
  expect([asked(), weight().value]).toEqual([1, "700"]);
  answer = true;
  await startNew();
  await vi.waitFor(() => expect(weight().value).toBe("400"));
  expect(screen.queryByText("Unsaved changes")).toBeNull();
});

it("closes at once without changes, and asks first with unsaved ones", async () => {
  let answer = false;
  const calls = await open({ confirm_discard: () => answer, "plugin:window|destroy": null });
  const count = (name: string) => calls.filter(({ command }) => command === name).length;
  const close = async () => {
    await emit("tauri://close-requested");
    await new Promise((resolve) => setTimeout(resolve, 20));
    return [count("confirm_discard"), count("plugin:window|destroy")];
  };
  expect(await close()).toEqual([0, 1]);
  setWeight(700);
  expect(await close()).toEqual([1, 1]);
  answer = true;
  expect(await close()).toEqual([2, 2]);
});

it("reports stored files that can't be read", async () => {
  await open({
    list_bases: { items: [bitter], problems: ["The added font a.json can't be used."] },
    list_projects: { items: [], problems: ["The project b.json can't be read."] },
  });
  await userEvent.click(screen.getByRole("button", { name: "Change" }));
  expect(screen.getByText("The added font a.json can't be used.")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Projects" }));
  expect(await screen.findByText("The project b.json can't be read.")).toBeTruthy();
});

it("says why it can't start", async () => {
  stubApp({ list_bases: failure("library", "FontRipper can't use its folder on this PC.") });
  render(<App />);
  expect(await screen.findByText("FontRipper can't use its folder on this PC.")).toBeTruthy();
});
