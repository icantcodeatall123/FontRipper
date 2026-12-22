import { useEffect, useState } from "react";

import { baseFont } from "../api/client";
import type { Base } from "../api/types";

export type FontStatus = "loading" | "ready" | "error";

const loads = new Map<string, Promise<unknown>>();

export const cssFamily = (base: Base) => `base-${base.sha256.slice(0, 12)}`;

/** Font files hold several sets of vertical metrics. Fixing them keeps the guides on the baseline. */
export function fontMetrics(base: Base): FontFaceDescriptors {
  const percent = (value: number) => `${(100 * value) / base.units_per_em}%`;
  return { ascentOverride: percent(base.ascent), descentOverride: percent(base.descent), lineGapOverride: "0%" };
}

function load(base: Base): Promise<unknown> {
  const pending = loads.get(base.sha256);
  if (pending) return pending;
  const loading = baseFont(base).then(async (data) => {
    const face = new FontFace(cssFamily(base), data, fontMetrics(base));
    document.fonts.add(await face.load());
  });
  loads.set(base.sha256, loading);
  loading.catch(() => loads.delete(base.sha256));
  return loading;
}

export function useBaseFont(base: Base): FontStatus {
  const [settled, setSettled] = useState<{ sha256: string; status: FontStatus } | null>(null);
  useEffect(() => {
    let current = true;
    const settle = (status: FontStatus) => current && setSettled({ sha256: base.sha256, status });
    load(base).then(
      () => settle("ready"),
      () => settle("error"),
    );
    return () => {
      current = false;
    };
  }, [base]);
  return settled?.sha256 === base.sha256 ? settled.status : "loading";
}
