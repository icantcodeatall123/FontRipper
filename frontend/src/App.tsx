import { type CSSProperties, useEffect, useMemo, useState } from "react";

import { confirmDiscard, listBases, saveProject } from "./api/client";
import type { Base, LicenseId, Listing, OutputName, Project, ProjectDraft, ReferenceStyle } from "./api/types";
import { BasePicker } from "./components/BasePicker";
import { ExportDialog } from "./components/ExportDialog";
import { FitPanel } from "./components/FitPanel";
import { GlyphGrid } from "./components/GlyphGrid";
import { LicenseDialog } from "./components/LicenseDialog";
import { MatchesPanel } from "./components/MatchesPanel";
import { MeasurementsPanel } from "./components/MeasurementsPanel";
import { PreviewBoard } from "./components/PreviewBoard";
import { ProjectsDialog } from "./components/ProjectsDialog";
import { ReferencePanel } from "./components/ReferencePanel";
import { type Shape, ShapePanel, startShape } from "./components/ShapePanel";
import { UploadDialog } from "./components/UploadDialog";
import { locationFromRecipe, startLocation, toRecipe, variationSettings } from "./state/axes";
import { editsFromRecipe, isUnedited } from "./state/edits";
import { cssFamily, useBaseFont } from "./state/useBaseFont";
import { useCloseGuard } from "./state/useCloseGuard";
import { useEditedFont } from "./state/useEditedFont";

const LICENSE_NAMES: Record<LicenseId, string> = {
  "OFL-1.1": "SIL Open Font License 1.1",
  "Apache-2.0": "Apache License 2.0",
  other: "Used on your statement of rights",
};

const NEW_OUTPUT: OutputName = { family: "Untitled", style: "Regular", version: "1.000" };
const NEW_NAME = "Untitled project";

export function App() {
  const [bases, setBases] = useState<Listing<Base> | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    listBases().then(setBases, (reason: Error) => setError(reason.message));
  }, []);

  if (error) return <p className="splash error">{error}</p>;
  if (!bases) return <p className="splash">Loading fonts…</p>;
  const add = (base: Base) => setBases({ ...bases, items: [...bases.items.filter((b) => b.id !== base.id), base] });
  return <Editor bases={bases.items} problems={bases.problems} onBaseAdded={add} />;
}

type OpenDialog = "upload" | "export" | "projects" | "license" | null;

interface EditorProps {
  bases: Base[];
  problems: string[];
  onBaseAdded: (base: Base) => void;
}

