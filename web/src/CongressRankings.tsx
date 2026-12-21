import { getMemberCommittees, type CommitteeChoicesResponse, type RankingResponse } from "./api";
import {
  amountText,
  committeeNote,
  companyKey,
  filterParams,
  leftOutText,
  MAX_TOP,
  ORDERS,
  PERIODS,
  RANKING_NOTE,
  sectorRows,
  sectorLabel,
  tradesText,
  SECTORS,
  seatLine,
  sideView,
  WHOSE,
  type CongressFilters,
  type Order,
  type PeriodId,
  type RankSide,
} from "./congressText";
import { count } from "./format";
import { displayName } from "./names";
import { hashFor } from "./router";
import { Loaded, Term } from "./ui";
import { useAsync, type Async } from "./useAsync";

/** One shared set of filters for everything on the Congress page. */
export function FilterBar({
  filters,
  choices,
  onChange,
  onReset,
  canReset,
}: {
  filters: CongressFilters;
  choices: Async<CommitteeChoicesResponse>;
  onChange: (patch: Partial<CongressFilters>) => void;
  onReset: () => void;
  canReset: boolean;
}) {
  const asOf = choices.data?.as_of ?? null;
  return (
    <div className="card congress-filters">
      <div className="filters">
        <div>
          <div className="filter-label" id="cf-period">
            Period (when the trade happened)
          </div>
          <div className="seg" role="group" aria-labelledby="cf-period">
            {PERIODS.map((p) => (
              <button key={p.id} type="button" aria-pressed={filters.period === p.id} onClick={() => onChange({ period: p.id as PeriodId })}>
                {p.label}
              </button>
            ))}
          </div>
        </div>
        <div>
          <div className="filter-label" id="cf-whose">
            Whose account
          </div>
          <div className="seg" role="group" aria-labelledby="cf-whose">
            {WHOSE.map((w) => (
              <button key={w.id} type="button" aria-pressed={filters.owner === w.id} onClick={() => onChange({ owner: w.id })}>
                {w.label}
              </button>
            ))}
          </div>
        </div>
        <label>
          Members who sit on
          <select value={filters.committee} onChange={(e) => onChange({ committee: e.target.value })}>
            <option value="">Any committee</option>
            {(choices.data?.committees ?? []).map((c) => (
              <option key={c.id} value={c.id}>
                {c.name} ({c.traded} of {c.members} have traded)
              </option>
            ))}
            {filters.committee && !(choices.data?.committees ?? []).some((c) => c.id === filters.committee) && (
              <option value={filters.committee}>{filters.committee}</option>
            )}
          </select>
        </label>
        <label>
          Industry
          <select value={filters.sector} onChange={(e) => onChange({ sector: e.target.value })}>
            <option value="">Any industry</option>
            {SECTORS.map((s) => (
              <option key={s.id} value={s.id}>
                {s.label}
              </option>
            ))}
          </select>
        </label>
        {canReset && (
          <button type="button" onClick={onReset}>
            Reset filters
          </button>
        )}
      </div>
      {filters.committee && <p className="muted small">{committeeNote(asOf)}</p>}
    </div>
  );
}

