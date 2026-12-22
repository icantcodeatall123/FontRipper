import type { Analysis, LetterSegment } from "../api/types";
import { boxOf } from "../state/letters";

interface Props {
  url: string;
  analysis: Analysis;
  segments: LetterSegment[];
  selected?: number;
  /** Without this, the boxes are only shown. */
  onSelect?: (index: number) => void;
}

const kind = (segment: LetterSegment) => (!segment.text ? "ignored" : [...segment.text].length > 1 ? "joined" : "letter");

/** The image as it was measured, straightened, with a box around each letter. */
export function ReferenceImage({ url, analysis, segments, selected, onSelect }: Props) {
  const { width, height, image_width, image_height, angle, marks } = analysis;
  return (
    <svg
      className="reference-image"
      viewBox={`0 0 ${width} ${height}`}
      role={onSelect ? "group" : "img"}
      aria-label="Reference image with a box around each letter"
    >
      <image
        href={url}
        x={(width - image_width) / 2}
        y={(height - image_height) / 2}
        width={image_width}
        height={image_height}
        preserveAspectRatio="none"
        transform={`rotate(${-angle} ${width / 2} ${height / 2})`}
      />
      {segments.map((segment, index) => {
        const [x0, y0, x1, y1] = boxOf(segment, marks);
        return (
          <rect
            key={segment.marks.join()}
            className={`letter-box ${kind(segment)}`}
            x={x0}
            y={y0}
            width={x1 - x0}
            height={y1 - y0}
            {...(onSelect && {
              role: "button",
              tabIndex: 0,
              "aria-label": segment.text ? `Letter ${segment.text}` : "Ignored mark",
              "aria-pressed": index === selected,
              onClick: () => onSelect(index),
              onKeyDown: (event) => {
                if (event.key !== "Enter" && event.key !== " ") return;
                event.preventDefault();
                onSelect(index);
              },
            })}
          />
        );
      })}
    </svg>
  );
}
