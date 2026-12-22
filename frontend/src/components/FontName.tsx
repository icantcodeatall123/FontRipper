import type { Base } from "../api/types";
import { startLocation, variationSettings } from "../state/axes";
import { cssFamily, useBaseFont } from "../state/useBaseFont";

/** A base font's name, set in that font. */
export function FontName({ base }: { base: Base }) {
  const ready = useBaseFont(base) === "ready";
  return (
    <span
      className="sample"
      style={
        ready ? { fontFamily: cssFamily(base), fontVariationSettings: variationSettings(startLocation(base)) } : undefined
      }
    >
      {base.family}
    </span>
  );
}
