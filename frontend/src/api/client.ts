import { invoke } from "@tauri-apps/api/core";

import type {
  Analysis,
  Attestation,
  Base,
  CheckReport,
  Fit,
  Glyph,
  LetterSegment,
  Listing,
  Match,
  Project,
  ProjectDraft,
  Recipe,
  ReferenceStyle,
  Step,
} from "./types";

export class ApiError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

async function call<T>(command: string, args?: Record<string, unknown> | Uint8Array): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (reason) {
    // The app's own errors carry a code and message. Tauri reports malformed calls as plain text.
    const { code = "unexpected", message = String(reason) } = (reason ?? {}) as Partial<ApiError>;
    throw new ApiError(code, message);
  }
}

/** Must match payload.rs: the length of the header, the header as JSON, and the files. */
async function withFiles(details: unknown, files: File[]): Promise<Uint8Array> {
  const header = new TextEncoder().encode(JSON.stringify({ details, sizes: files.map((file) => file.size) }));
  const length = new DataView(new ArrayBuffer(4));
  length.setUint32(0, header.length, true);
  try {
    return new Uint8Array(await new Blob([length, header, ...files]).arrayBuffer());
  } catch {
    // The file was moved, deleted, or changed after it was chosen.
    throw new ApiError("unreadable_file", "The file can no longer be read. Choose it again.");
  }
}

export const listBases = () => call<Listing<Base>>("list_bases");
export const listGlyphs = (base: Base) => call<Glyph[]>("list_glyphs", { id: base.id });
export const licenseText = (base: Base) => call<string>("license_text", { id: base.id });
export const baseFont = (base: Base) => call<ArrayBuffer>("base_font", { id: base.id });

export interface Upload {
  font: File;
  licenseFile?: File | undefined;
  licenseConfirmed?: boolean;
  attestation?: Attestation | undefined;
}

export async function uploadFont({ font, licenseFile, licenseConfirmed, attestation }: Upload): Promise<Base> {
  const statement = { license_confirmed: licenseConfirmed ?? false, attestation: attestation ?? null };
  return call("upload_font", await withFiles(statement, licenseFile ? [font, licenseFile] : [font]));
}

export async function analyzeReference(
  image: File,
  text: string,
  correction?: { angle: number; segments: LetterSegment[] },
): Promise<Analysis> {
  return call("analyze_reference", await withFiles({ text, correction: correction ?? null }, [image]));
}

export const matchBases = (style: ReferenceStyle) => call<Match[]>("match_bases", { style });

export const fitAxes = (base: Base, style: ReferenceStyle) =>
  call<Fit>("fit_axes", { base: { id: base.id, sha256: base.sha256 }, style });

export function editedFont(base: Base, steps: Step[]): Promise<ArrayBuffer> {
  const recipe: Recipe = {
    schema_version: 1,
    base: { id: base.id, sha256: base.sha256 },
    steps,
    output: { family: "Preview", style: "Regular", version: "1.000" },
  };
  return call("edited_font", { recipe });
}

export const checkFont = (recipe: Recipe) => call<CheckReport>("check_font", { recipe });
/** Asks where to save the ZIP file. Resolves to its path, or null if the user cancels. */
export const exportFont = (recipe: Recipe) => call<string | null>("export_font", { recipe });

export const listProjects = () => call<Listing<Project>>("list_projects");
export const saveProject = (draft: ProjectDraft, id: string | null) => call<Project>("save_project", { draft, id });
export const deleteProject = (id: string) => call<void>("delete_project", { id });
/** Resolves to true if the user agrees to lose their changes. */
export const confirmDiscard = () => call<boolean>("confirm_discard");
