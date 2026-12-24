import { useEffect, useState } from "react";
import {
  getCompanyMoves,
  getPositionMoves,
  type CompanyMoveRow,
  type MoveQuarter,
  type PositionMoveRow,
} from "../api";
import { count, money } from "../format";
import { FundTabs } from "../FundTabs";
import { cleanMovesParams, countedText, movesFilter, type MovesParams } from "../fundsText";
import { quarterName } from "../holdingsText";
import { displayName } from "../names";
import { hashFor, type Route } from "../router";
import { Loaded, Term } from "../ui";
import { useAsync } from "../useAsync";

const PAGE = 50;

export function FundMoves({ route }: { route: Route }) {
  const p = cleanMovesParams(route.params);
  const page = Math.max(0, Number(route.params.page ?? "0") || 0);
  const go = (next: Partial<MovesParams>, pg = 0) => {
    const merged = { ...p, ...next };
    const params: Record<string, string | undefined> = {
      ...merged,
      view: merged.view === "companies" ? undefined : merged.view,
      page: pg ? String(pg) : undefined,
    };
    window.location.hash = hashFor("/funds/moves", params);
  };
  return (
    <>
      <FundTabs path="/funds/moves" />
      {p.view === "positions" ? <Positions p={p} page={page} go={go} /> : <Companies p={p} page={page} go={go} />}
    </>
  );
}

type Go = (next: Partial<MovesParams>, pg?: number) => void;

function Companies({ p, page, go }: { p: MovesParams; page: number; go: Go }) {
  const filter = movesFilter(p, page, PAGE);
  const state = useAsync((s) => getCompanyMoves(filter, s), [JSON.stringify(filter)]);
  return (
    <Loaded state={state}>
      {(r) => (
        <>
          <Controls p={p} go={go} periods={r.periods} quarter={r.quarter} />
          {r.quarter === null ? (
            <NoQuarter />
          ) : (
            <div className="card">
              <CardHead quarter={r.quarter} total={r.total} what="companies" />
              {r.rows.length === 0 ? (
                <div className="empty">No company matches these filters.</div>
              ) : (
                <CompanyTable rows={r.rows} />
              )}
              <Pager page={page} shown={r.rows.length} total={r.total} go={(n) => go({}, n)} />
              <p className="muted">{countedText(r.quarter)}</p>
            </div>
          )}
        </>
      )}
    </Loaded>
  );
}

function Positions({ p, page, go }: { p: MovesParams; page: number; go: Go }) {
  const filter = movesFilter(p, page, PAGE);
  const state = useAsync((s) => getPositionMoves(filter, s), [JSON.stringify(filter)]);
  return (
    <Loaded state={state}>
      {(r) => (
        <>
          <Controls p={p} go={go} periods={r.periods} quarter={r.quarter} />
          {r.quarter === null ? (
            <NoQuarter />
          ) : (
            <div className="card">
              <CardHead quarter={r.quarter} total={r.total} what="positions" />
              <div className="sub">
                The largest single {p.kind === "added" ? "additions to" : "new"} positions of one manager in one company, only
                for companies at least five counted managers reported (with fewer, a value filed in the wrong unit could not
                be noticed). The list holds the largest 500.
              </div>
              {r.rows.length === 0 ? (
                <div className="empty">No position matches these filters.</div>
              ) : (
                <PositionTable rows={r.rows} added={p.kind === "added"} />
              )}
              <Pager page={page} shown={r.rows.length} total={r.total} go={(n) => go({}, n)} />
              <p className="muted">{countedText(r.quarter)}</p>
            </div>
          )}
        </>
      )}
    </Loaded>
  );
}

function NoQuarter() {
  return (
    <div className="card">
      <div className="empty">
        No quarter has been compared yet. Two complete quarters in a row are needed; after loading 13F data run{" "}
        <code>oe f13-moves</code>.
      </div>
    </div>
  );
}

function CardHead({ quarter, total, what }: { quarter: MoveQuarter; total: number; what: string }) {
  return (
    <>
      <h2>
        {quarterName(quarter.period)} against {quarterName(quarter.prev_period)}
      </h2>
      <div className="sub">
        {count(total)} {what}. Holdings at the quarter ends from <Term id="13f">13F reports</Term>, filed up to 45 days later:
        not when or why anyone traded. Dollar figures of additions and cuts are estimates (change in shares at one common price
        per share).
      </div>
    </>
  );
}

