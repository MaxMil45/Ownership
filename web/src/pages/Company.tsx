import { useEffect, useState } from "react";
import { findCompanies, getCompany, getCompanyContext, getEvents, getModelScores, getOfficialTrades, getPrices, getTrades, type CompanyResponse } from "../api";
import { OfficialTradeTable, ownerLabel, rangeLabel, sideLabel } from "./Congress";
import { BuySellChart } from "../charts";
import { InsightList, TradeExplanations } from "../ExplainBlocks";
import { summarizeCompany } from "../insights";
import { RangeSwitch } from "../RangeSwitch";
import { InsiderPicker } from "../InsiderPicker";
import { TradeChart } from "../TradeChart";
import { EventList } from "../EventList";
import { CompanyHolders } from "../Holdings";
import { CompanyFunds } from "../FundsHolding";
import { AsOfPanel } from "../AsOfPanel";
import {
  FilingsTimeline,
  GlanceCard,
  IndustryChip,
  PeersCard,
  PlannedSalesCard,
  ProxyFightsCard,
  StatusBadgeView,
  StatusCard,
  TradingPlansCard,
} from "../CompanyContext";
import { HolderView } from "../HolderView";
import { BoardInterlocksCard } from "../BoardInterlocks";
import { OwnershipOverTime } from "../OwnershipOverTime";
import { PrivateRaisesCard } from "../PrivateRaises";
import { OwnershipMap } from "../OwnershipMap";
import { count, daysBefore, money, today } from "../format";
import { hashFor, navigate, type Route } from "../router";
import { ExternalLink, Loaded, ReceiptLink } from "../ui";
import { useAsync } from "../useAsync";
import { WatchButton } from "../WatchButton";
import { WashingtonCard } from "../WashingtonCard";
import { CompanyVotesCard } from "../NpxVotes";
import { useWatchlist } from "../watchlist";

type CompanyTab = "overview" | "insiders" | "holders" | "events" | "all";
const COMPANY_TABS: { id: CompanyTab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "insiders", label: "Insiders & Replay" },
  { id: "holders", label: "Holders & Funds" },
  { id: "events", label: "Events & Congress" },
  { id: "all", label: "All sections" },
];

function parseTab(raw: string | undefined, hasAsOf: boolean, hasFilings: boolean): CompanyTab {
  if (raw === "overview" || raw === "insiders" || raw === "holders" || raw === "events" || raw === "all") {
    return raw;
  }
  if (hasAsOf) return "insiders";
  return hasFilings ? "overview" : "holders";
}

function roles(i: CompanyResponse["insiders"][number]): string {
  const r: string[] = [];
  if (i.director) r.push("director");
  if (i.officer) r.push(i.titles[0] ? `officer (${i.titles[0]})` : "officer");
  if (i.ten_percent_owner) r.push("10% owner");
  if (i.other) r.push("other");
  return r.join(", ") || "insider";
}

