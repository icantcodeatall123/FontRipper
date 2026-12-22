import { type CSSProperties, useId, useState } from "react";

interface Props {
  label: string;
  hint?: string | undefined;
  min: number;
  max: number;
  /** The value that means "unchanged". */
  start: number;
  step: number;
  value: number;
  onChange: (value: number) => void;
}

export function ShapeSlider({ label, hint, min, max, start, step, value, onChange }: Props) {
  const id = useId();
  const [typed, setTyped] = useState<string | null>(null);
  const fraction = (v: number) => (v - min) / (max - min);

  const commit = () => {
    const parsed = Number(typed);
    if (typed?.trim() && Number.isFinite(parsed)) onChange(Math.min(max, Math.max(min, parsed)));
    setTyped(null);
  };

  const track = {
    "--from": fraction(Math.min(value, start)),
    "--to": fraction(Math.max(value, start)),
    "--start": `${100 * fraction(start)}%`,
  } as CSSProperties;

  return (
    <div className="axis">
      <label htmlFor={id}>{label}</label>
      {value !== start && (
        <button type="button" className="quiet reset" aria-label={`Reset ${label}`} onClick={() => onChange(start)}>
          Reset
        </button>
      )}
      <input
        type="text"
        inputMode="decimal"
        className="number"
        aria-label={`${label} value`}
        value={typed ?? String(value)}
        onChange={(event) => setTyped(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
          if (event.key === "Escape") setTyped(null);
        }}
      />
      <input
        id={id}
        type="range"
        min={min}
        max={max}
        // A step grid starts at the minimum, so a fractional start value would otherwise be unreachable.
        step={Number.isInteger((start - min) / step) ? step : "any"}
        value={value}
        style={track}
        aria-describedby={hint && `${id}-hint`}
        onChange={(event) => onChange(event.target.valueAsNumber)}
      />
      {hint && (
        <p id={`${id}-hint`} className="note">
          {hint}
        </p>
      )}
    </div>
  );
}
