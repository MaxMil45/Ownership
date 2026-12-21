import { useEffect, useRef, useState } from "react";
import { getActiveMembers, getCommitteeChoices, getOfficialRankings, getOfficialTrades, type OfficialTrade } from "../api";
import { FilterBar, MemberSeats, RankingCard, SectorCard } from "../CongressRankings";
import {
  DEFAULT_TOP,
  filterParams,
  filterSummary,
  periodSince,
  rankingQuery,
  readFilters,
  type CongressFilters,
} from "../congressText";
import { count, money, today } from "../format";
import { hashFor, type Route } from "../router";
import { ExternalLink, Loaded } from "../ui";
import { useAsync } from "../useAsync";
import { WashingtonCard } from "../WashingtonCard";

const OWNER: Record<string, string> = { SP: "Spouse", JT: "Joint", DC: "Child" };
const PAGE = 50;

export function ownerLabel(code: string | null): string {
  return code ? (OWNER[code] ?? code) : "Self";
}

export function sideLabel(t: string): string {
  return t === "P" ? "Buy" : t === "E" ? "Exchange" : t === "S (partial)" ? "Partial sale" : "Sale";
}

export function rangeLabel(min: number | null, max: number | null, written: string): string {
  if (min === null) return written || "?";
  if (max === null) return `over ${money(min - 1)}`;
  return min === max ? money(min) : `${money(min)}–${money(max)}`;
}