/** Type a name or ticker; pick a company. Also shows watched companies for one-click jump. */
function CompanySearch() {
  const [q, setQ] = useState("");
  const [typed, setTyped] = useState("");
  const watchlist = useWatchlist();
  const watchedCompanies = watchlist.items.filter((w) => w.kind === "company");
  useEffect(() => {
    const t = setTimeout(() => setTyped(q.trim()), 250);
    return () => clearTimeout(t);
  }, [q]);
  const found = useAsync((s) => (typed ? findCompanies(typed, s) : Promise.resolve(null)), [typed]);
  return (
    <div className="grid2">
      <div className="card">
        <h2>Find a company</h2>
        <label className="sub" htmlFor="company-q">
          Company name, former name, or ticker
        </label>
        <div style={{ marginTop: 6 }}>
          <input
            id="company-q"
            value={q}
            onChange={(e) => setQ(e.target.value)}
            size={36}
            placeholder="Tesla, TSLA, Nvidia, Facebook…"
            autoFocus
          />
        </div>
        {found.error && <div className="error">{found.error}</div>}
        {found.data && found.data.companies.length === 0 && (
          <div className="muted" style={{ marginTop: 8 }}>
            No company matches. Companies are found by any part of their name, former name, or exact ticker.
          </div>
        )}
        <ul>
          {found.data?.companies.map((c) => (
            <li key={c.cik}>
              <a href={hashFor("/company", { cik: String(c.cik) })}>{c.name}</a>
              {c.ticker ? ` (${c.ticker})` : ""} <span className="muted">CIK {c.cik}</span>
              {c.former_name && <span className="muted"> · formerly {c.former_name}</span>}
            </li>
          ))}
        </ul>
      </div>
      <div className="card">
        <h2>Watched companies</h2>
        {watchedCompanies.length === 0 ? (
          <p className="sub">
            No companies pinned yet. Open any company and click <strong>☆ Watch</strong> to keep it here for quick
            access.
          </p>
        ) : (
          <ul className="watch-list">
            {watchedCompanies.map((w) => (
              <li key={w.cik}>
                <a className="watch-link" href={hashFor("/company", { cik: String(w.cik) })}>
                  {w.ticker && <span className="ticker">{w.ticker}</span>}
                  <span>{w.name}</span>
                </a>
                <button
                  type="button"
                  className="watch-rm"
                  aria-label={`Remove ${w.name} from watchlist`}
                  onClick={() => watchlist.remove(w)}
                >
                  ×
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

export function Company({ route }: { route: Route }) {
  const cik = Number(route.params.cik ?? "");
  const valid = Number.isInteger(cik) && cik > 0;
  const company = useAsync((s) => (valid ? getCompany(cik, s) : Promise.resolve(null)), [cik]);
  const events = useAsync(
    (s) => (valid ? getEvents({ cik: String(cik), limit: 15 }, s) : Promise.resolve(null)),
    [cik],
  );
  const trades = useAsync((s) => (valid ? getTrades({ cik }, s) : Promise.resolve(null)), [cik]);
  const market = useAsync((s) => (valid ? getPrices(cik, s) : Promise.resolve(null)), [cik]);
  const members = useAsync(
    (s) => (valid ? getOfficialTrades({ cik: String(cik), limit: 200 }, s) : Promise.resolve(null)),
    [cik],
  );
  const modelScores = useAsync(
    (s) => (valid ? getModelScores(cik, s).catch(() => null) : Promise.resolve(null)),
    [cik],
  );
  const context = useAsync((s) => (valid ? getCompanyContext(cik, s) : Promise.resolve(null)), [cik]);
  const [years, setYears] = useState<number | null>(5);
  const owner = Number(route.params.owner ?? "") || null;
  const [selected, setSelected] = useState<ReadonlySet<number> | null>(owner ? new Set([owner]) : null);
  const [fade, setFade] = useState(false);
  useEffect(() => setSelected(owner ? new Set([owner]) : null), [cik, owner]);

  if (!valid) return <CompanySearch />;

  return (
    <Loaded state={company}>
      {(c) => {
        if (!c) return null;
        const hasAsOf = Boolean(route.params.as_of && /^\d{4}-\d{2}-\d{2}$/.test(route.params.as_of));
        const tab = parseTab(route.params.tab, hasAsOf, c.filings > 0);
        const setTab = (next: CompanyTab) =>
          navigate("/company", { ...route.params, tab: next === "overview" ? undefined : next });

        const showOverview = tab === "overview" || tab === "all";
        const showInsiders = tab === "insiders" || tab === "all";
        const showHolders = tab === "holders" || tab === "all";
        const showEvents = tab === "events" || tab === "all";

        // 12-month open-market buy/sell KPI summary from trade marks.
        const yearAgo = daysBefore(today(), 365);
        const marks12m = (trades.data?.marks ?? []).filter((m) => m.day >= yearAgo);
        const buys12m = marks12m.filter((m) => m.code === "P");
        const sells12m = marks12m.filter((m) => m.code === "S");
        const buyVal12m = buys12m.reduce((a, m) => a + m.value, 0);
        const sellVal12m = sells12m.reduce((a, m) => a + m.value, 0);

        return (
          <>
            <header className="company-head">
              <div>
                <div className="company-title-row">
                  {c.ticker && <span className="ticker ticker-lg">{c.ticker}</span>}
                  <h2>{c.name}</h2>
                  <WatchButton item={{ kind: "company", cik: c.cik, name: c.name, ticker: c.ticker }} />
                </div>
                {context.data && (context.data.industry || context.data.badge) && (
                  <div className="company-tags">
                    <IndustryChip
                      ctx={context.data}
                      onPeers={() => {
                        if (tab !== "overview" && tab !== "all") setTab("overview");
                        setTimeout(() => document.getElementById("peers")?.scrollIntoView({ block: "start" }), 150);
                      }}
                    />
                    <StatusBadgeView ctx={context.data} />
                  </div>
                )}
                {c.former_names && c.former_names.length > 0 && (
                  <div className="sub">
                    Formerly{" "}
                    {c.former_names
                      .slice(0, 4)
                      .map((f) => `${f.name}${f.to ? ` (until ${f.to.slice(0, 7)})` : ""}`)
                      .join("; ")}
                  </div>
                )}
                <div className="sub">
                  CIK {c.cik} ·{" "}
                  {c.filings > 0
                    ? `${count(c.filings)} insider filings (${c.first_on ?? "?"} to ${c.last_on ?? "?"})`
                    : "no insider filings"}{" "}
                  ·{" "}
                  <ExternalLink url={`https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK=${c.cik}`}>
                    SEC EDGAR
                  </ExternalLink>{" "}
                  · <a href={hashFor("/network", { cik: String(c.cik) })}>Network map</a>{" "}
                  · <a href={hashFor("/company")}>Switch company</a>
                </div>
              </div>
            </header>

            <section className="kpi-strip" aria-label="Company summary">
              <div className="kpi">
                <span className="kpi-label">12m insider buys</span>
                <span className="kpi-val buy-text">
                  {trades.data ? (buys12m.length > 0 ? money(buyVal12m) : "None") : "…"}
                </span>
                <span className="kpi-note">{trades.data ? `${count(buys12m.length)} buy day(s)` : ""}</span>
              </div>
              <div className="kpi">
                <span className="kpi-label">12m insider sales</span>
                <span className="kpi-val sell-text">
                  {trades.data ? (sells12m.length > 0 ? money(sellVal12m) : "None") : "…"}
                </span>
                <span className="kpi-note">{trades.data ? `${count(sells12m.length)} sale day(s)` : ""}</span>
              </div>
              <div className="kpi">
                <span className="kpi-label">Detected events</span>
                <span className="kpi-val">{events.data ? count(events.data.total) : "…"}</span>
                <span className="kpi-note">
                  {events.data && events.data.events[0]?.known_on
                    ? `latest ${events.data.events[0].known_on}`
                    : "across all rules"}
                </span>
              </div>
              <div className="kpi">
                <span className="kpi-label">Congress trades</span>
                <span className="kpi-val">{members.data ? count(members.data.total) : "…"}</span>
                <span className="kpi-note">House PTR filings</span>
              </div>
            </section>

            <nav className="tabs section-tabs" aria-label="Company sections">
              {COMPANY_TABS.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  aria-current={tab === t.id ? "page" : undefined}
                  onClick={() => setTab(t.id)}
                >
                  {t.label}
                  {t.id === "events" && events.data ? ` (${count(events.data.total)})` : ""}
                </button>
              ))}
            </nav>

            {c.filings === 0 && (
              <div className="notice">
                No Forms 3/4/5 in the ledger for this company: foreign companies (which file 20-F or 40-F reports) and
                funds such as ETF trusts have no insiders reporting to the SEC. What funds hold of it, and its events if
                any, are in Holders &amp; Funds and Events &amp; Congress.
              </div>
            )}

            {(tab === "overview" || tab === "holders" || tab === "all") && (
              <OwnershipMap cik={c.cik} name={c.name} ticker={c.ticker} />
            )}

            {showOverview && context.error && <div className="error">Company context: {context.error}</div>}
            {showOverview && context.data && (
              <div className="grid2">
                <GlanceCard ctx={context.data} />
                <PeersCard ctx={context.data} />
              </div>
            )}

            {(tab === "overview" || tab === "insiders" || tab === "all") && c.filings > 0 && (
              <BoardInterlocksCard cik={c.cik} />
            )}

            {showOverview && c.filings > 0 && (
              <>
                <div className="card">
                  <h2>What the filings show</h2>
                  <Loaded state={trades}>
                    {(t) => t && <InsightList lines={summarizeCompany(t.marks, today())} />}
                  </Loaded>
                  <div className="muted">Facts from insiders' own filings: what they bought and sold, not why.</div>
                  {modelScores.data && modelScores.data.scores.length > 0 && (() => {
                    const s = modelScores.data.scores[0]!;
                    return (
                      <div className="sub" style={{ marginTop: 8 }}>
                        <strong>Research estimate</strong> (
                        <a href={hashFor("/models")}>
                          <code>{s.model_id}</code>
                        </a>
                        , {s.known_on}): {(s.prob * 100).toFixed(1)}% ({(s.ci_low * 100).toFixed(1)}–
                        {(s.ci_high * 100).toFixed(1)}%); base rate {(s.base_rate * 100).toFixed(1)}%;{" "}
                        {count(s.similar_n)} similar cases — {modelScores.data.caveat}
                      </div>
                    );
                  })()}
                </div>

                <div className="card">
                  <div style={{ display: "flex", alignItems: "baseline", gap: 12, flexWrap: "wrap" }}>
                    <div>
                      <h2>Insider trades on the price</h2>
                      <div className="sub">
                        Each ▲ is a buy and each ▼ a sale, at the price the insider reported. Hover for details, click
                        to open the filing.
                      </div>
                    </div>
                    <div style={{ marginLeft: "auto" }}>
                      <RangeSwitch years={years} set={setYears} />
                    </div>
                  </div>
                  <Loaded state={trades}>
                    {(t) =>
                      t && (
                        <>
                          <TradeChart
                            market={market.data?.days ?? null}
                            officials={(members.data?.trades ?? [])
                              .filter((m) => m.tx_date)
                              .map((m) => ({
                                day: m.tx_date!,
                                buy: m.tx_type === "P",
                                label: `${m.member} (${ownerLabel(m.owner).toLowerCase()}): ${sideLabel(m.tx_type).toLowerCase()} ${rangeLabel(m.amount_min, m.amount_max, m.amount)} on ${m.tx_date}`,
                                url: m.report_url,
                              }))}
                            marks={t.marks}
                            years={years}
                            selected={selected}
                            others={fade ? "fade" : "hide"}
                          />
                          {selected !== null && (
                            <label className="sub" style={{ display: "inline-flex", gap: 6, marginTop: 6 }}>
                              <input type="checkbox" checked={fade} onChange={(e) => setFade(e.target.checked)} />
                              Show everyone else's trades faded
                            </label>
                          )}
                          <InsiderPicker marks={t.marks} selected={selected} onChange={setSelected} />
                        </>
                      )
                    }
                  </Loaded>
                  <TradeExplanations />
                </div>
              </>
            )}

            {tab === "overview" && (
              <div className="grid2">
                <div className="card">
                  <div className="card-head">
                    <h2>Latest events</h2>
                    <button type="button" className="link-btn" onClick={() => setTab("events")}>
                      See all →
                    </button>
                  </div>
                  <Loaded state={events}>{(e) => e && <EventList events={e.events.slice(0, 6)} />}</Loaded>
                </div>
                {c.filings > 0 && (
                  <div className="card">
                    <div className="card-head">
                      <h2>Latest open-market trades</h2>
                      <button type="button" className="link-btn" onClick={() => setTab("insiders")}>
                        All insiders →
                      </button>
                    </div>
                    <table>
                      <thead>
                        <tr>
                          <th>Date</th>
                          <th>Who</th>
                          <th>Trade</th>
                          <th className="num">Value</th>
                        </tr>
                      </thead>
                      <tbody>
                        {c.trades.slice(0, 8).map((t, n) => (
                          <tr key={`${t.receipt.accession}-${n}`}>
                            <td>{t.transaction_date}</td>
                            <td>{t.owner_name}</td>
                            <td>
                              <ReceiptLink url={t.receipt.url} accession={t.receipt.accession}>
                                {t.code === "P" ? "bought" : "sold"} {t.shares !== null ? count(t.shares) : "?"}
                              </ReceiptLink>
                            </td>
                            <td className="num">{t.value !== null ? money(t.value) : "?"}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                    {c.trades.length === 0 && <div className="empty">No open-market trades.</div>}
                  </div>
                )}
              </div>
            )}

            {showInsiders && c.filings > 0 && (
              <>
                <div className="card">
                  <div className="card-head">
                    <h2>Buying and selling per month</h2>
                    <RangeSwitch years={years} set={setYears} />
                  </div>
                  <div className="sub">Open-market purchases and sales of this company's stock, in dollars.</div>
                  <BuySellChart flow={c.flow} years={years} />
                </div>

                <div className="grid2">
                  <div className="card">
                    <h2>Insiders</h2>
                    <div className="sub">Latest {c.insiders.length}, most recent filer first.</div>
                    <table>
                      <thead>
                        <tr>
                          <th>Name</th>
                          <th>Role</th>
                          <th>Last filed</th>
                          <th className="num">Filings</th>
                        </tr>
                      </thead>
                      <tbody>
                        {c.insiders.map((i) => (
                          <tr key={i.owner_cik}>
                            <td>
                              <a href={hashFor("/lookup", { id: `cik:${i.owner_cik}` })}>{i.name}</a>{" "}
                              <a
                                className="muted"
                                href={hashFor("/company", { cik: String(cik), owner: String(i.owner_cik) })}
                                title="Show only this insider's trades on the chart"
                              >
                                (chart)
                              </a>
                            </td>
                            <td>{roles(i)}</td>
                            <td>{i.last_on}</td>
                            <td className="num">{count(i.filings)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>

                  <div className="card">
                    <h2>Latest open-market trades</h2>
                    <table>
                      <thead>
                        <tr>
                          <th>Date</th>
                          <th>Who</th>
                          <th>Trade</th>
                          <th className="num">Value</th>
                        </tr>
                      </thead>
                      <tbody>
                        {c.trades.map((t, n) => (
                          <tr key={`${t.receipt.accession}-${n}`}>
                            <td>{t.transaction_date}</td>
                            <td>{t.owner_name}</td>
                            <td>
                              <ReceiptLink url={t.receipt.url} accession={t.receipt.accession}>
                                {t.code === "P" ? "bought" : "sold"} {t.shares !== null ? count(t.shares) : "?"}
                              </ReceiptLink>
                            </td>
                            <td className="num">{t.value !== null ? money(t.value) : "?"}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                    {c.trades.length === 0 && <div className="empty">No open-market trades.</div>}
                  </div>
                </div>

                <AsOfPanel
                  cik={c.cik}
                  date={hasAsOf ? route.params.as_of! : null}
                  onDate={(d) => navigate("/company", { ...route.params, tab: "insiders", as_of: d ?? undefined })}
                />
              </>
            )}

            {showHolders && (
              <>
                <HolderView cik={c.cik} />
                <CompanyHolders cik={c.cik} />
                <CompanyFunds cik={c.cik} />
                <OwnershipOverTime cik={c.cik} />
                <CompanyVotesCard cik={c.cik} />
              </>
            )}

            {showEvents && (
              <>
                {context.data && (
                  <>
                    <StatusCard ctx={context.data} />
                    <FilingsTimeline ctx={context.data} />
                    <ProxyFightsCard ctx={context.data} />
                    <PlannedSalesCard ctx={context.data} />
                    <TradingPlansCard ctx={context.data} />
                  </>
                )}
                <PrivateRaisesCard cik={c.cik} />
                <WashingtonCard cik={c.cik} />
                {members.data && members.data.total > 0 && (
                  <div className="card">
                    <h2>Members of Congress who traded it</h2>
                    <div className="sub">
                      {count(members.data.total)} trades reported by House members, newest first (amounts are ranges).{" "}
                      <a href={hashFor("/congress", { ticker: c.ticker ?? undefined })}>All on the Congress page</a>
                    </div>
                    <OfficialTradeTable trades={members.data.trades.slice(0, 15)} />
                  </div>
                )}

                <div className="card">
                  <h2>Events</h2>
                  <Loaded state={events}>
                    {(e) =>
                      e && (
                        <>
                          <EventList events={e.events} />
                          {e.total > e.events.length && (
                            <p>
                              <button type="button" onClick={() => navigate("/events", { cik: String(cik) })}>
                                All {count(e.total)} events
                              </button>
                            </p>
                          )}
                        </>
                      )
                    }
                  </Loaded>
                </div>
              </>
            )}
          </>
        );
      }}
    </Loaded>
  );
}
