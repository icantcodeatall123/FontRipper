import { useEffect, useState } from "react";

import { editedFont } from "../api/client";
import type { Base, Step } from "../api/types";
import { fontMetrics } from "./useBaseFont";

let loadCount = 0;

async function load(base: Base, steps: Step[]) {
  const face = new FontFace(`edited-${++loadCount}`, await editedFont(base, steps), fontMetrics(base));
  document.fonts.add(await face.load());
  return face;
}

/**
 * Loads the edited font again after each change. Only one is built at a time. Changes in the meantime wait, and only the
 * latest one is built next, so the preview follows a moving slider as fast as the computer allows.
 *
 * @param steps The recipe's steps, or null when nothing is edited.
 * @returns The family to show, or null for the base font. It can lag behind the steps.
 */
export function useEditedFont(base: Base, steps: Step[] | null) {
  const wanted = steps && JSON.stringify([base.sha256, steps]);
  const [shown, setShown] = useState<{ key: string; sha256: string; face: FontFace } | null>(null);
  const [failed, setFailed] = useState<{ key: string; message: string } | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!wanted || busy || wanted === shown?.key || wanted === failed?.key) return;
    setBusy(true);
    load(base, steps)
      .then(
        (face) => {
          setShown({ key: wanted, sha256: base.sha256, face });
          setFailed(null);
        },
        (reason: Error) => setFailed({ key: wanted, message: reason.message }),
      )
      .finally(() => setBusy(false));
    // `wanted` stands for the base and steps.
  }, [wanted, busy, shown, failed]);

  useEffect(
    () => () => {
      if (shown) document.fonts.delete(shown.face);
    },
    [shown],
  );

  return {
    family: wanted && shown?.sha256 === base.sha256 ? shown.face.family : null,
    error: wanted && wanted === failed?.key ? failed.message : null,
  };
}
