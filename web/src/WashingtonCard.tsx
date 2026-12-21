// "Washington: lobbying and federal contracts" (ADR 0020). Two separate public
// records about a company, shown side by side; nothing links either to a trade.

import { getWashington, type Contracts, type Lobbying } from "./api";
import { count, money } from "./format";
import { ExternalLink, Loaded, Term } from "./ui";
import { useAsync } from "./useAsync";
import {
  basisText,
  contractsEmpty,
  fiscalYearBars,
  fiscalYearLabel,
  lobbyingAmount,
  lobbyingEmpty,
  periodsText,
  quarterBars,
  quarterLabel,
  type Bar,
} from "./washingtonText";

function Bars({ bars }: { bars: Bar[] }) {
  const max = Math.max(...bars.map((b) => b.value), 1);
  return (
    <div className="qbars wash-bars" role="img" aria-label={bars.map((b) => b.text).join(". ")}>
      {bars.map((b) => (
        <div key={b.key} className="qbar" title={b.text}>
          <div className="qbar-fill" style={{ height: b.value > 0 ? `${Math.max(2, (b.value / max) * 100)}%` : "0" }} />
          <div className="qbar-label">{b.label}</div>
        </div>
      ))}
    </div>
  );
}

function LobbyingPart({ l }: { l: Lobbying }) {
  const empty = lobbyingEmpty(l);
  return (
    <section>
      <h3>
        Lobbying <span className="sub">(<Term id="lda">LDA reports</Term>)</span>
      </h3>
      {empty ? (
        <div className="empty">{empty}</div>
      ) : (
        <>
          <div className="sub">
            Loaded: {periodsText(l)}. {count(l.reports_total)} current report{l.reports_total === 1 ? "" : "s"} found under{" "}
            {l.client_names.slice(0, 4).join("; ")}
            {l.client_names.length > 4 ? ` and ${count(l.client_names.length - 4)} more names` : ""}.
          </div>
          <Bars bars={quarterBars(l.quarters)} />
          <details>
            <summary>By quarter, as a table</summary>
            <div className="scroll-x">
              <table>
                <thead>
                  <tr>
                    <th>Quarter</th>
                    <th className="num">Total</th>
                    <th>Which is</th>
                    <th className="num">Own reports</th>
                    <th className="num">Firm reports</th>
                  </tr>
                </thead>
                <tbody>
                  {l.quarters.map((q) => (
                    <tr key={`${q.year}-${q.quarter}`}>
                      <td>{quarterLabel(q)}</td>
                      <td className="num">{q.total === null ? "–" : money(q.total)}</td>
                      <td>{basisText(q)}</td>
                      <td className="num">{count(q.own_reports)}</td>
                      <td className="num">{count(q.firm_reports)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </details>
          <div className="grid2 wash-cols">
            <div>
              <h4>Most reported issues</h4>
              <ul>
                {l.issues.map((i) => (
                  <li key={i.code}>
                    {i.name} <span className="muted">({count(i.reports)})</span>
                  </li>
                ))}
              </ul>
              {l.issues.length === 0 && <div className="muted">none stated</div>}
            </div>
            <div>
              <h4>Outside firms hired</h4>
              <ul>
                {l.firms.map((f) => (
                  <li key={f.name}>
                    {f.name} <span className="muted">({lobbyingAmount(f.income)})</span>
                  </li>
                ))}
              </ul>
              {l.firms.length === 0 && <div className="muted">none reported</div>}
            </div>
          </div>
          <details>
            <summary>Latest reports ({count(l.latest.length)})</summary>
            <div className="scroll-x">
              <table>
                <thead>
                  <tr>
                    <th>Posted</th>
                    <th>Quarter</th>
                    <th>Filed by</th>
                    <th className="num">Amount</th>
                    <th>Issues</th>
                    <th className="num">Lobbyists (former officials)</th>
                  </tr>
                </thead>
                <tbody>
                  {l.latest.map((r) => (
                    <tr key={r.uuid}>
                      <td>
                        <ExternalLink url={r.url}>{r.posted_on}</ExternalLink>
                      </td>
                      <td>
                        {quarterLabel(r)} <span className="muted">{r.filing_type}</span>
                      </td>
                      <td>
                        {r.registrant}
                        {r.own && <span className="muted"> (its own report)</span>}
                      </td>
                      <td className="num">{lobbyingAmount(r.amount)}</td>
                      <td>{r.issues.join(", ")}</td>
                      <td className="num">
                        {count(r.lobbyists)} ({count(r.covered_positions)})
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </details>
        </>
      )}
      <div className="muted wash-note">
        {l.accessed_on ? `Source: LDA.gov, accessed ${l.accessed_on}. ` : "Source: LDA.gov. "}
        {l.notice}
      </div>
    </section>
  );
}

function ContractsPart({ c }: { c: Contracts }) {
  const empty = contractsEmpty(c);
  return (
    <section>
      <h3>
        Federal contracts <span className="sub">(<Term id="obligation">obligations</Term> by fiscal year)</span>
      </h3>
      {empty ? (
        <div className="empty">{empty}</div>
      ) : (
        <>
          <div className="sub">
            Found under{" "}
            {c.recipients.slice(0, 4).map((r, i) => (
              <span key={r.url}>
                {i > 0 && "; "}
                <ExternalLink url={r.url}>{r.name}</ExternalLink>
              </span>
            ))}
            {c.recipients.length > 4 ? ` and ${count(c.recipients.length - 4)} more` : ""}.
          </div>
          {c.years.length > 0 ? <Bars bars={fiscalYearBars(c.years)} /> : <div className="empty">No contract amounts.</div>}
          <details>
            <summary>By fiscal year, as a table</summary>
            <table>
              <thead>
                <tr>
                  <th>Fiscal year</th>
                  <th className="num">Obligations</th>
                </tr>
              </thead>
              <tbody>
                {c.years.map((y) => (
                  <tr key={y.fiscal_year}>
                    <td>{fiscalYearLabel(y)}</td>
                    <td className="num">{money(y.amount)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </details>
          {c.agencies.length > 0 && (
            <>
              <h4>Largest awarding agencies, all years</h4>
              <ul>
                {c.agencies.map((a) => (
                  <li key={a.name}>
                    {a.name} <span className="muted">({money(a.amount)})</span>
                  </li>
                ))}
              </ul>
            </>
          )}
        </>
      )}
      <div className="muted wash-note">
        {c.fetched_on ? `Source: USAspending.gov, accessed ${c.fetched_on}. ` : "Source: USAspending.gov. "}
        {c.notice}
      </div>
    </section>
  );
}

export function WashingtonCard({ cik }: { cik: number }) {
  const state = useAsync((s) => getWashington(cik, s), [cik]);
  return (
    <div className="card">
      <h2>Washington: lobbying and federal contracts</h2>
      <Loaded state={state}>
        {(w) => (
          <>
            <div className="sub">{w.note}</div>
            <LobbyingPart l={w.lobbying} />
            {w.contracts && <ContractsPart c={w.contracts} />}
          </>
        )}
      </Loaded>
    </div>
  );
}
