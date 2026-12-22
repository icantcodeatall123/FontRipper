import type { Axis, Base, Location } from "../api/types";
import { axisControl, isAtStart, startLocation } from "../state/axes";
import { type Edits, editControls, isUnedited, NO_EDITS } from "../state/edits";
import { ShapeSlider } from "./ShapeSlider";

export interface Shape {
  location: Location;
  edits: Edits;
}

interface Props {
  base: Base;
  shape: Shape;
  onChange: (shape: Shape) => void;
}

export const startShape = (base: Base): Shape => ({ location: startLocation(base), edits: NO_EDITS });

export function ShapePanel({ base, shape, onChange }: Props) {
  const { location, edits } = shape;
  const slider = (axis: Axis) => (
    <ShapeSlider
      key={`${base.id}-${axis.tag}`}
      {...axisControl(axis)}
      min={axis.min}
      max={axis.max}
      start={axis.start}
      value={location[axis.tag] ?? axis.start}
      onChange={(value) => onChange({ edits, location: { ...location, [axis.tag]: value } })}
    />
  );
  const main = base.axes.filter((axis) => !axisControl(axis).fine);
  const fine = base.axes.filter((axis) => axisControl(axis).fine);
  return (
    <section className="panel" aria-labelledby="shape-heading">
      <div className="panel-head">
        <h2 id="shape-heading">Shape</h2>
        <button
          type="button"
          className="quiet"
          disabled={isAtStart(base, location) && isUnedited(edits)}
          onClick={() => onChange(startShape(base))}
        >
          Reset all
        </button>
      </div>
      {main.map(slider)}
      {fine.length > 0 && (
        <details>
          <summary>Fine adjustments</summary>
          {fine.map(slider)}
        </details>
      )}
      <h3 className="edits-heading">Outline edits</h3>
      <p className="note edits-note">These reshape the letters directly, because this font has no axis for them.</p>
      {editControls(base).map((control) => (
        <ShapeSlider
          key={`${base.id}-${control.name}`}
          label={control.label}
          hint={"hint" in control ? control.hint : undefined}
          min={control.min}
          max={control.max}
          start={control.start}
          step={1}
          value={edits[control.name]}
          onChange={(value) => onChange({ location, edits: { ...edits, [control.name]: value } })}
        />
      ))}
    </section>
  );
}
