import { Bug, Check, Copy, Lightbulb } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { useCopied } from "./meeting/parts";

/**
 * The end of the Help page: report a problem or suggest a feature on GitHub, plus Murmur's
 * version. The form opens in the browser with the version and PC type filled in; nothing is
 * sent from Murmur (see report.rs).
 */
export function ReportCard() {
  const [info, setInfo] = useState<{ version: string; details: string } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, copy] = useCopied();
  useEffect(() => {
    api.problemDetails().then(setInfo, () => {});
  }, []);
  const open = (kind: "bug" | "idea") => {
    setError(null);
    api.openReport(kind).catch((e) => setError(String(e)));
  };
  return (
    <section className="help-section report-card" aria-labelledby="report-title">
      <div className="card help-card">
        <div className="help-topic">
          <h3 className="help-topic-title" id="report-title">
            Something not working, or an idea?
          </h3>
          <p className="help-p">
            These open a short form on GitHub in your browser, with your Murmur version and type of PC already filled
            in. Nothing is sent until you submit it there, and you'll need a free GitHub account. Reports are public, so
            leave out transcripts, names and keys.
          </p>
          <div className="report-actions">
            <button className="btn btn-primary" onClick={() => open("bug")}>
              <Bug size={15} /> Report a problem
            </button>
            <button className="btn" onClick={() => open("idea")}>
              <Lightbulb size={15} /> Suggest a feature
            </button>
            {info && (
              <button className="btn" onClick={() => copy(info.details)} title={info.details}>
                {copied ? <Check size={15} color="var(--ok)" /> : <Copy size={15} />} {copied ? "Copied" : "Copy PC details"}
              </button>
            )}
          </div>
          {error && (
            <div className="inline-error" style={{ marginTop: 12 }}>
              {error}
            </div>
          )}
        </div>
      </div>
      {info && <div className="report-version tabular">Murmur {info.version}</div>}
    </section>
  );
}
