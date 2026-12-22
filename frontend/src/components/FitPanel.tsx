import { useEffect, useRef, useState } from "react";

import { fitAxes } from "../api/client";
import type { Base, Fit, Location, ReferenceStyle } from "../api/types";
import { describeDifferences, formatValue, labelOf } from "../state/measures";

interface Props {
  base: Base;
  style: ReferenceStyle;
  location: Location;
  onChange: (location: Location) => void;
}

const sameLocation = (a: Location, b: Location) => Object.keys(b).every((tag) => a[tag] === b[tag]);

/** Give this a key for the base and style, because a result only describes the pair it was made for. */
export function FitPanel({ base, style, location, onChange }: Props) {
  const [result, setResult] = useState<{ fit: Fit; before: Location; after: Location } | null>(null);
  const [status, setStatus] = useState<{ busy?: boolean; error?: string }>({});
  const latest = useRef(location);
  latest.current = location;
  const open = useRef(true);
  useEffect(() => {
    open.current = true;
    return () => {
      open.current = false;
    };
  }, []);

  const run = async () => {
    setStatus({ busy: true });
    try {
      const fit = await fitAxes(base, style);
      // A fit takes seconds. Its result must not move the sliders of a font or reference chosen since.
      if (!open.current) return;
      const before = latest.current;
      const after = { ...before, ...fit.location };
      setResult({ fit, before, after });
      setStatus({});
      onChange(after);
    } catch (reason) {
      if (open.current) setStatus({ error: (reason as Error).message });
    }
  };

  const shown = result && sameLocation(location, result.after) ? result : null;
  const starting = new Map(shown?.fit.start_differences.map((d) => [d.name, d.font]));

  return (
    <section className="panel" aria-labelledby="fit-heading">
      <div className="panel-head">
        <h2 id="fit-heading">Fit to image</h2>
        {shown && (
          <button type="button" className="quiet" onClick={() => onChange(shown.before)}>
            Undo fit
          </button>
        )}
      </div>
      {base.axes.length === 0 ? (
        <p className="note">This font has no variable axes, so it can't be fitted.</p>
      ) : (
        <>
          {!shown && (
            <p className="note">
              Moves the sliders to the values closest to the image's measurements.
            </p>
          )}
          <div role="status">
            {shown && (
              <>
                <p>
                  {shown.fit.distance < shown.fit.start_distance - 0.005
                    ? `Distance from the image went from ${shown.fit.start_distance.toFixed(2)} to ${shown.fit.distance.toFixed(2)}.`
                    : "This font's sliders can't bring it any closer to the image."}
                </p>
                <p className="note">Compared with the image: {lowerFirst(describeDifferences(shown.fit.differences))}.</p>
              </>
            )}
          </div>
          {shown && (
            <details>
              <summary>Measurements before and after</summary>
              <table className="measurements">
                <thead>
                  <tr>
                    <td />
                    <th scope="col">Image</th>
                    <th scope="col" className="of-base">
                      Base
                    </th>
                    <th scope="col">Fitted</th>
                  </tr>
                </thead>
                <tbody>
                  {shown.fit.differences.map((d) => (
                    <tr key={d.name}>
                      <th scope="row">{labelOf(d.name)}</th>
                      <td>{formatValue(d.name, d.reference)}</td>
                      <td className="of-base">{formatValue(d.name, starting.get(d.name)!)}</td>
                      <td>{formatValue(d.name, d.font)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </details>
          )}
          {!shown && (
            <button type="button" className="fit" disabled={status.busy} onClick={run}>
              {status.busy ? "Fitting…" : "Fit sliders to image"}
            </button>
          )}
          <div role="alert">{status.error && <p className="error">{status.error}</p>}</div>
        </>
      )}
    </section>
  );
}

const lowerFirst = (text: string) => text[0]!.toLowerCase() + text.slice(1);
