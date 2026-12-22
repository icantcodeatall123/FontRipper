import { useState } from "react";

import type { Base } from "../api/types";
import { FontName } from "./FontName";

const GROUPS: [string, (base: Base) => boolean][] = [
  ["Sans", (base) => base.style_class === "sans"],
  ["Serif", (base) => base.style_class === "serif"],
  ["Slab", (base) => base.style_class === "slab"],
  ["Mono", (base) => base.style_class === "mono"],
  ["Rounded", (base) => base.style_class === "rounded"],
  ["Your uploads", (base) => base.style_class === null],
];

interface Props {
  bases: Base[];
  problems: string[];
  selected: Base;
  onSelect: (base: Base) => void;
  onUpload: () => void;
}

export function BasePicker({ bases, problems, selected, onSelect, onUpload }: Props) {
  const [open, setOpen] = useState(false);
  return (
    <section className="panel" aria-labelledby="base-heading">
      <div className="panel-head">
        <h2 id="base-heading">Base font</h2>
        <button type="button" className="quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "Done" : "Change"}
        </button>
      </div>
      {!open && (
        <p className="current-base">
          <FontName base={selected} />
        </p>
      )}
      {open && (
        <>
          {GROUPS.map(([label, belongs]) => {
            const members = bases.filter(belongs);
            return (
              members.length > 0 && (
                <fieldset key={label} className="base-group">
                  <legend>{label}</legend>
                  {members.map((base) => (
                    <label key={base.id}>
                      <input
                        type="radio"
                        name="base"
                        checked={base.id === selected.id}
                        onChange={() => onSelect(base)}
                      />
                      <FontName base={base} />
                    </label>
                  ))}
                </fieldset>
              )
            );
          })}
          {problems.map((problem) => (
            <p key={problem} className="warning">
              {problem}
            </p>
          ))}
          <button type="button" onClick={onUpload}>
            Upload a font
          </button>
        </>
      )}
    </section>
  );
}
