import { getFundSeries } from "../api";
import { Name } from "../EventList";
import { compact, count, money } from "../format";
import { pct } from "../holdingsText";
import { FilerVotesCard } from "../NpxVotes";
import { hashFor, type Route } from "../router";
import { ExternalLink } from "../ui";
import { useAsync } from "../useAsync";

/** One mutual fund or ETF: its latest Form N-PORT stock holdings. */
export function Fund({ route }: { route: Route }) {
  const id = route.params.id ?? "";
  const f = useAsync((s) => (id ? getFundSeries(id, s) : Promise.resolve(null)), [id]);
  if (!id) return <div className="card muted">Open a fund from a company page.</div>;
  if (f.error) return <div className="card"><div className="error">{f.error}</div></div>;
  if (!f.data) return <div className="card muted">Loading…</div>;
  const d = f.data.fund;
  if (!d) return <div className="card muted">No report loaded for this fund.</div>;
  const held = d.rows.filter((r) => !r.short);
  const short = d.rows.filter((r) => r.short);
  return (
    <>
      <div className="card">
        <h1 className="card-title">
          <Name name={d.name} />
        </h1>
        <div className="sub">
          {d.registrant}
          {d.series_id ? ` · series ${d.series_id}` : ""} · report as of {d.report_date}, filed {d.filed_on} ·{" "}
          <ExternalLink url={d.receipt}>SEC filing</ExternalLink>
        </div>
        <p className="lead">
          {d.net_assets !== null && (
            <>
              Net assets <strong>{money(d.net_assets)}</strong>;{" "}
            </>
          )}
          <strong>{count(d.holdings)}</strong> stock holdings worth <strong>{money(d.stock_value_usd)}</strong>
          {d.net_assets ? <> ({pct((d.stock_value_usd / d.net_assets) * 100)} of the fund)</> : null}.
        </p>
        {d.reports.length > 1 && (
          <div className="muted">
            Reports loaded: {d.reports.map((r) => `${r.report_date} (${r.net_assets !== null ? money(r.net_assets) : "?"})`).join(", ")}.
          </div>
        )}
        <h3>Largest stock holdings</h3>
        <HoldingTable rows={held} />
        {short.length > 0 && (
          <>
            <h3>Short positions</h3>
            <HoldingTable rows={short} />
          </>
        )}
        <div className="muted">
          Stock only (common and preferred, in shares); bonds, cash and derivatives are left out, so the stock value can
          be well under the fund's net assets. Values in US dollars as the fund reported them.
        </div>
      </div>
      {d.series_id && <FilerVotesCard of={{ series: d.series_id }} />}
    </>
  );
}

type Row = NonNullable<import("../api").FundSeriesResponse["fund"]>["rows"][number];

function HoldingTable({ rows }: { rows: Row[] }) {
  return (
    <table>
      <thead>
        <tr>
          <th>Company</th>
          <th>Class</th>
          <th className="num">Shares</th>
          <th className="num">Value</th>
          <th className="num">Of the fund</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r, i) => (
          <tr key={i}>
            <td>
              {r.issuer_cik ? <a href={hashFor("/company", { cik: String(r.issuer_cik) })}>{r.issuer_name}</a> : r.issuer_name}
              {r.country && r.country !== "US" && <span className="muted"> ({r.country})</span>}
            </td>
            <td className="muted">{r.title}</td>
            <td className="num">{compact(r.shares)}</td>
            <td className="num">{money(r.value_usd)}</td>
            <td className="num">{r.pct_of_fund !== null ? pct(Math.abs(r.pct_of_fund)) : ""}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
