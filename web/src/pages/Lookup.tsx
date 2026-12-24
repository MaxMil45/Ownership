import { useEffect, useMemo, useRef, useState } from "react";
import {
  getInvestor,
  getInvestorCard,
  getOfficialTrades,
  getOutcomes,
  getPrices,
  getTrades,
  lookup,
  type Candidate,
  type InvestorView,
} from "../api";
import { OfficialTradeTable } from "./Congress";
import { inShort, kindLabel, oneLine, termText } from "../describe";
import { FundHoldings } from "../Holdings";
import { FilerVotesCard } from "../NpxVotes";
import { InvestorNotices } from "../InvestorNotices";
import { InvestorFormD } from "../PrivateRaises";
import { InvestorPanel } from "../InvestorPanel";
import { relationSummaryLine } from "../investorText";
import { Explain, InsightList } from "../ExplainBlocks";
import { summarizeOfficial, summarizePerson, trackRecord } from "../insights";
import { RangeSwitch } from "../RangeSwitch";
import { TradeChart } from "../TradeChart";
import { count, money, percent, today } from "../format";
import { hashFor, type Route } from "../router";
import { ExternalLink, OnThisPage, ReceiptLink } from "../ui";
import { Name } from "../EventList";
import { displayName } from "../names";
import { useAsync } from "../useAsync";
import { WatchButton } from "../WatchButton";

function roleText(r: Candidate["roles"][number]): string {
  const parts: string[] = [];
  if (r.director) parts.push("director");
  if (r.officer) parts.push(r.titles[0] ? `officer (${r.titles[0]})` : "officer");
  if (r.ten_percent_owner) parts.push("10% owner");
  if (r.other) parts.push("other");
  return parts.length ? parts.join(", ") : "insider";
}

/** A member of Congress's trades, read from their House reports. */
function MemberTrades({ bioguide }: { bioguide: string }) {
  const t = useAsync((s) => getOfficialTrades({ bioguide, limit: 500 }, s), [bioguide]);
  if (t.error) return <div className="error">{t.error}</div>;
  if (!t.data) return <div className="muted">Reading their trades...</div>;
  if (t.data.total === 0) return <div className="muted">No transactions read from their reports.</div>;
  return (
    <>
      <h2>Their trades</h2>
      <InsightList lines={summarizeOfficial(t.data.trades)} />
      <OfficialTradeTable trades={t.data.trades.slice(0, 10)} member={false} />
      <p>
        <a href={hashFor("/congress", { bioguide })}>All {count(t.data.total)} trades</a>
      </p>
    </>
  );
}

