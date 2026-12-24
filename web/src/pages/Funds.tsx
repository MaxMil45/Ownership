import { useEffect, useState } from "react";
import { findFunds, getManagers } from "../api";
import { count, money } from "../format";
import { FundTabs } from "../FundTabs";
import { quarterName } from "../holdingsText";
import { displayName } from "../names";
import { hashFor, type Route } from "../router";
import { Loaded, Term } from "../ui";
import { useAsync } from "../useAsync";

const PAGE = 50;
const SORTS = ["value", "positions", "name"];

export function Funds({ route }: { route: Route }) {
  const q = (route.params.q ?? "").slice(0, 100).trim();
  const sort = SORTS.includes(route.params.sort ?? "") ? route.params.sort! : "value";
  const page = Math.max(0, Number(route.params.page ?? "0") || 0);
  const [draft, setDraft] = useState(q);
  useEffect(() => setDraft(q), [q]);

  const list = useAsync(
    (s) => getManagers({ q: q || undefined, sort, limit: PAGE, offset: page * PAGE }, s),
    [q, sort, page],
  );

  const go = (next: { q?: string; sort?: string; page?: number }) => {
    const merged = { q, sort, page: 0, ...next };
    window.location.hash = hashFor("/funds", {
      q: merged.q || undefined,
      sort: merged.sort === "value" ? undefined : merged.sort,
      page: merged.page ? String(merged.page) : undefined,
    });
  };

  const head = (field: string, label: string, num = true) => (
    <th className={num ? "num" : undefined} aria-sort={sort === field ? (field === "name" ? "ascending" : "descending") : "none"}>
      <button type="button" className="sort-head" onClick={() => go({ sort: field })}>
        {label}
        {sort === field ? (field === "name" ? " ▲" : " ▼") : ""}
      </button>
    </th>
  );

  return (
    <>
      <FundTabs path="/funds" />
      <form
        className="filters"
        role="search"
        onSubmit={(e) => {
          e.preventDefault();
          go({ q: draft.trim() });
        }}
      >
        <label>
          Manager name
          <input value={draft} onChange={(e) => setDraft(e.target.value)} maxLength={100} size={30} placeholder="Berkshire" />
        </label>
        <button className="primary" type="submit">
          Search
        </button>
        {q && (
          <button type="button" onClick={() => go({ q: "" })}>
            Clear
          </button>
        )}
      </form>

      <Loaded state={list}>
        {(r) => (
          <div className="card">
            <h2>{q ? `Managers matching “${q}”` : "Largest managers"}</h2>
            <div className="sub">
              {q
                ? `${count(r.total)} found, each at its own latest loaded quarter.`
                : r.period
                  ? `${count(r.total)} managers reported ${quarterName(r.period)}, the latest quarter most have filed.`
                  : "No managers are listed yet: load 13F data (oe bulk-13f), or run oe f13-moves once for data loaded earlier."}{" "}
              Value and positions are the stock they reported in <Term id="13f">Form 13F</Term> at the quarter end; options,
              bonds and share counts that cannot be right are left out. Reports are filed up to 45 days later.
            </div>
            {r.managers.length === 0 ? (
              <div className="empty">No manager matches. 13F covers managers with over $100 million in US stocks.</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    {head("name", "Manager", false)}
                    <th>Latest quarter</th>
                    {head("positions", "Positions")}
                    {head("value", "Stock value")}
                    <th className="num">Quarters loaded</th>
                    <th>Changes</th>
                  </tr>
                </thead>
                <tbody>
                  {r.managers.map((m) => (
                    <tr key={m.cik}>
                      <td>
                        <a href={hashFor("/lookup", { name: m.name, key: `cik:${m.cik}` })}>{displayName(m.name)}</a>
                      </td>
                      <td>{quarterName(m.period)}</td>
                      <td className="num">{count(m.positions)}</td>
                      <td className="num">{money(m.value_usd)}</td>
                      <td className="num">{count(m.quarters)}</td>
                      <td>
                        {m.quarters > 1 ? (
                          <a href={hashFor("/funds/compare", { cik: String(m.cik) })}>Compare quarters</a>
                        ) : (
                          <span className="muted">one quarter only</span>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            {(page > 0 || (page + 1) * PAGE < r.total) && (
              <div className="pager">
                <button type="button" disabled={page === 0} onClick={() => go({ page: page - 1 })}>
                  Previous
                </button>
                <span className="muted" aria-live="polite">
                  {count(page * PAGE + 1)}–{count(Math.min(r.total, page * PAGE + r.managers.length))} of {count(r.total)}
                </span>
                <button type="button" disabled={(page + 1) * PAGE >= r.total} onClick={() => go({ page: page + 1 })}>
                  Next
                </button>
              </div>
            )}
          </div>
        )}
      </Loaded>

      {q.length >= 3 && <MutualFunds q={q} />}
    </>
  );
}

/** Mutual funds and ETFs of the same name: they report on another form, with its own page. */
function MutualFunds({ q }: { q: string }) {
  const f = useAsync((s) => findFunds(q, s), [q]);
  if (!f.data || f.data.funds.length === 0) return null;
  return (
    <div className="card">
      <h2>Mutual funds and ETFs</h2>
      <div className="sub">
        These file <Term id="nport">Form N-PORT</Term>, not 13F: one page per fund, with what it held at its latest report.
      </div>
      <table>
        <thead>
          <tr>
            <th>Fund</th>
            <th>Registrant</th>
            <th>Report date</th>
          </tr>
        </thead>
        <tbody>
          {f.data.funds.map((x) => (
            <tr key={x.id}>
              <td>
                <a href={hashFor("/fund", { id: x.id })}>{x.name}</a>
              </td>
              <td>{displayName(x.registrant)}</td>
              <td>{x.report_date}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