function Controls({ p, go, periods, quarter }: { p: MovesParams; go: Go; periods: string[]; quarter: MoveQuarter | null }) {
  const [managers, setManagers] = useState(p.min_managers);
  const [value, setValue] = useState(p.min_value);
  useEffect(() => {
    setManagers(p.min_managers);
    setValue(p.min_value);
  }, [p.min_managers, p.min_value]);
  const companies = p.view === "companies";
  return (
    <form
      className="filters"
      onSubmit={(e) => {
        e.preventDefault();
        go(cleanMovesParams({ ...p, min_managers: managers, min_value: value }));
      }}
    >
      <label>
        List
        <select
          value={p.view}
          onChange={(e) => go(cleanMovesParams({ view: e.target.value, period: p.period, kind: p.kind }))}
        >
          <option value="companies">Companies</option>
          <option value="positions">Largest single positions</option>
        </select>
      </label>
      <label>
        Quarter
        <select value={quarter?.period ?? ""} onChange={(e) => go({ period: e.target.value })}>
          {periods.map((d) => (
            <option key={d} value={d}>
              {quarterName(d)}
            </option>
          ))}
        </select>
      </label>
      <label>
        Change
        <select value={p.kind || "new"} onChange={(e) => go({ kind: e.target.value === "new" ? "" : e.target.value })}>
          <option value="new">New positions</option>
          <option value="added">Added to</option>
          {companies && <option value="trimmed">Trimmed</option>}
          {companies && <option value="closed">Closed</option>}
        </select>
      </label>
      {companies && (
        <label>
          Rank by
          <select value={p.by || "managers"} onChange={(e) => go({ by: e.target.value === "value" ? "value" : "" })}>
            <option value="managers">Number of managers</option>
            <option value="value">Dollar amount</option>
          </select>
        </label>
      )}
      {companies && (
        <label>
          Min. managers holding
          <input value={managers} onChange={(e) => setManagers(e.target.value)} size={7} inputMode="numeric" placeholder="10" />
        </label>
      )}
      <label>
        Min. dollars
        <input value={value} onChange={(e) => setValue(e.target.value)} size={10} inputMode="numeric" placeholder="100000000" />
      </label>
      <button className="primary" type="submit">
        Apply
      </button>
    </form>
  );
}

const manager = (cik: number, name: string) => (
  <a href={hashFor("/funds/compare", { cik: String(cik) })}>{displayName(name)}</a>
);

function company(cik: number, name: string, ticker: string | null) {
  return (
    <a href={hashFor("/company", { cik: String(cik) })}>
      {ticker ? <strong>{ticker} </strong> : null}
      {displayName(name)}
    </a>
  );
}

const SPLIT_NOTE = "A share split was allowed for in this company's figures";

function CompanyTable({ rows }: { rows: CompanyMoveRow[] }) {
  return (
    <div className="table-scroll">
      <table>
        <thead>
          <tr>
            <th>Company</th>
            <th className="num">Managers holding (before → now)</th>
            <th className="num">New</th>
            <th className="num">Added</th>
            <th className="num">Trimmed</th>
            <th className="num">Closed</th>
            <th className="num">Value now</th>
            <th>Largest manager in this change</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.issuer_cik}>
              <td>
                {company(r.issuer_cik, r.issuer_name, r.ticker)}
                {r.split_adjusted && (
                  <>
                    {" "}
                    <span className="tag" title={SPLIT_NOTE}>
                      split
                    </span>
                  </>
                )}
              </td>
              <td className="num">
                {count(r.holders_prev)} → {count(r.holders_now)}
              </td>
              <td className="num">
                {count(r.new_managers)}
                <div className="muted small">{money(r.new_value_usd)}</div>
              </td>
              <td className="num">
                {count(r.added_managers)}
                <div className="muted small">{money(r.added_value_usd)}</div>
              </td>
              <td className="num">
                {count(r.trimmed_managers)}
                <div className="muted small">{money(r.trimmed_value_usd)}</div>
              </td>
              <td className="num">
                {count(r.closed_managers)}
                <div className="muted small">{money(r.closed_value_usd)}</div>
              </td>
              <td className="num">{money(r.value_usd)}</td>
              <td>{r.largest ? manager(r.largest.cik, r.largest.name) : <span className="muted">–</span>}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function PositionTable({ rows, added }: { rows: PositionMoveRow[]; added: boolean }) {
  return (
    <div className="table-scroll">
      <table>
        <thead>
          <tr>
            <th>Manager</th>
            <th>Company</th>
            {added && <th className="num">Value before</th>}
            <th className="num">Value now</th>
            {added && <th className="num">Added (est.)</th>}
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={`${r.cik}-${r.issuer_cik}`}>
              <td>{manager(r.cik, r.manager)}</td>
              <td>
                {company(r.issuer_cik, r.issuer_name, r.ticker)}
                {r.split_adjusted && (
                  <>
                    {" "}
                    <span className="tag" title={SPLIT_NOTE}>
                      split
                    </span>
                  </>
                )}
              </td>
              {added && <td className="num">{money(r.value_prev_usd)}</td>}
              <td className="num">{money(r.value_now_usd)}</td>
              {added && <td className="num">{money(r.amount_usd)}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Pager({ page, shown, total, go }: { page: number; shown: number; total: number; go: (p: number) => void }) {
  if (page === 0 && shown >= total) return null;
  return (
    <div className="pager">
      <button type="button" disabled={page === 0} onClick={() => go(page - 1)}>
        Previous
      </button>
      <span className="muted" aria-live="polite">
        {count(page * PAGE + 1)}–{count(Math.min(total, page * PAGE + shown))} of {count(total)}
      </span>
      <button type="button" disabled={(page + 1) * PAGE >= total} onClick={() => go(page + 1)}>
        Next
      </button>
    </div>
  );
}