function Editor({ bases, problems, onBaseAdded }: EditorProps) {
  const [baseId, setBaseId] = useState(bases[0]!.id);
  // Kept per base, so trying another font does not discard the adjustments made to this one.
  const [shapes, setShapes] = useState<Record<string, Shape>>({});
  const [output, setOutput] = useState(NEW_OUTPUT);
  const [reference, setReference] = useState<ReferenceStyle | null>(null);
  // Changing this remounts the reference panel, which drops the image that belonged to the previous project.
  const [session, setSession] = useState(0);
  const [project, setProject] = useState<{ id: string | null; name: string }>({ id: null, name: NEW_NAME });
  const [saved, setSaved] = useState<string | null>(null);
  const [saveState, setSaveState] = useState<{ busy?: boolean; error?: string }>({});
  const [dialog, setDialog] = useState<OpenDialog>(null);

  const [text, setText] = useState("Hamburgefonstiv\nRag & Quill 0123");
  const [size, setSize] = useState(84);
  const [compare, setCompare] = useState(false);
  const [guides, setGuides] = useState(true);

  const base = bases.find((candidate) => candidate.id === baseId)!;
  const shape = useMemo(() => shapes[base.id] ?? startShape(base), [shapes, base]);
  const setShape = (next: Shape) => setShapes((all) => ({ ...all, [base.id]: next }));
  const fontStatus = useBaseFont(base);

  const recipe = useMemo(() => toRecipe(base, shape.location, shape.edits, output), [base, shape, output]);
  const steps = isUnedited(shape.edits) ? null : recipe.steps;
  const edited = useEditedFont(base, steps);
  const snapshot = (draft: ProjectDraft) => JSON.stringify([draft.name, draft.recipe, draft.reference]);
  const current = snapshot({ name: project.name, recipe, reference });
  const [pristine, setPristine] = useState(current);
  const unsaved = current !== (saved ?? pristine);
  useCloseGuard(unsaved);

  const save = async () => {
    setSaveState({ busy: true });
    try {
      const result = await saveProject({ name: project.name.trim() || NEW_NAME, recipe, reference }, project.id);
      setProject({ id: result.id, name: result.name });
      setSaved(snapshot({ name: result.name, recipe, reference }));
      setSaveState({});
    } catch (reason) {
      setSaveState({ error: (reason as Error).message });
    }
  };

  const mayDiscard = async () => !unsaved || confirmDiscard();

  const openProject = async (opened: Project) => {
    const openedBase = bases.find((candidate) => candidate.id === opened.recipe.base.id);
    if (!openedBase || !(await mayDiscard())) return;
    const { recipe: stored } = opened;
    const openedShape = { location: locationFromRecipe(openedBase, stored), edits: editsFromRecipe(stored) };
    setBaseId(openedBase.id);
    setShapes({ [openedBase.id]: openedShape });
    setOutput(stored.output);
    setProject({ id: opened.id, name: opened.name });
    setReference(opened.reference);
    setSession(session + 1);
    const openedRecipe = toRecipe(openedBase, openedShape.location, openedShape.edits, stored.output);
    setSaved(snapshot({ name: opened.name, recipe: openedRecipe, reference: opened.reference }));
    setSaveState({});
    setDialog(null);
  };

  const newProject = async () => {
    if (!(await mayDiscard())) return;
    setShapes({});
    setOutput(NEW_OUTPUT);
    setProject({ id: null, name: NEW_NAME });
    setSaved(null);
    setReference(null);
    setSession(session + 1);
    const { location, edits } = startShape(base);
    setPristine(
      snapshot({ name: NEW_NAME, recipe: toRecipe(base, location, edits, NEW_OUTPUT), reference: null }),
    );
    setSaveState({});
    setDialog(null);
  };

  const settings = {
    "--base-family": cssFamily(base),
    "--family": edited.family ?? cssFamily(base),
    "--cut": variationSettings(shape.location),
    "--uncut": variationSettings(startLocation(base)),
  } as CSSProperties;

  return (
    <div className="app">
      <header className="top">
        <h1>FontRipper</h1>
        <div className="project-bar">
          <input
            type="text"
            className="project-name"
            aria-label="Project name"
            maxLength={80}
            value={project.name}
            onChange={(event) => setProject({ ...project, name: event.target.value })}
          />
          <button type="button" onClick={save} disabled={saveState.busy || (!unsaved && project.id !== null)}>
            Save
          </button>
          <button type="button" onClick={() => setDialog("projects")}>
            Projects
          </button>
          <span role="status" className={saveState.error ? "error" : "note"}>
            {saveState.error ?? (unsaved ? "Unsaved changes" : project.id ? "Saved" : "")}
          </span>
        </div>
        <p className="provenance">
          Base font: <strong>{base.family}</strong>
          <button type="button" className="quiet" onClick={() => setDialog("license")}>
            {LICENSE_NAMES[base.license]}
          </button>
        </p>
      </header>

      <main className="center" style={settings}>
        <div className="toolbar">
          <label>
            Size
            <input
              type="range"
              min={12}
              max={300}
              value={size}
              onChange={(event) => setSize(event.target.valueAsNumber)}
            />
            <output>{size} px</output>
          </label>
          <label>
            <input type="checkbox" checked={guides} onChange={(event) => setGuides(event.target.checked)} />
            Base font guides
          </label>
          <label>
            <input type="checkbox" checked={compare} onChange={(event) => setCompare(event.target.checked)} />
            Compare with base
          </label>
          {compare && (
            <ul className="key">
              <li className="key-base">Base only</li>
              <li className="key-both">Both</li>
              <li className="key-yours">Yours only</li>
            </ul>
          )}
        </div>
        {fontStatus === "ready" ? (
          <>
            <div role="alert">{edited.error && <p className="error board-error">{edited.error}</p>}</div>
            <PreviewBoard
              base={base}
              text={text}
              onTextChange={setText}
              size={size}
              compare={compare}
              guides={guides}
            />
            <GlyphGrid base={base} compare={compare} />
          </>
        ) : (
          <div className="board board-empty">
            {fontStatus === "loading" ? (
              <p>Loading {base.family}…</p>
            ) : (
              <p className="error">{base.family} couldn't be loaded. Choose another base font.</p>
            )}
          </div>
        )}
      </main>

      <aside className="left" aria-label="Reference and measurements">
        <ReferencePanel key={session} style={reference} onChange={setReference} />
        {reference && (
          <MatchesPanel
            style={reference}
            bases={bases}
            selected={base}
            onSelect={(next) => setBaseId(next.id)}
          />
        )}
        <MeasurementsPanel base={base} reference={reference} />
      </aside>

      <aside className="right" aria-label="Font controls">
        <BasePicker
          bases={bases}
          problems={problems}
          selected={base}
          onSelect={(next) => setBaseId(next.id)}
          onUpload={() => setDialog("upload")}
        />
        {reference?.normalized_by && (
          <FitPanel
            key={`${base.id} ${JSON.stringify(reference)}`}
            base={base}
            style={reference}
            location={shape.location}
            onChange={(location) => setShape({ ...shape, location })}
          />
        )}
        <ShapePanel base={base} shape={shape} onChange={setShape} />
        <button type="button" className="primary export" onClick={() => setDialog("export")}>
          Export font
        </button>
      </aside>

      {dialog === "upload" && (
        <UploadDialog
          onClose={() => setDialog(null)}
          onUploaded={(added) => {
            onBaseAdded(added);
            setBaseId(added.id);
            setDialog(null);
          }}
        />
      )}
      {dialog === "export" && (
        <ExportDialog
          base={base}
          output={output}
          onOutputChange={setOutput}
          recipe={recipe}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === "projects" && (
        <ProjectsDialog
          bases={bases}
          currentId={project.id}
          onOpen={openProject}
          onDeleted={(id) => {
            if (id !== project.id) return;
            setProject({ ...project, id: null });
            setSaved(null);
            setPristine("");
          }}
          onNew={newProject}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === "license" && <LicenseDialog base={base} onClose={() => setDialog(null)} />}
    </div>
  );
}