/** Trades as a table; `member` false hides the member column (one member's page). */
export function OfficialTradeTable({ trades, member = true }: { trades: OfficialTrade[]; member?: boolean }) {
  if (trades.length === 0) return <div className="empty">No trades match.</div>;
  return (
    <table>
      <thead>
        <tr>
          <th>Traded</th>
          {member && <th>Member</th>}
          <th>Whose</th>
          <th>Trade</th>
          <th>Asset</th>
          <th className="num">Amount</th>
          <th>Reported</th>
        </tr>
      </thead>
      <tbody>
        {trades.map((t) => (
          <tr key={`${t.doc_id}-${t.line_no}`}>
            <td>{t.tx_date ?? "?"}</td>
            {member && (
              <td>
                <a href={hashFor("/congress", { bioguide: t.bioguide ?? undefined })}>{t.member}</a>
              </td>
            )}
            <td>{ownerLabel(t.owner)}</td>
            <td className={t.tx_type === "P" ? "buy-text" : t.tx_type.startsWith("S") ? "sell-text" : ""}>
              {sideLabel(t.tx_type)}
            </td>
            <td>
              {t.issuer_cik ? (
                <a href={hashFor("/company", { cik: String(t.issuer_cik) })}>{t.asset}</a>
              ) : (
                t.asset
              )}
              {t.description && <div className="muted">{t.description}</div>}
            </td>
            <td className="num">{rangeLabel(t.amount_min, t.amount_max, t.amount)}</td>
            <td>
              <ExternalLink url={t.report_url}>{t.filed_on ?? "report"}</ExternalLink>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Active({ since, owner, committee, onPick }: { since?: string; owner?: string; committee?: string; onPick: (b: string) => void }) {
  const a = useAsync((s) => getActiveMembers({ since, owner, committee }, s), [since, owner, committee]);
  return (
    <div className="card">
      <h2>Most active traders</h2>
      <div className="sub">Members with the most reported trades under the filters above, except industry.</div>
      <Loaded state={a}>
        {(d) =>
          d.members.length === 0 ? (
            <div className="empty">No member has trades under these filters.</div>
          ) : (
            <div className="scroll-x">
              <table>
                <thead>
                  <tr>
                    <th>Member</th>
                    <th className="num">Trades</th>
                    <th className="num">Buys</th>
                    <th className="num">Sales</th>
                    <th className="num">Reported value</th>
                    <th>Most traded</th>
                    <th>Latest</th>
                  </tr>
                </thead>
                <tbody>
                  {d.members.map((m) => (
                    <tr key={m.bioguide}>
                      <td>
                        <button type="button" className="linkish" onClick={() => onPick(m.bioguide)}>
                          {m.name}
                        </button>
                      </td>
                      <td className="num">{count(m.trades)}</td>
                      <td className="num">{count(m.buys)}</td>
                      <td className="num">{count(m.sales)}</td>
                      <td className="num">
                        {money(m.low_total)}–{money(m.high_total)}
                      </td>
                      <td>{m.top_tickers.join(", ")}</td>
                      <td>{m.last_trade ?? ""}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )
        }
      </Loaded>
    </div>
  );
}

export function Congress({ route }: { route: Route }) {
  const p = route.params;
  const page = Math.max(0, Number(p.page ?? "0") || 0);
  const focused = Boolean(p.bioguide || p.ticker || p.cik);
  const filters = readFilters(p, focused);
  const day = today();
  const since = periodSince(filters.period, day);
  const [ticker, setTicker] = useState(p.ticker ?? "");
  useEffect(() => setTicker(p.ticker ?? ""), [p.ticker]);

  // The address holds every choice, so a view can be bookmarked or shared.
  const link = (patch: Record<string, string | undefined>) =>
    (window.location.hash = hashFor("/congress", { ...p, page: undefined, ...patch }));
  // Choosing a member or company (or going back to everyone) keeps the period and the
  // other filters you are looking at, whatever the page's default for that view is.
  const go = (patch: Record<string, string | undefined>) => {
    const to = { bioguide: p.bioguide, ticker: p.ticker, cik: p.cik, ...patch };
    link({ ...filterParams(filters, Boolean(to.bioguide || to.ticker || to.cik)), ...patch });
  };
  const change = (patch: Partial<CongressFilters>) => {
    // A new filter starts the list over; "show more" keeps its size.
    const next = { ...filters, top: DEFAULT_TOP, ...patch };
    link(filterParams(next, focused));
  };
  const hasFilter = filters.owner || filters.committee || filters.sector || p.period || p.rank || p.order || p.top;

  const ranking = useAsync((s) => getOfficialRankings(rankingQuery(filters, day), s), [JSON.stringify(rankingQuery(filters, day))]);
  const choices = useAsync((s) => getCommitteeChoices(s), []);
  const committeeName = filters.committee
    ? (choices.data?.committees.find((c) => c.id === filters.committee)?.name ?? filters.committee)
    : null;

  const tradeFilter = {
    bioguide: p.bioguide || undefined,
    ticker: p.ticker || undefined,
    cik: !p.ticker && p.cik ? p.cik : undefined,
    side: p.side || undefined,
    since,
    owner: filters.owner || undefined,
    committee: filters.committee || undefined,
    limit: PAGE,
    offset: page * PAGE,
  };
  const trades = useAsync((s) => getOfficialTrades(tradeFilter, s), [JSON.stringify(tradeFilter)]);

  // One company chosen (by CIK, or by the ticker its trades are linked under).
  const chosen =
    Number(p.cik) || (p.ticker ? (trades.data?.trades.find((t) => t.issuer_cik)?.issuer_cik ?? 0) : 0);

  // Picking a company moves the list into view.
  const listRef = useRef<HTMLDivElement>(null);
  const first = useRef(true);
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    if (p.ticker || p.cik) listRef.current?.scrollIntoView({ block: "start" });
  }, [p.ticker, p.cik]);

  return (
    <>
      <div className="notice">
        Members of the House report each stock trade above $1,000 within 45 days, in ranges (for example
        $1,001–$15,000), not exact amounts, including their spouse's and children's. The rankings count trades as
        reported, so they trail what happened by up to 45 days. Read from the reports the House Clerk publishes;
        scanned paper reports are listed in Lookup but not read. These reports may not be used commercially
        (5 U.S.C. 13107). Senators are not included yet.
      </div>
      <FilterBar
        filters={filters}
        choices={choices}
        onChange={change}
        onReset={() => link({ period: undefined, owner: undefined, committee: undefined, sector: undefined, rank: undefined, order: undefined, top: undefined })}
        canReset={Boolean(hasFilter)}
      />
      {!p.bioguide && (
        <>
          <RankingCard
            state={ranking}
            filters={filters}
            heading={filterSummary(filters, committeeName)}
            onChange={change}
            onPickCompany={(k) => go({ ticker: k.ticker, cik: k.cik, bioguide: undefined })}
          />
          <SectorCard state={ranking} filters={filters} onPickSector={(s) => change({ sector: s })} />
        </>
      )}
      {!p.bioguide && !p.ticker && !p.cik && (
        <Active since={since} owner={filters.owner || undefined} committee={filters.committee || undefined} onPick={(b) => go({ bioguide: b })} />
      )}
      {p.bioguide && <MemberSeats bioguide={p.bioguide} />}
      {!p.bioguide && (p.cik || p.ticker) && chosen > 0 && <WashingtonCard cik={chosen} />}

      <div className="card" ref={listRef}>
        <form
          className="filters"
          onSubmit={(e) => {
            e.preventDefault();
            go({ ticker: ticker.trim() || undefined, cik: undefined });
          }}
        >
          <label>
            Ticker
            <input value={ticker} onChange={(e) => setTicker(e.target.value)} size={8} placeholder="NVDA" />
          </label>
          <div className="seg" role="group" aria-label="Buys or sales">
            {[
              ["", "All"],
              ["buy", "Buys"],
              ["sale", "Sales"],
            ].map(([v, l]) => (
              <button key={v} type="button" aria-pressed={(p.side ?? "") === v} onClick={() => link({ side: v || undefined })}>
                {l}
              </button>
            ))}
          </div>
          <button className="primary" type="submit">
            Search
          </button>
          {focused || p.side ? (
            <button type="button" onClick={() => go({ bioguide: undefined, ticker: undefined, cik: undefined, side: undefined })}>
              Everyone
            </button>
          ) : null}
        </form>
        <Loaded state={trades}>
          {(t) => (
            <>
              <h2>
                {p.bioguide && t.trades[0] ? (
                  <>
                    {t.trades[0].member}'s trades ·{" "}
                    <a className="muted" href={hashFor("/lookup", { name: t.trades[0].member })}>
                      profile
                    </a>
                  </>
                ) : p.ticker || p.cik ? (
                  `Trades in ${p.ticker ?? `company ${p.cik}`}`
                ) : (
                  "Latest trades"
                )}
              </h2>
              <div className="sub">
                {count(t.total)} trades{since ? ` since ${since}` : ""}, newest first
                {filters.sector ? " (the industry filter does not apply to this list)" : ""}
              </div>
              <div className="scroll-x">
                <OfficialTradeTable trades={t.trades} member={!p.bioguide} />
              </div>
              <div className="pager">
                <button type="button" disabled={page === 0} onClick={() => link({ page: page > 1 ? String(page - 1) : undefined })}>
                  Newer
                </button>
                <span className="muted" aria-live="polite">
                  {t.total === 0 ? "0" : `${page * PAGE + 1}–${Math.min(t.total, page * PAGE + t.trades.length)}`} of {count(t.total)}
                </span>
                <button type="button" disabled={(page + 1) * PAGE >= t.total} onClick={() => link({ page: String(page + 1) })}>
                  Older
                </button>
              </div>
            </>
          )}
        </Loaded>
      </div>
    </>
  );
}
