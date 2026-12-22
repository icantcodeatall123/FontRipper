import type { Analysis, Box, LetterSegment } from "../api/types";

export function boxOf(segment: LetterSegment, marks: Analysis["marks"]): Box {
  const boxes = marks.filter((mark) => segment.marks.includes(mark.id)).map((mark) => mark.box);
  return [
    Math.min(...boxes.map((b) => b[0])),
    Math.min(...boxes.map((b) => b[1])),
    Math.max(...boxes.map((b) => b[2])),
    Math.max(...boxes.map((b) => b[3])),
  ];
}

export const setText = (segments: LetterSegment[], index: number, text: string): LetterSegment[] =>
  segments.map((s, i) => (i === index ? { ...s, text: text.replace(/\s/g, "") } : s));

export const canMerge = (segments: LetterSegment[], index: number) =>
  segments[index + 1] !== undefined && segments[index + 1]!.line === segments[index]!.line;

export function mergeWithNext(segments: LetterSegment[], index: number): LetterSegment[] {
  const [a, b] = [segments[index]!, segments[index + 1]!];
  return segments.toSpliced(index, 2, { ...a, text: a.text + b.text, marks: [...a.marks, ...b.marks] });
}

export function separate(segments: LetterSegment[], index: number, marks: Analysis["marks"]): LetterSegment[] {
  const whole = segments[index]!;
  const characters = [...whole.text];
  const parts = whole.marks
    .map((id): LetterSegment => ({ ...whole, marks: [id], text: "" }))
    .sort((a, b) => boxOf(a, marks)[0] - boxOf(b, marks)[0])
    .map((part, i) => ({ ...part, text: characters[i] ?? "" }));
  return segments.toSpliced(index, 1, ...parts);
}
