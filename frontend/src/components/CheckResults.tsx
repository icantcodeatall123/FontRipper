import type { CheckReport, Finding } from "../api/types";

function Findings({ findings }: { findings: Finding[] }) {
  return (
    <ul className="findings">
      {findings.map((finding) => (
        <li key={`${finding.title} ${finding.detail}`}>
          <strong>{finding.title}</strong> <span className="note">Found by {finding.source}</span>
          <p>{finding.detail}</p>
        </li>
      ))}
    </ul>
  );
}

export function CheckResults({ report, baseFamily }: { report: CheckReport; baseFamily: string }) {
  const errors = report.findings.filter((f) => f.severity === "error");
  const warnings = report.findings.filter((f) => f.severity === "warning" && !f.in_base);
  const inherited = report.findings.filter((f) => f.severity === "warning" && f.in_base);
  return (
    <section className="check-results" aria-label="Check results">
      <p role="status" className={report.blocked ? "error" : undefined}>
        {report.blocked
          ? "This font can't be exported until these problems are fixed."
          : warnings.length + inherited.length > 0
            ? "No problems that block the export."
            : "The checks found no problems."}
      </p>
      <Findings findings={errors} />
      {warnings.length > 0 && (
        <details>
          <summary>Warnings ({warnings.length})</summary>
          <Findings findings={warnings} />
        </details>
      )}
      {inherited.length > 0 && (
        <details>
          <summary>
            Problems that {baseFamily} already has ({inherited.length})
          </summary>
          <Findings findings={inherited} />
        </details>
      )}
    </section>
  );
}
