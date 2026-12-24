import { useEffect, useState, type ReactElement } from "react";
import { downloadCompareCsv, getCompare, getManagers, type CompareRow, type Comparison } from "../api";
import { count, money } from "../format";
import { FundTabs } from "../FundTabs";
import {
  changeClass,
  cleanCompareParams,
  compareFilter,
  defaultOrder,
  kindLabelOf,
  kindList,
  MOVE_KINDS,
  nextSort,
  problemText,
  rowNotes,
  shareChangeText,
  signedMoney,
  toggleKindParam,
  type CompareParams,
} from "../fundsText";
import { quarterName } from "../holdingsText";
import { displayName } from "../names";
import { hashFor, type Route } from "../router";
import { Loaded, Term } from "../ui";
import { useAsync } from "../useAsync";

const PAGE = 100;

export function FundCompare({ route }: { route: Route }) {
  const p = cleanCompareParams(route.params);
  return (
    <>
      <FundTabs path="/funds/compare" cik={p.cik || undefined} />
      {p.cik ? <Compare p={p} page={Math.max(0, Number(route.params.page ?? "0") || 0)} /> : <PickManager />}
    </>
  );
}

/** Without a manager in the address: find one. */
function PickManager() {
  const [draft, setDraft] = useState("");
  const [q, setQ] = useState("");
  const list = useAsync(
    (s) => (q ? getManagers({ q, limit: 20 }, s) : Promise.resolve(null)),
    [q],
  );
  return (
    <>
      <form
        className="filters"
        role="search"
        onSubmit={(e) => {
          e.preventDefault();
          setQ(draft.trim());
        }}
      >
        <label>
          Manager name
          <input value={draft} onChange={(e) => setDraft(e.target.value)} maxLength={100} size={30} placeholder="Berkshire" />
        </label>
        <button className="primary" type="submit">
          Find
        </button>
      </form>
      {q && list.error && <div className="error">{list.error}</div>}
      {q && list.data && (
        <div className="card">
          {list.data.managers.length === 0 ? (
            <div className="empty">No manager matches.</div>
          ) : (
            <ul className="moves">
              {list.data.managers.map((m) => (
                <li key={m.cik}>
                  <a href={hashFor("/funds/compare", { cik: String(m.cik) })}>{displayName(m.name)}</a>
                  <span className="muted">
                    {count(m.quarters)} quarter{m.quarters === 1 ? "" : "s"} loaded, latest {quarterName(m.period)}
                  </span>
                  <span className="num">{money(m.value_usd)}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      {!q && <div className="muted">Type a manager's name, or pick one on the Managers page.</div>}
    </>
  );
}

function Compare({ p, page }: { p: CompareParams; page: number }) {
  const filter = compareFilter(p, page, PAGE);
  const state = useAsync((s) => getCompare(filter, s), [JSON.stringify(filter)]);
  const [draft, setDraft] = useState(p.q);
  useEffect(() => setDraft(p.q), [p.q]);

  const go = (next: Partial<CompareParams>, pg = 0) => {
    const params: Record<string, string | undefined> = { ...p, ...next, page: pg ? String(pg) : undefined };
    window.location.hash = hashFor("/funds/compare", params);
  };

  return (
    <Loaded state={state}>
      {(r) =>
        r.compare === null ? (
          <div className="card">
            <div className="empty">
              No 13F holdings are loaded for CIK {p.cik}. <a href={hashFor("/funds")}>Find a manager</a>.
            </div>
          </div>
        ) : (
          <Result c={r.compare} p={p} page={page} draft={draft} setDraft={setDraft} go={go} />
        )
      }
    </Loaded>
  );
}

interface ResultProps {
  c: Comparison;
  p: CompareParams;
  page: number;
  draft: string;
  setDraft: (v: string) => void;
  go: (next: Partial<CompareParams>, pg?: number) => void;
}

function Result({ c, p, page, draft, setDraft, go }: ResultProps) {
  const [downloading, setDownloading] = useState(false);
  const [csvError, setCsvError] = useState<string | null>(null);
  const download = () => {
    setDownloading(true);
    setCsvError(null);
    downloadCompareCsv(compareFilter(p, 0, PAGE))
      .catch((e: unknown) => setCsvError(e instanceof Error ? e.message : String(e)))
      .finally(() => setDownloading(false));
  };
  const quarter = (d: string | null) => (d ? `${quarterName(d)}` : "?");
  const options = c.quarters.map((x) => x.period);
  const chosen = kindList(p.kind);

  return (
    <>
      <div className="card">
        <h2>
          <a href={hashFor("/lookup", { name: c.name, key: `cik:${c.cik}` })}>{displayName(c.name)}</a>
        </h2>
        <form className="filters" onSubmit={(e) => e.preventDefault()}>
          <label>
            From
            <select value={c.from ?? ""} onChange={(e) => go({ from: e.target.value, to: c.to ?? "" })}>
              {c.from && !options.includes(c.from) && <option value={c.from}>{quarter(c.from)} (nothing loaded)</option>}
              {!c.from && <option value="">none</option>}
              {options.map((d) => (
                <option key={d} value={d}>
                  {quarter(d)}
                </option>
              ))}
            </select>
          </label>
          <label>
            To
            <select value={c.to ?? ""} onChange={(e) => go({ to: e.target.value, from: c.from ?? "" })}>
              {c.to && !options.includes(c.to) && <option value={c.to}>{quarter(c.to)} (nothing loaded)</option>}
              {options.map((d) => (
                <option key={d} value={d}>
                  {quarter(d)}
                </option>
              ))}
            </select>
          </label>
        </form>
        {c.problem && <p className="lead">{problemText(c)}</p>}
        {!c.problem && c.from && c.to && (
          <div className="sub">
            Stock they reported on {c.from} against {c.to} (<Term id="13f">Form 13F</Term>). A 13F shows what was held at
            the quarter end, filed up to 45 days later: not when, why or at what price anything was traded.
          </div>
        )}
      </div>

      {!c.problem && c.from && c.to && (
        <div className="card">
          <div className="preset-bar" role="group" aria-label="Which changes to show">
            <button type="button" className={chosen.length === 0 ? "preset-chip on" : "preset-chip"} aria-pressed={chosen.length === 0} onClick={() => go({ kind: "" })}>
              All ({count(MOVE_KINDS.reduce((a, k) => a + c.counts[k.id], 0))})
            </button>
            {MOVE_KINDS.map((k) => (
              <button
                key={k.id}
                type="button"
                className={chosen.includes(k.id) ? "preset-chip on" : "preset-chip"}
                aria-pressed={chosen.includes(k.id)}
                onClick={() => go({ kind: toggleKindParam(p.kind, k.id) })}
              >
                {k.label} ({count(c.counts[k.id])})
              </button>
            ))}
          </div>
          <div className="card-head">
            <form
              className="inline-form"
              role="search"
              onSubmit={(e) => {
                e.preventDefault();
                go({ q: draft.trim() });
              }}
            >
              <input
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                maxLength={100}
                size={22}
                placeholder="Company or ticker"
                aria-label="Filter by company or ticker"
              />
              <button type="submit">Filter</button>
              {p.q && (
                <button type="button" onClick={() => go({ q: "" })}>
                  Clear
                </button>
              )}
            </form>
            <button type="button" onClick={download} disabled={downloading || c.total === 0}>
              {downloading ? "Preparing…" : "Download CSV"}
            </button>
          </div>
          {csvError && <div className="error">{csvError}</div>}
          <CompareTable rows={c.rows} p={p} go={go} from={quarter(c.from)} to={quarter(c.to)} />
          <div className="pager">
            <button type="button" disabled={page === 0} onClick={() => go({}, page - 1)}>
              Previous
            </button>
            <span className="muted" aria-live="polite">
              {c.total === 0 ? "0" : `${count(page * PAGE + 1)}–${count(Math.min(c.total, page * PAGE + c.rows.length))}`} of{" "}
              {count(c.total)}
            </span>
            <button type="button" disabled={(page + 1) * PAGE >= c.total} onClick={() => go({}, page + 1)}>
              Next
            </button>
          </div>
          <Notes c={c} />
        </div>
      )}
    </>
  );
}

function Notes({ c }: { c: Comparison }) {
  return (
    <ul className="muted notes">
      <li>
        Stock positions only. {count(c.other_lines)} other line{c.other_lines === 1 ? "" : "s"} (options, bonds) in the two
        reports {c.other_lines === 1 ? "is" : "are"} left out. "Cannot compare" means a share count cannot be right.
      </li>
      {c.unlinked.positions > 0 && (
        <li>
          {count(c.unlinked.positions)} row{c.unlinked.positions === 1 ? "" : "s"} ({money(c.unlinked.value_to_usd)} at the later
          quarter) could not be linked to a company; they are listed under the name in the report.
        </li>
      )}
      <li>
        "Traded" is an estimate: the change in shares at this quarter's value per share. Share counts are as filed. A split is
        allowed for only where it shows plainly in many managers' reports
        {c.splits_unchecked.length > 0 && <>; {c.splits_unchecked.map(quarterName).join(", ")} could not be checked, so a split there looks like a trade</>}.
      </li>
      <li>
        A position can also leave or appear because of a merger, a renamed class, a filing kept confidential or the 13F
        reporting thresholds, without any trade.
      </li>
    </ul>
  );
}

interface TableProps {
  rows: CompareRow[];
  p: CompareParams;
  go: (next: Partial<CompareParams>) => void;
  from: string;
  to: string;
}

function CompareTable({ rows, p, go, from, to }: TableProps) {
  if (rows.length === 0) return <div className="empty">No position matches.</div>;
  const sort = p.sort || "size";
  const order = p.order || defaultOrder(sort);
  const head = (field: string, label: string, num = true): ReactElement => (
    <th
      className={num ? "num" : undefined}
      aria-sort={sort === field ? (order === "asc" ? "ascending" : "descending") : "none"}
    >
      <button type="button" className="sort-head" onClick={() => go(nextSort(p, field))}>
        {label}
        {sort === field ? (order === "asc" ? " ▲" : " ▼") : ""}
      </button>
    </th>
  );
  const shares = (v: number | null) => (v === null ? "–" : count(Math.round(v)));
  const value = (v: number | null) => (v === null ? "–" : money(v));
  return (
    <div className="table-scroll">
      <table>
        <thead>
          <tr>
            {head("company", "Company", false)}
            <th>Change</th>
            <th className="num">Shares {from}</th>
            <th className="num">Shares {to}</th>
            {head("share_change", "Shares change")}
            {head("value_from", `Value ${from}`)}
            {head("value_to", `Value ${to}`)}
            {head("value_change", "Value change")}
            {head("traded", "Traded (est.)")}
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={`${r.issuer_cik ?? r.issuer_name}|${r.class_title}|${r.change}`}>
              <td>
                {r.issuer_cik !== null ? (
                  <a href={hashFor("/company", { cik: String(r.issuer_cik) })}>
                    {r.ticker ? <strong>{r.ticker} </strong> : null}
                    {displayName(r.issuer_name)}
                  </a>
                ) : (
                  <>
                    {displayName(r.issuer_name)} <span className="tag">not linked</span>
                  </>
                )}
                <div className="muted small">
                  {r.class_title}
                  {rowNotes(r).map((n) => (
                    <span key={n}> · {n}</span>
                  ))}
                </div>
              </td>
              <td>
                <span className={changeClass(r.change)}>{kindLabelOf(r.change)}</span>
              </td>
              <td className="num">{shares(r.shares_from)}</td>
              <td className="num">{shares(r.shares_to)}</td>
              <td className="num">{shareChangeText(r.share_change_pct)}</td>
              <td className="num">{value(r.value_from_usd)}</td>
              <td className="num">{value(r.value_to_usd)}</td>
              <td className="num">{signedMoney(r.value_change_usd)}</td>
              <td className="num">{r.traded_estimate_usd === null ? "–" : signedMoney(r.traded_estimate_usd)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
