import { type FormEvent, useEffect, useState } from "react";

import { analyzeReference } from "../api/client";
import type { Analysis, LetterSegment, ReferenceStyle } from "../api/types";
import { LettersDialog } from "./LettersDialog";
import { ReferenceImage } from "./ReferenceImage";

interface Props {
  style: ReferenceStyle | null;
  onChange: (style: ReferenceStyle | null) => void;
}

/** What is saved with a project. The boxes and image stay behind. */
const styleOf = ({ normalized_by, measurements }: Analysis): ReferenceStyle => ({ normalized_by, measurements });

export function ReferencePanel({ style, onChange }: Props) {
  const [image, setImage] = useState<{ file: File; url: string } | null>(null);
  const [text, setText] = useState("");
  const [analysis, setAnalysis] = useState<Analysis | null>(null);
  const [status, setStatus] = useState<{ busy?: boolean; error?: string }>({});
  const [correcting, setCorrecting] = useState(false);

  useEffect(() => () => void (image && URL.revokeObjectURL(image.url)), [image]);

  const choose = (file: File | undefined) => {
    setImage(file ? { file, url: URL.createObjectURL(file) } : null);
    setAnalysis(null);
    setStatus({});
  };

  const accept = (result: Analysis) => {
    setAnalysis(result);
    onChange(styleOf(result));
  };

  const measure = async (event: FormEvent) => {
    event.preventDefault();
    if (!image) return;
    setStatus({ busy: true });
    try {
      accept(await analyzeReference(image.file, text));
      setStatus({});
    } catch (reason) {
      setStatus({ error: (reason as Error).message });
    }
  };

  const correct = async (segments: LetterSegment[]) =>
    accept(await analyzeReference(image!.file, text, { angle: analysis!.angle, segments }));

  return (
    <section className="panel" aria-labelledby="reference-heading">
      <div className="panel-head">
        <h2 id="reference-heading">Reference image</h2>
        {(style || image) && (
          <button
            type="button"
            className="quiet"
            onClick={() => {
              choose(undefined);
              setText("");
              onChange(null);
            }}
          >
            Remove
          </button>
        )}
      </div>
      {!image && (
        <p className="note">
          {style
            ? "These measurements came from an image that is no longer open. Add it again to correct its letters."
            : "Add a picture of text to find base fonts with a similar style. Only its measurements are kept, never the image or its letter shapes."}
        </p>
      )}
      {image && analysis && (
        <>
          <ReferenceImage url={image.url} analysis={analysis} segments={analysis.segments} />
          {analysis.angle !== 0 && <p className="note">Straightened by {Math.abs(analysis.angle).toFixed(1)}°.</p>}
          {analysis.warnings.map((warning) => (
            <p key={warning} className="warning">
              {warning}
            </p>
          ))}
          <button type="button" onClick={() => setCorrecting(true)}>
            Correct letters
          </button>
        </>
      )}
      {image && !analysis && <img className="reference-image" src={image.url} alt="Reference, not measured yet" />}
      <form onSubmit={measure}>
        <label className="field">
          Image (PNG or JPG)
          {/* Remounting clears the file name after Remove. */}
          <input
            key={image ? "chosen" : "empty"}
            type="file"
            accept="image/png,image/jpeg"
            className={image ? "visually-hidden" : undefined}
            onChange={(event) => event.target.files?.[0] && choose(event.target.files[0])}
          />
          {image && <span className="file-choice">{image.file.name}</span>}
        </label>
        <label className="field">
          Text in the image
          <textarea
            rows={2}
            maxLength={200}
            spellCheck={false}
            value={text}
            onChange={(event) => setText(event.target.value)}
          />
          <span className="note">Type exactly what it shows, with the same line breaks.</span>
        </label>
        <button type="submit" disabled={!image || !text.trim() || status.busy}>
          {status.busy ? "Measuring…" : "Measure image"}
        </button>
        <div role="alert">{status.error && <p className="error">{status.error}</p>}</div>
      </form>
      {correcting && image && analysis && (
        <LettersDialog url={image.url} analysis={analysis} onClose={() => setCorrecting(false)} onApply={correct} />
      )}
    </section>
  );
}
