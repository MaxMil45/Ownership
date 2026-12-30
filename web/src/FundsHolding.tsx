import { getCompanyFunds } from "./api";
import { Name } from "./EventList";
import { compact, count, money } from "./format";
import { pct, usableShareCount, missingShareCount } from "./holdingsText";
import { hashFor } from "./router";
import { ExternalLink, Term, useCapped } from "./ui";
import { useAsync } from "./useAsync";

/** The mutual funds and ETFs whose latest Form N-PORT report holds the company's stock. */
export function CompanyFunds({ cik }: { cik: number }) {
  const f = useAsync((s) => getCompanyFunds(cik, s), [cik]);
  const { shown, more } = useCapped(f.data?.funds?.rows ?? [], 10, "funds");
  if (f.error) return <div className="card"><div className="error">{f.error}</div></div>;
  if (!f.data) return <div className="card"><h2>Mutual funds and ETFs that hold it</h2><div className="muted">Loading…</div></div>;
  const d = f.data.funds;
  if (!d) return null;
  const out = usableShareCount(d.outstanding?.shares) ? d.outstanding : null;
  return (
    <div className="card">
      <h2>Mutual funds and ETFs that hold it</h2>
      <div className="sub">
        From each fund's <Term id="nport">Form N-PORT</Term>: what the fund itself held (not the firm that runs it), as
        of its latest report between {d.counted_from} and {d.latest_report}. Funds report each quarter, and the SEC
        publishes the reports 60 days after the quarter-end month.
      </div>
      {!out && <p className="muted">{missingShareCount}</p>}
      <p className="lead">
        <strong>{count(d.count)}</strong> funds reported <strong>{compact(d.shares)}</strong> shares worth{" "}
        <strong>{money(d.value_usd)}</strong>
        {out && out.shares > 0 && (
          <>
            : <strong>{pct((d.shares / out.shares) * 100)}</strong> of the {compact(out.shares)} shares outstanding
          </>
        )}
        .
        {d.short_funds > 0 && (
          <>
            {" "}
            {count(d.short_funds)} fund{d.short_funds === 1 ? "" : "s"} reported a short position ({compact(-Math.abs(d.short_shares))} shares).
          </>
        )}
      </p>
      <table>
        <thead>
          <tr>
            <th>Fund</th>
            <th className="num">Shares</th>
            {out && <th className="num">Of the company</th>}
            <th className="num">Value</th>
            <th className="num">Of the fund</th>
            <th>Report</th>
          </tr>
        </thead>
        <tbody>
          {shown.map((r) => (
            <tr key={r.id}>
              <td>
                <a href={hashFor("/fund", { id: r.id })}><Name name={r.name} /></a>
                <div className="muted">{r.registrant}</div>
              </td>
              <td className="num">{compact(r.shares)}</td>
              {out && <td className="num">{pct((r.shares / out.shares) * 100)}</td>}
              <td className="num">{money(r.value_usd)}</td>
              <td className="num">{r.pct_of_fund !== null ? pct(r.pct_of_fund) : ""}</td>
              <td>
                <ExternalLink url={r.receipt}>{r.report_date}</ExternalLink>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {more}
      <div className="muted">
        The same shares appear here and in "Funds that own it" above: a fund's shares are also in its manager's 13F.
        Never add the two together. Stock only (common and preferred); a fund that also holds the company's bonds
        shows only its shares. Shares outstanding as of {out ? out.as_of : "unknown"}.
      </div>
    </div>
  );
}