/** Companies the members bought or sold most, under the shared filters. */
export function RankingCard({
  state,
  filters,
  heading,
  onChange,
  onPickCompany,
}: {
  state: Async<RankingResponse>;
  filters: CongressFilters;
  heading: string;
  onChange: (patch: Partial<CongressFilters>) => void;
  onPickCompany: (key: { cik?: string; ticker?: string }) => void;
}) {
  const side: RankSide = filters.rank;
  return (
    <div className="card">
      <div className="card-head">
        <h2>{side === "buy" ? "Most bought" : "Most sold"} companies</h2>
        <div className="seg" role="group" aria-label="Bought or sold">
          <button type="button" aria-pressed={side === "buy"} onClick={() => onChange({ rank: "buy" })}>
            Bought
          </button>
          <button type="button" aria-pressed={side === "sale"} onClick={() => onChange({ rank: "sale" })}>
            Sold
          </button>
        </div>
        <label className="inline-label">
          Order by{" "}
          <select value={filters.order} onChange={(e) => onChange({ order: e.target.value as Order })}>
            {ORDERS.map((o) => (
              <option key={o.id} value={o.id}>
                {o.label}
              </option>
            ))}
          </select>
        </label>
      </div>
      <div className="sub">{heading}</div>
      <Loaded state={state}>
        {(r) => (
          <>
            {r.companies.length === 0 ? (
              <div className="empty">No {side === "buy" ? "purchases" : "sales"} match these filters.</div>
            ) : (
              <div className="scroll-x">
                <table className="rank-table">
                  <thead>
                    <tr>
                      <th>#</th>
                      <th>Company</th>
                      <th>Industry</th>
                      <th className="num">Members</th>
                      <th className="num">Trades</th>
                      <th className="num">Reported amount</th>
                      <th>Latest</th>
                      <th>Who</th>
                    </tr>
                  </thead>
                  <tbody>
                    {r.companies.map((c, i) => {
                      const v = sideView(c, side);
                      const key = companyKey(c);
                      return (
                        <tr key={`${c.issuer_cik ?? ""}-${c.ticker ?? c.name}`}>
                          <td className="num">{i + 1}</td>
                          <td>
                            {c.issuer_cik ? (
                              <a href={hashFor("/company", { cik: String(c.issuer_cik) })}>{displayName(c.name)}</a>
                            ) : (
                              displayName(c.name)
                            )}
                            {c.tickers.map((t) => (
                              <span key={t}>
                                {" "}
                                <button
                                  type="button"
                                  className="linkish ticker"
                                  title={`Show the trades reported as ${t} below`}
                                  onClick={() => onPickCompany({ ticker: t })}
                                >
                                  {t}
                                </button>
                              </span>
                            ))}
                            {!c.ticker && key.cik && (
                              <>
                                {" "}
                                <button type="button" className="linkish ticker" onClick={() => onPickCompany(key)}>
                                  trades
                                </button>
                              </>
                            )}
                          </td>
                          <td>
                            {c.sector === "?" ? <span className="muted">none on file</span> : (
                              <button
                                type="button"
                                className="linkish"
                                title={c.sic_description ?? c.sector_name}
                                onClick={() => onChange({ sector: c.sector })}
                              >
                                {c.sector_name}
                              </button>
                            )}
                          </td>
                          <td className="num">{count(v.members)}</td>
                          <td className="num">{count(v.trades)}</td>
                          <td className="num">{amountText(v.low, v.high, v.open)}</td>
                          <td>{c.latest ?? ""}</td>
                          <td>
                            {v.top.map((m, j) => (
                              <span key={m.bioguide}>
                                {j > 0 && ", "}
                                <a href={hashFor("/congress", { bioguide: m.bioguide, ...filterParams(filters, true) })}>{m.name}</a>
                              </span>
                            ))}
                            {v.members > v.top.length && <span className="muted"> and {count(v.members - v.top.length)} more</span>}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
            <div className="pager">
              <span className="muted" aria-live="polite">
                Showing {count(r.companies.length)} of {count(r.companies_total)} companies
              </span>
              {filters.top < Math.min(MAX_TOP, r.companies_total) && (
                <button type="button" onClick={() => onChange({ top: Math.min(MAX_TOP, filters.top + 25) })}>
                  Show more
                </button>
              )}
            </div>
            <p className="muted small">{RANKING_NOTE}</p>
            {leftOutText(r) && <p className="muted small">{leftOutText(r)}</p>}
            <p className="muted small">
              A company is found by its SEC number when the report gave a ticker we know, else by ticker alone. Members who
              both bought and sold are counted on each side. Words: <Term id="ptr" />.
            </p>
          </>
        )}
      </Loaded>
    </div>
  );
}

/** Buys and sales by industry; the table is the text form of the bars. */
export function SectorCard({
  state,
  filters,
  onPickSector,
}: {
  state: Async<RankingResponse>;
  filters: CongressFilters;
  onPickSector: (sector: string) => void;
}) {
  return (
    <div className="card">
      <h2>By industry</h2>
      <div className="sub">
        Buys and sales under the same filters except the industry one, by the company's SEC industry division. Companies
        with no industry code on file are their own row, so the rows add up to the whole.
      </div>
      <Loaded state={state}>
        {(r) => {
          const rows = sectorRows(r.sectors);
          if (rows.length === 0) return <div className="empty">No trades match these filters.</div>;
          return (
            <div className="scroll-x">
              <table className="rank-table sector-table">
                <caption className="sr-only">Trades by industry, buys and sales</caption>
                <thead>
                  <tr>
                    <th>Industry</th>
                    <th className="num">Companies</th>
                    <th>
                      <span className="legend-swatch buy-swatch" aria-hidden="true" /> Buys
                    </th>
                    <th>
                      <span className="legend-swatch sell-swatch" aria-hidden="true" /> Sales
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((s) => (
                    <tr key={s.sector} className={filters.sector === s.sector ? "picked" : undefined}>
                      <td>
                        <button
                          type="button"
                          className="linkish"
                          aria-pressed={filters.sector === s.sector}
                          onClick={() => onPickSector(filters.sector === s.sector ? "" : s.sector)}
                        >
                          {sectorLabel(s.sector)}
                        </button>
                      </td>
                      <td className="num">{count(s.companies)}</td>
                      <td>
                        <div className="rank-bar" aria-hidden="true">
                          <div className="bar-buy" style={{ width: `${s.buyWidth}%` }} />
                        </div>
                        <div className="small">
                          {tradesText(s.buys)}{s.buyText && <span className="muted"> · {s.buyText}</span>}
                        </div>
                      </td>
                      <td>
                        <div className="rank-bar" aria-hidden="true">
                          <div className="bar-sell" style={{ width: `${s.saleWidth}%` }} />
                        </div>
                        <div className="small">
                          {tradesText(s.sales)}{s.saleText && <span className="muted"> · {s.saleText}</span>}
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          );
        }}
      </Loaded>
    </div>
  );
}

/** One member's committees at the stored snapshot, beside their trades. */
export function MemberSeats({ bioguide }: { bioguide: string }) {
  const seats = useAsync((s) => getMemberCommittees(bioguide, s), [bioguide]);
  return (
    <div className="card">
      <h2>Committees</h2>
      <Loaded state={seats}>
        {(d) =>
          d.committees.length === 0 ? (
            <div className="muted">No committee seat on file{d.as_of ? ` as of ${d.as_of}` : ""}.</div>
          ) : (
            <>
              <ul className="seat-list">
                {d.committees.map((c) => (
                  <li key={c.id}>
                    {seatLine(c)}
                    {c.subcommittees.length > 0 && (
                      <ul>
                        {c.subcommittees.map((s) => (
                          <li key={s.id}>{seatLine(s)}</li>
                        ))}
                      </ul>
                    )}
                  </li>
                ))}
              </ul>
              <p className="muted small">{committeeNote(d.as_of)}</p>
            </>
          )
        }
      </Loaded>
    </div>
  );
}
