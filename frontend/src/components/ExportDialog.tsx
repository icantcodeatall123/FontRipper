import { type FormEvent, useState } from "react";

import { checkFont, exportFont } from "../api/client";
import type { Base, CheckReport, OutputName, Recipe } from "../api/types";
import { CheckResults } from "./CheckResults";
import { Dialog } from "./Dialog";

interface Props {
  base: Base;
  output: OutputName;
  onOutputChange: (output: OutputName) => void;
  recipe: Recipe;
  onClose: () => void;
}

export function ExportDialog({ base, output, onOutputChange, recipe, onClose }: Props) {
  const [state, setState] = useState<{ busy?: "checking" | "exporting"; error?: string; done?: string }>({});
  const [report, setReport] = useState<CheckReport | null>(null);

  const change = (field: keyof OutputName) => (event: { target: { value: string } }) => {
    onOutputChange({ ...output, [field]: event.target.value });
    setState({});
    setReport(null);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    // Only the button that was pressed says whether to stop after the checks.
    const checkOnly = (event.nativeEvent as SubmitEvent).submitter?.getAttribute("value") === "check";
    setState({ busy: "checking" });
    try {
      const checked = await checkFont(recipe);
      setReport(checked);
      if (checkOnly || checked.blocked) return setState({});
      setState({ busy: "exporting" });
      const path = await exportFont(recipe);
      setState(path ? { done: path } : {});
    } catch (error) {
      setState({ error: (error as Error).message });
    }
  };

  const blocked = [...new Set([...base.reserved_font_names, base.family, ...base.trademarks])];

  return (
    <Dialog title="Export font" onClose={onClose}>
      <form onSubmit={submit}>
        {/* A change during the checks would leave their result describing another font. */}
        <fieldset disabled={!!state.busy}>
          <label className="field">
            Family name
            <input type="text" required maxLength={40} value={output.family} onChange={change("family")} />
            <span className="note">Can't include {blocked.map((name) => `“${name}”`).join(", ")}.</span>
          </label>
          <div className="field-row">
            <label className="field">
              Style
              <input type="text" required maxLength={20} value={output.style} onChange={change("style")} />
            </label>
            <label className="field">
              Version
              <input
                type="text"
                required
                pattern="\d{1,3}\.\d{3}"
                title="A number with three decimals, such as 1.000"
                value={output.version}
                onChange={change("version")}
              />
            </label>
          </div>
        </fieldset>
        <p className="note">
          The ZIP contains TTF and WOFF2 fonts, {base.license_file}, FONTLOG.txt, and the recipe.
        </p>
        {report && <CheckResults report={report} baseFamily={base.family} />}
        <div role="alert">{state.error && <p className="error">{state.error}</p>}</div>
        <p role="status" className="export-status">
          {state.done && `Exported to ${state.done}`}
          {state.busy === "checking" && "Checking the font. This can take a few seconds."}
        </p>
        <footer className="dialog-foot">
          <button type="submit" value="check" disabled={!!state.busy}>
            {state.busy === "checking" ? "Checking…" : "Check font"}
          </button>
          <button type="submit" value="export" className="primary" disabled={!!state.busy}>
            {state.busy === "exporting" ? "Exporting…" : "Export font"}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}
