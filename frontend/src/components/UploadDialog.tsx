import { type FormEvent, useState } from "react";

import { ApiError, uploadFont } from "../api/client";
import type { Attestation, Base } from "../api/types";
import { Dialog } from "./Dialog";

interface Props {
  onClose: () => void;
  onUploaded: (base: Base) => void;
}

const ATTESTATIONS: [Attestation, string][] = [
  ["owner", "I own this font"],
  ["written_permission", "I have written permission to modify this font"],
];

export function UploadDialog({ onClose, onUploaded }: Props) {
  const [font, setFont] = useState<File>();
  const [licenseFile, setLicenseFile] = useState<File>();
  const [rejection, setRejection] = useState<ApiError | null>(null);
  const [licenseConfirmed, setLicenseConfirmed] = useState(false);
  const [attestation, setAttestation] = useState<Attestation>();
  const [busy, setBusy] = useState(false);

  // The statements describe one specific file, so choosing another file clears them.
  const chooseFont = (file: File | undefined) => {
    setFont(file);
    setRejection(null);
    setLicenseConfirmed(false);
    setAttestation(undefined);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!font) return;
    setBusy(true);
    try {
      onUploaded(await uploadFont({ font, licenseFile, licenseConfirmed, attestation }));
    } catch (error) {
      setRejection(error as ApiError);
      setBusy(false);
    }
  };

  const needsConfirmation = rejection?.code === "license_not_confirmed";
  const needsAttestation = rejection?.code === "no_permission";
  const unanswered = (needsConfirmation && !licenseConfirmed) || (needsAttestation && !attestation);

  return (
    <Dialog title="Upload a font" onClose={onClose}>
      <form onSubmit={submit}>
        <p>
          You can use a font under the SIL Open Font License or Apache License 2.0, or one that you own or have written
          permission to modify.
        </p>
        <label className="field">
          Font file (.ttf)
          <input type="file" accept=".ttf" onChange={(event) => chooseFont(event.target.files?.[0])} />
        </label>
        <label className="field">
          License file (optional)
          <input type="file" accept=".txt" onChange={(event) => setLicenseFile(event.target.files?.[0])} />
          <span className="note">
            Add the OFL.txt or LICENSE.txt that came with the font. Some fonts list their reserved names only there.
          </span>
        </label>
        <div role="alert">{rejection && <p className="error">{rejection.message}</p>}</div>
        {needsConfirmation && (
          <label className="choice">
            <input
              type="checkbox"
              checked={licenseConfirmed}
              onChange={(event) => setLicenseConfirmed(event.target.checked)}
            />
            I confirm that this license applies to my copy of the font
          </label>
        )}
        {needsAttestation && (
          <fieldset>
            <legend>Your rights to this font</legend>
            {ATTESTATIONS.map(([value, label]) => (
              <label key={value} className="choice">
                <input
                  type="radio"
                  name="attestation"
                  checked={attestation === value}
                  onChange={() => setAttestation(value)}
                />
                {label}
              </label>
            ))}
          </fieldset>
        )}
        <footer className="dialog-foot">
          <button type="submit" className="primary" disabled={!font || busy || unanswered}>
            {busy ? "Uploading…" : "Upload font"}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}
