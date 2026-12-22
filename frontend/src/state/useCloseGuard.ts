import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef } from "react";

import { confirmDiscard } from "../api/client";

/** Asks before the window closes or the page reloads with unsaved changes. */
export function useCloseGuard(unsaved: boolean) {
  const latest = useRef(unsaved);
  latest.current = unsaved;

  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => latest.current && event.preventDefault();
    window.addEventListener("beforeunload", warn);
    const listening = getCurrentWindow().onCloseRequested(async (event) => {
      if (latest.current && !(await confirmDiscard())) event.preventDefault();
    });
    return () => {
      window.removeEventListener("beforeunload", warn);
      listening.then((stop) => stop());
    };
  }, []);
}
