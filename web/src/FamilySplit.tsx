import { getFamily } from "./api";
import { count, money } from "./format";
import { familyLines, pct, quarterName } from "./holdingsText";
import { ExternalLink } from "./ui";
import { useAsync } from "./useAsync";

/**
 * A combination report split by whose accounts each line is for (BlackRock's
 * report names the managers it includes and says which one every line
 * belongs to). One line is one list's, so the parts add up to the report and
 * nothing is counted twice. For a whole report, or one company's part of it.
 */
export function FamilySplit({ cik, issuer }: { cik: number; issuer?: number }) {
  const f = useAsync((s) => getFamily(cik, issuer, s), [cik, issuer]);
  if (f.error) return <div className="error">{f.error}</div>;
  if (!f.data) return <div className="muted">Splitting the report…</div>;
  const d = f.data.family;
  if (!d) return <div className="muted">This report does not say whose accounts its lines are for.</div>;
  const lines = familyLines(d);
  const max = Math.max(...lines.map((l) => l.pct), 1);
  return (
    <div className="family">
      <div className="muted">
        {issuer ? "Of this holding" : "Of the whole report"} on {quarterName(d.period)}, by whose accounts it is:{" "}
        {count(d.parts.length)} list{d.parts.length === 1 ? "" : "s"} of managers named in the filing (
        {count(d.listed)} managers included in all).
      </div>
      <table>
        <tbody>
          {lines.map((l, i) => (
            <tr key={i}>
              <td>
                {l.label}
                {l.shared && (
                  <span className="muted" title="Several managers share these accounts: the value is not split between them.">
                    {" "}
                    (shared)
                  </span>
                )}
              </td>
              <td className="num">{money(l.value)}</td>
              <td className="num">{pct(l.pct)}</td>
              <td aria-hidden="true">
                <div className="hbar-simple">
                  <div style={{ width: `${Math.max(1, (l.pct / max) * 100)}%` }} />
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="muted">
        From the report's own labels (<ExternalLink url={d.receipt}>SEC filing</ExternalLink>). Each line of the
        report is for one manager or one shared list, so nothing is counted twice. Shares only; options left out. A
        manager listed here is part of the same reporting group, which is not the same as owning the others.
      </div>
    </div>
  );
}
