import { type KeyboardEvent, memo, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";

import { listGlyphs } from "../api/client";
import type { Base, Glyph } from "../api/types";

/** The preview font maps glyph N to this code point plus N. Must match GLYPH_CODE_BASE in preview.rs. */
const GLYPH_CODE_BASE = 0xf0000;

const GROUP_ORDER = [
  "Uppercase",
  "Lowercase",
  "Figures",
  "Punctuation and symbols",
  "Marks",
  "Other letters",
  "Alternates and unencoded",
];

const glyphText = (glyph: Glyph) => String.fromCodePoint(GLYPH_CODE_BASE + glyph.index);
const unicodeLabel = (glyph: Glyph) =>
  glyph.codepoint === null ? null : `U+${glyph.codepoint.toString(16).toUpperCase().padStart(4, "0")}`;

export function matches(glyph: Glyph, query: string): boolean {
  const wanted = query.trim();
  if (!wanted) return true;
  if ([...wanted].length === 1) return glyph.codepoint === wanted.codePointAt(0);
  const lower = wanted.toLowerCase();
  return [glyph.name, glyph.label, unicodeLabel(glyph)].some((value) => value?.toLowerCase().includes(lower));
}

const Cell = memo(function Cell({ glyph, selected }: { glyph: Glyph; selected: boolean }) {
  const text = glyphText(glyph);
  return (
    <button
      type="button"
      className="cell"
      data-index={glyph.index}
      aria-label={glyph.label}
      title={glyph.label}
      aria-pressed={selected}
      tabIndex={selected ? 0 : -1}
    >
      <span className="glyph" data-letter={text}>
        {text}
      </span>
    </button>
  );
});

interface Props {
  base: Base;
  compare: boolean;
}

export function GlyphGrid({ base, compare }: Props) {
  const [loaded, setLoaded] = useState<{ base: Base; glyphs: Glyph[] } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState<number | null>(null);
  const deferredQuery = useDeferredValue(query);
  const container = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let current = true;
    setError(null);
    listGlyphs(base).then(
      (glyphs) => current && setLoaded({ base, glyphs }),
      (reason: Error) => current && setError(reason.message),
    );
    return () => {
      current = false;
    };
  }, [base]);

  const glyphs = loaded?.base === base ? loaded.glyphs : null;
  const groups = useMemo(() => {
    const found = (glyphs ?? []).filter((glyph) => matches(glyph, deferredQuery));
    return GROUP_ORDER.map((name) => ({ name, glyphs: found.filter((glyph) => glyph.group === name) })).filter(
      (group) => group.glyphs.length > 0,
    );
  }, [glyphs, deferredQuery]);

  const visible = groups.flatMap((group) => group.glyphs);
  const selected = visible.find((glyph) => glyph.index === selectedIndex) ?? visible[0];

  const move = (event: KeyboardEvent) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step || !selected) return;
    event.preventDefault();
    const next = visible[visible.indexOf(selected) + step];
    if (!next) return;
    setSelectedIndex(next.index);
    container.current?.querySelector<HTMLElement>(`[data-index="${next.index}"]`)?.focus();
  };

  return (
    <section className="glyphs" aria-labelledby="glyphs-heading">
      <div className="glyphs-head">
        <h2 id="glyphs-heading">Glyphs</h2>
        <span className="count">{glyphs && `${visible.length} of ${glyphs.length}`}</span>
        <input
          type="search"
          aria-label="Find a glyph"
          placeholder="Character, name, or U+0041"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
      </div>
      {error && <p className="error">{error}</p>}
      {!glyphs && !error && <p className="note">Loading glyphs…</p>}
      {glyphs && !selected && <p className="note">No glyphs match “{query}”. Try a character or part of a name.</p>}
      {selected && (
        <div className={compare ? "glyphs-body comparing" : "glyphs-body"}>
          <aside className="specimen" aria-live="polite">
            <span className="glyph" data-letter={glyphText(selected)} aria-hidden="true">
              {glyphText(selected)}
            </span>
            <strong>{selected.label}</strong>
            <span className="note">{unicodeLabel(selected) ?? "No Unicode value"}</span>
          </aside>
          <div
            ref={container}
            className="groups"
            onKeyDown={move}
            onClick={(event) => {
              const index = (event.target as HTMLElement).closest<HTMLElement>("[data-index]")?.dataset.index;
              if (index) setSelectedIndex(Number(index));
            }}
          >
            {groups.map((group) => (
              <section key={group.name} aria-label={group.name}>
                <h3>
                  {group.name} <span className="count">{group.glyphs.length}</span>
                </h3>
                <div className="cells">
                  {group.glyphs.map((glyph) => (
                    <Cell key={glyph.index} glyph={glyph} selected={glyph === selected} />
                  ))}
                </div>
              </section>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
