import { getManagerProfile } from "./api";
import { count, money } from "./format";
import { pct, quarterName } from "./holdingsText";
import { hashFor } from "./router";
import { useAsync } from "./useAsync";

function Bar({ v, max }: { v: number; max: number }) {
  return (
    <div className="hbar-simple" aria-hidden="true">
      <div style={{ width: `${Math.max(1, (v / Math.max(max, 1e-9)) * 100)}%` }} />
    </div>
  );
}

/** How concentrated a fund is, how much it trades, what it has held longest, what industries. */
export function FundProfile({ cik }: { cik: number }) {
  const r = useAsync((s) => getManagerProfile(cik, s), [cik]);
  if (r.error) return <div className="error">{r.error}</div>;
  if (!r.data) return <div className="muted">Working out their profile…</div>;
  const p = r.data.profile;
  if (!p) return null;
  const latest = p.quarters[p.quarters.length - 1];
  if (!latest) return null;
  const maxSector = Math.max(...p.sectors.map((s) => s.pct), 1);
  const maxInd = Math.max(...p.industries.map((s) => s.pct), 1);
  const turnovers = p.quarters.filter((q) => q.change).map((q) => q.change!.turnover_pct);
  const avgTurnover = turnovers.length ? turnovers.reduce((a, b) => a + b, 0) / turnovers.length : null;
  return (
    <>
      <h3>How concentrated, how active</h3>
      <p className="lead">
        On {quarterName(latest.period)} the largest holding was <strong>{pct(latest.top1_pct)}</strong> of their reported
        value and the ten largest <strong>{pct(latest.top10_pct)}</strong>; half the value sat in{" "}
        <strong>{count(latest.half_value_positions)}</strong> of {count(latest.positions)} holdings.
        {avgTurnover !== null && (
          <>
            {" "}
            Over the last {count(turnovers.length)} quarter{turnovers.length === 1 ? "" : "s"} they bought and sold about{" "}
            <strong>{pct(avgTurnover)}</strong> of their value a quarter on average (an estimate).
          </>
        )}
      </p>
      <table>
        <thead>
          <tr>
            <th>Quarter end</th>
            <th className="num">Holdings</th>
            <th className="num">Value</th>
            <th className="num">Top 10</th>
            <th className="num">New</th>
            <th className="num">Closed</th>
            <th className="num">Added to</th>
            <th className="num">Trimmed</th>
            <th className="num">Turnover</th>
          </tr>
        </thead>
        <tbody>
          {[...p.quarters].reverse().map((q) => (
            <tr key={q.period}>
              <td>{quarterName(q.period)}</td>
              <td className="num">{count(q.positions)}</td>
              <td className="num">{money(q.value_usd)}</td>
              <td className="num">{pct(q.top10_pct)}</td>
              <td className="num">{q.change ? count(q.change.new_positions) : ""}</td>
              <td className="num">{q.change ? count(q.change.closed_positions) : ""}</td>
              <td className="num">{q.change ? count(q.change.added_to) : ""}</td>
              <td className="num">{q.change ? count(q.change.trimmed) : ""}</td>
              <td className="num">{q.change ? pct(q.change.turnover_pct) : ""}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="muted">
        Turnover: the smaller of what they bought and what they sold, as a percent of their average value over the two
        quarters, with shares changed valued at the later quarter's price. A 13F shows quarter ends only: trades inside
        a quarter that cancel out do not show. Shares only; options and bonds are left out.
      </div>

      {p.long_held.length > 0 && (
        <>
          <h3>Held the longest</h3>
          <ul className="moves">
            {p.long_held.map((l, i) => (
              <li key={i}>
                <span>
                  {l.issuer_cik ? <a href={hashFor("/company", { cik: String(l.issuer_cik) })}>{l.issuer_name}</a> : l.issuer_name}
                </span>
                <span className="muted">
                  {l.quarters} of {p.loaded_quarters} quarters
                </span>
                <span className="num">{money(l.value_usd)}</span>
              </li>
            ))}
          </ul>
          <div className="muted">
            Quarters in a row up to {quarterName(p.period)}, among the {p.loaded_quarters} quarters loaded: a fund shown
            at {p.loaded_quarters} of {p.loaded_quarters} may have held it for years.
          </div>
        </>
      )}

      {p.sectors.length > 0 && (
        <>
          <h3>What industries</h3>
          <table>
            <tbody>
              {p.sectors.map((s) => (
                <tr key={s.division}>
                  <td>{s.name}</td>
                  <td style={{ width: "35%" }}>
                    <Bar v={s.pct} max={maxSector} />
                  </td>
                  <td className="num">{pct(s.pct)}</td>
                  <td className="num muted">{s.prev_pct !== null ? `was ${pct(s.prev_pct)}` : ""}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {p.industries.length > 0 && (
            <>
              <h3>Largest industries</h3>
              <table>
                <tbody>
                  {p.industries.map((s) => (
                    <tr key={s.description}>
                      <td>{s.description}</td>
                      <td style={{ width: "35%" }}>
                        <Bar v={s.pct} max={maxInd} />
                      </td>
                      <td className="num">{pct(s.pct)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}
          <div className="muted">
            By the company's SIC code (the SEC's standard industry classification) as stated in its filings;{" "}
            {pct(p.sic_coverage_pct)} of the value has one. Foreign companies, funds and some others have none. Broad
            groups hide a lot: "Manufacturing" holds chips, drugs and cars.
          </div>
        </>
      )}
    </>
  );
}
