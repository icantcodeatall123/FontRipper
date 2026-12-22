import type { Base, ReferenceStyle } from "../api/types";
import { baseValue, formatValue, labelOf, MEASUREMENT_NAMES } from "../state/measures";

interface Props {
  base: Base;
  reference: ReferenceStyle | null;
}

export function MeasurementsPanel({ base, reference }: Props) {
  const unit = reference?.normalized_by ?? "cap_height";
  if (!base.measurements && !reference) {
    return (
      <section className="panel" aria-labelledby="measurements-heading">
        <h2 id="measurements-heading">Measurements</h2>
        <p className="note">This font can't be measured because it lacks some basic Latin letters.</p>
      </section>
    );
  }
  return (
    <section className="panel" aria-labelledby="measurements-heading">
      <h2 id="measurements-heading">Measurements</h2>
      <p className="note">
        {unit === "cap_height"
          ? "Sizes are relative to cap height."
          : "The image has no capitals, so sizes are relative to x-height and less certain."}{" "}
        Base values are from before your changes.
      </p>
      <table className="measurements">
        <thead>
          <tr>
            <td />
            {reference && (
              <>
                <th scope="col">Image</th>
                <th scope="col">Confidence</th>
              </>
            )}
            <th scope="col" className="of-base">
              Base
            </th>
          </tr>
        </thead>
        <tbody>
          {MEASUREMENT_NAMES.map((name) => {
            const measured = reference?.measurements[name];
            return (
              <tr key={name}>
                <th scope="row">{labelOf(name)}</th>
                {measured &&
                  (measured.value === null ? (
                    <td colSpan={2} className="missing">
                      {measured.missing}
                    </td>
                  ) : (
                    <>
                      <td>{formatValue(name, measured.value)}</td>
                      <td className={measured.confidence < 0.5 ? "unsure" : undefined}>
                        {Math.round(measured.confidence * 100)}%
                      </td>
                    </>
                  ))}
                <td className="of-base">
                  {base.measurements ? formatValue(name, baseValue(base.measurements, name, unit)) : "Unknown"}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}
