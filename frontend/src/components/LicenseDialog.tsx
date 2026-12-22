import { useEffect, useState } from "react";

import { licenseText } from "../api/client";
import type { Base } from "../api/types";
import { Dialog } from "./Dialog";

export function LicenseDialog({ base, onClose }: { base: Base; onClose: () => void }) {
  const [text, setText] = useState("Loading license…");
  useEffect(() => {
    licenseText(base).then(setText, (reason: Error) => setText(reason.message));
  }, [base]);
  return (
    <Dialog title={`${base.family} license`} onClose={onClose} wide>
      {base.source_url && (
        <p>
          Source:{" "}
          <a href={base.source_url} target="_blank" rel="noreferrer">
            {base.source_url}
          </a>
        </p>
      )}
      <pre className="license">{text}</pre>
    </Dialog>
  );
}
