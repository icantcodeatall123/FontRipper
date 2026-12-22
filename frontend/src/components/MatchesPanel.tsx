import { useEffect, useState } from "react";

import { matchBases } from "../api/client";
import type { Base, Match, ReferenceStyle } from "../api/types";
import { describeDifferences, formatValue, labelOf } from "../state/measures";
import { FontName } from "./FontName";

interface Props {
  style: ReferenceStyle;
  bases: Base[];
  selected: Base;
  onSelect: (base: Base) => void;
}

export function MatchesPanel({ style, bases, selected, onSelect }: Props) {
  const [matches, setMatches] = useState<Match[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    setError(null);
    matchBases(style).then(
      (found) => current && setMatches(found),
      (reason: Error) => current && setError(reason.message),
    );
    return () => {
      current = false;
    };
  }, [style]);

  return (
    <section className="panel" aria-labelledby="matches-heading">
      <h2 id="matches-heading">Closest base fonts</h2>
      {error && <p className="error">{error}</p>}
      {!error && !matches && <p className="note">Comparing fonts…</p>}
      {!error && matches?.length === 0 && (
        <p className="note">Nothing could be measured, so there is nothing to compare. Try an image with more letters.</p>
      )}
      {!error && matches && matches.length > 0 && (
        <>
          <p className="note">A distance of 0 is an exact match. Less certain measurements count for less.</p>
          <ol className="matches">
            {matches.map((match) => {
              const base = bases.find((candidate) => candidate.id === match.base_id);
              if (!base) return null;
              return (
                <li key={base.id}>
                  <div className="match-head">
                    <FontName base={base} />
                    <button
                      type="button"
                      disabled={base.id === selected.id}
                      aria-label={base.id === selected.id ? `${base.family} is in use` : `Use ${base.family}`}
                      onClick={() => onSelect(base)}
                    >
                      {base.id === selected.id ? "In use" : "Use"}
                    </button>
                  </div>
                  <p>{describeDifferences(match.differences)}</p>
                  <details>
                    <summary>Distance {match.distance.toFixed(2)}</summary>
                    <table className="measurements">
                      <thead>
                        <tr>
                          <td />
                          <th scope="col">Image</th>
                          <th scope="col" className="of-base">
                            Font
                          </th>
                          <th scope="col">Share</th>
                        </tr>
                      </thead>
                      <tbody>
                        {match.differences.map((d) => (
                          <tr key={d.name}>
                            <th scope="row">{labelOf(d.name)}</th>
                            <td>{formatValue(d.name, d.reference)}</td>
                            <td className="of-base">{formatValue(d.name, d.font)}</td>
                            <td>{Math.round(d.share * 100)}%</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </details>
                </li>
              );
            })}
          </ol>
        </>
      )}
    </section>
  );
}
