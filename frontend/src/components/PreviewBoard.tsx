import type { CSSProperties } from "react";

import type { Base } from "../api/types";

interface Props {
  base: Base;
  text: string;
  onTextChange: (text: string) => void;
  size: number;
  compare: boolean;
  guides: boolean;
}

const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });

/** Guide heights in whole pixels, so the repeating background stays aligned with every line of text. */
export function guideLayout(base: Base, size: number) {
  const scale = size / base.units_per_em;
  const content = (base.ascent + base.descent) * scale;
  const lineHeight = Math.ceil(Math.max(size * 1.3, content));
  const baseline = (lineHeight - content) / 2 + base.ascent * scale;
  const lines = [
    { label: "Cap height", y: base.cap_height === null ? null : baseline - base.cap_height * scale },
    { label: "x-height", y: base.x_height === null ? null : baseline - base.x_height * scale },
    { label: "Baseline", y: baseline },
  ];
  return {
    lineHeight,
    lines: lines.flatMap(({ label, y }) => (y === null ? [] : [{ label, y: Math.round(y) }])),
  };
}

export function PreviewBoard({ base, text, onTextChange, size, compare, guides }: Props) {
  const { lineHeight, lines } = guideLayout(base, size);
  const style = {
    "--size": `${size}px`,
    "--line": `${lineHeight}px`,
    ...(guides && {
      backgroundImage: lines.map(() => "linear-gradient(var(--non-photo) 1px, transparent 1px)").join(", "),
      backgroundPosition: lines.map(({ y }) => `0 ${y}px`).join(", "),
      backgroundSize: `100% ${lineHeight}px`,
    }),
  } as CSSProperties;

  return (
    <div className="board">
      <div className="guide-labels" aria-hidden="true">
        {guides &&
          lines.map(({ label, y }) => (
            <span key={label} style={{ top: y }}>
              {label}
            </span>
          ))}
      </div>
      <div className="proof" style={style}>
        <textarea
          className="proof-text"
          aria-label="Preview text"
          value={text}
          onChange={(event) => onTextChange(event.target.value)}
          spellCheck={false}
          rows={1}
        />
        {/* This copy always sets the height of the text area. When comparing, it also carries the base letters. */}
        <div className={compare ? "proof-text proof-copy comparing" : "proof-text proof-copy"} aria-hidden="true">
          {compare
            ? Array.from(segmenter.segment(text), ({ segment, index }) =>
                segment.trim() ? (
                  <span key={index} data-letter={segment}>
                    {segment}
                  </span>
                ) : (
                  segment
                ),
              )
            : text}
          {"\u200b"}
        </div>
      </div>
    </div>
  );
}