/** One person's trades at one company, on the price everyone traded at. */
function PersonChart({ issuer, owner }: { issuer: number; owner: number }) {
  const [open, setOpen] = useState(false);
  const [others, setOthers] = useState(false);
  const [years, setYears] = useState<number | null>(null);
  const only = useMemo(() => new Set([owner]), [owner]);
  // Fetched only once someone opens it: a company's trades can be large.
  const t = useAsync((s) => (open ? getTrades({ cik: issuer }, s) : Promise.resolve(null)), [open, issuer]);
  const market = useAsync((s) => (open ? getPrices(issuer, s) : Promise.resolve(null)), [open, issuer]);
  return (
    <details className="person-chart" onToggle={(e) => setOpen((e.target as HTMLDetailsElement).open)}>
      <summary>Show on the price chart</summary>
      {t.error && <div className="error">{t.error}</div>}
      {open && !t.data && !t.error && <div className="muted">Loading the company's trades…</div>}
      {t.data && (
        <>
          <div style={{ display: "flex", gap: 12, alignItems: "center", flexWrap: "wrap", margin: "6px 0" }}>
            <RangeSwitch years={years} set={setYears} />
            <label className="sub" style={{ display: "inline-flex", gap: 6 }}>
              <input type="checkbox" checked={others} onChange={(e) => setOthers(e.target.checked)} />
              Also show the other insiders' trades (faded)
            </label>
          </div>
          <TradeChart
            marks={t.data.marks}
            market={market.data?.days ?? null}
            years={years}
            selected={only}
            others={others ? "fade" : "hide"}
          />
          <div className="muted">
            The line is the price all insiders of the company traded at, so you can see what the stock was doing
            around each of this person's trades.
          </div>
        </>
      )}
    </details>
  );
}

/** An insider's buying and selling pattern at each company. */
function Patterns({ cik }: { cik: number }) {
  const t = useAsync((s) => getTrades({ owner: cik }, s), [cik]);
  // Their record, when prices are imported (an empty list otherwise).
  const record = useAsync((s) => getOutcomes({ owner: cik }, s), [cik]);
  if (t.error) return <div className="error">{t.error}</div>;
  if (!t.data) return <div className="muted">Reading their trades…</div>;
  const people = summarizePerson(t.data.marks, today());
  if (people.length === 0) return null;
  return (
    <>
      <h2>Buying and selling, company by company</h2>
      {people.map((p) => (
        <div key={p.issuer_cik} className="pattern">
          <div>
            <strong>{p.label}</strong> ·{" "}
            <a href={hashFor("/company", { cik: String(p.issuer_cik), owner: String(cik) })}>
              see their trades on the chart
            </a>
          </div>
          <InsightList
            lines={(() => {
              const r = record.data ? trackRecord(record.data.outcomes, p.issuer_cik) : null;
              return r ? [...p.lines, r] : p.lines;
            })()}
          />
          <PersonChart issuer={p.issuer_cik} owner={cik} />
        </div>
      ))}
      <div className="muted">From their own filings: what they did, not why.</div>
      <div className="explain-row">
        <Explain topic="buy" title="What does a buy mean?" />
        <Explain topic="sell" title="What does a sale mean?" />
      </div>
    </>
  );
}

const MAX_PATTERN_CIKS = 3;

function candidateCiks(c: Candidate): number[] {
  const keys = c.linked_keys && c.linked_keys.length > 0 ? [c.key, ...c.linked_keys] : [c.key];
  const out: number[] = [];
  for (const k of keys) {
    if (k.startsWith("cik:")) {
      const n = Number(k.slice(4));
      if (Number.isFinite(n) && n > 0 && !out.includes(n)) out.push(n);
    }
  }
  return out;
}

function CandidateCard({
  c,
  investorSlot,
}: {
  c: Candidate;
  /** When provided (even while loading), skips a duplicate `/v1/investor` request. */
  investorSlot?: { data: InvestorView | null };
}) {
  const lookupKey = c.investor_id ?? c.key;
  const invReq = useAsync(
    (s) => (investorSlot === undefined ? getInvestor(lookupKey, s) : Promise.resolve(null)),
    [investorSlot === undefined ? lookupKey : ""],
  );
  const inv = investorSlot !== undefined ? investorSlot.data : (invReq.data?.investor ?? null);
  const redirectedFrom = c.redirected_from ?? inv?.redirected_from ?? null;
  const ciks = candidateCiks(c);
  const fundCik = c.fund?.cik ?? (c.kinds.includes("fund") ? (ciks[0] ?? null) : null);
  const insiderCiks = c.kinds.includes("insider") ? ciks.slice(0, MAX_PATTERN_CIKS) : [];
  const hasFormD = inv !== null && inv.identities.some((i) => i.key.startsWith("fd:"));
  const hasNoticeIds =
    insiderCiks.length > 0 ||
    (inv !== null && inv.identities.some((i) => i.key.startsWith("f144:") || i.key.startsWith("i408:")));

  const sections = useRef<HTMLDivElement>(null);
  useEffect(() => {
    document.title = `${displayName(c.display_name)} · Ownership Engine`;
  }, [c.display_name]);
  // A member's first and last dates are their terms in office, not filings.
  const onlyMember = c.official !== null && ciks.length === 0;

  return (
    <div className="card candidate" ref={sections}>
      {redirectedFrom && (
        <div className="notice">
          Redirected from <code>{redirectedFrom}</code> (merged by a reviewed correction).
        </div>
      )}
      <div className="company-title-row">
        <h1>
          <Name name={c.display_name} />
        </h1>
        <WatchButton
          item={{
            kind: "investor",
            id: c.investor_id ?? c.key,
            name: c.display_name,
            sub: c.kinds[0] ? kindLabel(c.kinds[0]) : undefined,
          }}
        />
      </div>
      <div className="sub">
        {c.kinds.map((k) => (
          <span className={`tag kind-${k}`} key={k}>
            {kindLabel(k)}
          </span>
        ))}
        {onlyMember
          ? `${count(c.official!.reports)} trade report${c.official!.reports === 1 ? "" : "s"}`
          : `${count(c.filings)} filing${c.filings === 1 ? "" : "s"}, ${c.first_on ?? "?"} to ${c.last_on ?? "?"}`}{" "}
        ·{" "}
        <span className="muted">
          {c.key.startsWith("cik:")
            ? `SEC CIK ${c.key.slice(4)}`
            : c.key.startsWith("bioguide:")
              ? `Bioguide ${c.key.slice(9)}`
              : "no SEC number (named in 13D/G filings)"}
        </span>
        {!c.exact && <span className="muted"> · partial name match</span>}
        {" · "}
        <a href={hashFor("/network", { id: c.investor_id ?? c.key })}>Network map →</a>
      </div>
      {c.other_names.length > 0 && (
        <div className="muted">Also filed as: {c.other_names.slice(0, 4).join("; ")}</div>
      )}
      <div className="in-short">
        <h2 data-skip>In short</h2>
        {inShort(c).map((line, i) => (
          <p key={i}>{line}</p>
        ))}
      </div>
      <OnThisPage root={sections} />

      {c.roles.length > 0 && (
        <section className="profile-section">
          <h2>Roles in companies</h2>
          <table>
            <thead>
              <tr>
                <th>Company</th>
                <th>Role</th>
                <th>Period</th>
                <th className="num">Filings</th>
              </tr>
            </thead>
            <tbody>
              {c.roles.map((r) => (
                <tr key={r.issuer_cik}>
                  <td>
                    {r.ticker && <span className="ticker">{r.ticker}</span>}{" "}
                    <a href={hashFor("/company", { cik: String(r.issuer_cik) })}><Name name={r.issuer_name} /></a>
                  </td>
                  <td>{roleText(r)}</td>
                  <td className="num">
                    {r.first_on} – {r.last_on}
                  </td>
                  <td className="num">{count(r.filings)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}

      {fundCik !== null && <FundHoldings cik={fundCik} />}
      {fundCik !== null && <FilerVotesCard of={{ cik: fundCik }} />}

      {insiderCiks.map((cik) => (
        <Patterns key={cik} cik={cik} />
      ))}
      {hasNoticeIds && <InvestorNotices investorKey={lookupKey} />}
      {hasFormD && <InvestorFormD investorKey={lookupKey} />}

      {c.trades.length > 0 && (
        <section className="profile-section">
          <h2>Latest open-market trades</h2>
          <table>
            <thead>
              <tr>
                <th>Date</th>
                <th>Company</th>
                <th>Side</th>
                <th className="num">Shares</th>
                <th className="num">Value</th>
                <th>Filed</th>
              </tr>
            </thead>
            <tbody>
              {c.trades.map((t, i) => (
                <tr key={i}>
                  <td className="num">{t.transaction_date}</td>
                  <td>{t.ticker ? <span className="ticker">{t.ticker}</span> : t.issuer_name}</td>
                  <td className={t.code === "P" ? "buy-text" : "sell-text"}>
                    {t.code === "P" ? "Buy" : "Sale"}
                  </td>
                  <td className="num">{t.shares !== null ? count(t.shares) : "?"}</td>
                  <td className="num">{t.value !== null ? money(t.value) : "–"}</td>
                  <td>
                    <ReceiptLink url={t.receipt.url} accession={t.receipt.accession}>
                      {t.receipt.known_on}
                    </ReceiptLink>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}

      {c.holdings.length > 0 && (
        <section className="profile-section">
          <h2>Stakes over 5% (Schedule 13D/13G)</h2>
          <table>
            <thead>
              <tr>
                <th>Form</th>
                <th>Company</th>
                <th>Class</th>
                <th className="num">Stake</th>
                <th>Filed</th>
              </tr>
            </thead>
            <tbody>
              {c.holdings.map((h) => (
                <tr key={h.receipt.accession}>
                  <td>{h.submission_type}</td>
                  <td>
                    <a href={hashFor("/company", { cik: String(h.issuer_cik) })}><Name name={h.issuer_name} /></a>
                  </td>
                  <td>{h.class_title}</td>
                  <td className="num">{h.percent !== null ? percent(h.percent) : "–"}</td>
                  <td>
                    <ReceiptLink url={h.receipt.url} accession={h.receipt.accession}>
                      {h.receipt.known_on}
                    </ReceiptLink>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}

      {c.contests.length > 0 && (
        <>
          <h2>Proxy fights (contested proxy filings)</h2>
          <ul>
            {c.contests.map((k) => (
              <li key={k.receipt.accession}>
                {k.form} about {k.subject_name}; filed {k.receipt.known_on} ·{" "}
                <ReceiptLink url={k.receipt.url} accession={k.receipt.accession}>filing</ReceiptLink>
              </li>
            ))}
          </ul>
        </>
      )}

      {c.official && (
        <>
          <h2>In Congress</h2>
          <div className="sub">Terms: {c.official.terms.slice(0, 3).map(termText).join("; ")}</div>
          {c.official.committees.length > 0 && (
            <div className="sub">
              Committees: {c.official.committees.map((m) => (m.title ? `${m.name} (${m.title})` : m.name)).join("; ")}
            </div>
          )}
          <MemberTrades bioguide={c.official.bioguide} />
          {c.official.reports > 0 && (
            <>
              <p className="sub">
                {count(c.official.reports)} House periodic transaction report
                {c.official.reports === 1 ? "" : "s"}, {c.official.first_filed ?? "?"} to{" "}
                {c.official.last_filed ?? "?"}
              </p>
              <ul>
                {c.official.recent_reports.slice(0, 5).map((r) => (
                  <li key={r.doc_id}>
                    {r.filed_on}
                    {r.scanned ? " (scanned paper)" : ""} · <ExternalLink url={r.url}>Report PDF</ExternalLink>
                  </li>
                ))}
              </ul>
            </>
          )}
          <div className="muted">{c.official.use_limits}</div>
        </>
      )}

      {inv && <InvestorPanel investor={inv} summary={c.relationships} />}
    </div>
  );
}

export function Lookup({ route }: { route: Route }) {
  const name = (route.params.name ?? "").trim();
  const id = (route.params.id ?? "").trim();
  const key = (route.params.key ?? "").trim();
  const target = id || key;

  const directCard = useAsync(
    (s) => (target ? getInvestorCard(target, s) : Promise.resolve(null)),
    [target],
  );
  const directInv = useAsync(
    (s) => (target ? getInvestor(target, s) : Promise.resolve(null)),
    [target],
  );
  const searchState = useAsync(
    (s) => (!target && name ? lookup(name, s) : Promise.resolve(null)),
    [target ? "" : name],
  );

  if (target) {
    const err = directCard.error ?? directInv.error;
    const card = directCard.data?.card ?? null;
    const inv = directInv.data?.investor ?? null;
    return (
      <>
        {err && <div className="error">{err}</div>}
        {directCard.loading && !directCard.data && <div className="muted">Loading profile…</div>}
        {directCard.data && !card && (
          <div className="notice">
            No investor found for <code>{target}</code>.
          </div>
        )}
        {card && <CandidateCard key={card.investor_id ?? card.key} c={card} investorSlot={{ data: inv }} />}
        {name && (
          <p>
            <a href={hashFor("/lookup", { name })}>← All matches for “{name}”</a>
          </p>
        )}
      </>
    );
  }

  const all = searchState.data?.result === "found" ? searchState.data.candidates : [];
  const picked = all.length === 1 ? all : [];

  return (
    <>
      {!name && (
        <div className="notice">
          Search for a person or a fund with the box at the top. Identities are linked only from evidence (an SEC
          number, a filing, or a reviewed correction); two people with the same name are never merged by guessing.
        </div>
      )}
      {searchState.error && <div className="error">{searchState.error}</div>}
      {name && searchState.loading && !searchState.data && <div className="muted">Looking up…</div>}
      {searchState.data && searchState.data.result !== "found" && (
        <div className="notice">{searchState.data.message}</div>
      )}
      {searchState.data && searchState.data.result === "found" && all.length === 0 && (
        <div className="notice">{searchState.data.message}</div>
      )}
      {searchState.data && all.length > 0 && searchState.data.message && picked.length !== 1 && (
        <div className="notice">{searchState.data.message}</div>
      )}
      {picked.length === 0 && all.length > 1 && (
        <div className="card">
          <h1 className="card-title">
            {count(all.length)} matches for “{name}”: pick one
          </h1>
          <ul className="result-list">
            {all.map((c) => {
              const rel = relationSummaryLine(c.relationships, c.linked_total);
              return (
                <li className="result" key={c.investor_id ?? c.key}>
                  <a
                    className="result-name"
                    href={hashFor("/lookup", { id: c.investor_id ?? c.key, name })}
                  >
                    {c.display_name}
                  </a>
                  <span className="result-line">{oneLine(c)}</span>
                  {rel && <span className="result-line muted">{rel}</span>}
                  <span className="result-meta">
                    {c.kinds.map((k) => (
                      <span className={`tag kind-${k}`} key={k}>
                        {kindLabel(k)}
                      </span>
                    ))}
                    {count(c.filings)} filings
                    {c.first_on && c.last_on ? `, ${c.first_on.slice(0, 4)}–${c.last_on.slice(0, 4)}` : ""}
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      )}
      {picked.map((c) => (
        <CandidateCard key={c.investor_id ?? c.key} c={c} />
      ))}
    </>
  );
}
