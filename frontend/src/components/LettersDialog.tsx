import { useState } from "react";

import type { Analysis, LetterSegment } from "../api/types";
import { canMerge, mergeWithNext, separate, setText } from "../state/letters";
import { Dialog } from "./Dialog";
import { ReferenceImage } from "./ReferenceImage";

interface Props {
  url: string;
  analysis: Analysis;
  onClose: () => void;
  onApply: (segments: LetterSegment[]) => Promise<void>;
}

export function LettersDialog({ url, analysis, onClose, onApply }: Props) {
  const [segments, setSegments] = useState(analysis.segments);
  const [selected, setSelected] = useState(0);
  const [status, setStatus] = useState<{ busy?: boolean; error?: string }>({});
  const current = segments[selected];

  const apply = async () => {
    setStatus({ busy: true });
    try {
      await onApply(segments);
      onClose();
    } catch (reason) {
      setStatus({ error: (reason as Error).message });
    }
  };

  return (
    <Dialog title="Correct letters" onClose={onClose} wide>
      <p>
        Select a box, then type the letter it shows. If letters touch, type all of them. Clear the text to ignore a mark
        that isn't a letter. Joined and ignored boxes are not measured.
      </p>
      <ReferenceImage url={url} analysis={analysis} segments={segments} selected={selected} onSelect={setSelected} />
      <ul className="key letters-key">
        <li className="key-letter">Letter</li>
        <li className="key-joined">Touching letters</li>
        <li className="key-ignored">Ignored</li>
      </ul>
      {current && (
        <div className="letter-tools">
          <label>
            Letter in this box
            <input
              type="text"
              maxLength={8}
              autoComplete="off"
              spellCheck={false}
              value={current.text}
              onChange={(event) => setSegments(setText(segments, selected, event.target.value))}
            />
          </label>
          <button type="button" disabled={selected === 0} onClick={() => setSelected(selected - 1)}>
            Previous
          </button>
          <button type="button" disabled={selected === segments.length - 1} onClick={() => setSelected(selected + 1)}>
            Next
          </button>
          <button
            type="button"
            disabled={!canMerge(segments, selected)}
            onClick={() => setSegments(mergeWithNext(segments, selected))}
          >
            Merge with next box
          </button>
          <button
            type="button"
            disabled={current.marks.length < 2}
            onClick={() => setSegments(separate(segments, selected, analysis.marks))}
          >
            Split into parts
          </button>
        </div>
      )}
      <footer className="dialog-foot">
        <span role="alert" className="error">
          {status.error}
        </span>
        <button type="button" disabled={segments === analysis.segments} onClick={() => setSegments(analysis.segments)}>
          Undo all
        </button>
        <button type="button" className="primary" disabled={status.busy} onClick={apply}>
          {status.busy ? "Measuring…" : "Measure again"}
        </button>
      </footer>
    </Dialog>
  );
}
