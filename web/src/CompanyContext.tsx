import { useState, type ReactNode } from "react";
import type { CompanyContextResponse } from "./api";
import { badgeText, groupByMonth, itemNumbers, mainItems, monthTitle, nothingOnFile, peersNote, periodText, plannedSaleLine, planText } from "./contextText";
import { Name } from "./EventList";
import { FinancialChart } from "./FinancialChart";
import { count, money } from "./format";
import { hashFor } from "./router";
import { ExternalLink, ReceiptLink, Term, useCapped } from "./ui";

type Ctx = CompanyContextResponse;

/** The industry in the header; the chip jumps to the peers list. */
export function IndustryChip({ ctx, onPeers }: { ctx: Ctx; onPeers: () => void }) {
  if (!ctx.industry) return null;
  return (
    <button
      type="button"
      className="tag industry-chip"
      onClick={onPeers}
      title={`SEC industry code ${ctx.industry.sic}, division ${ctx.industry.division} (${ctx.industry.division_name}). Show companies with the same code.`}
    >
      {ctx.industry.description}
    </button>
  );
}

/** Set only for a bankruptcy report, or a Form 25 / 15 after which the company stopped filing. */
export function StatusBadgeView({ ctx }: { ctx: Ctx }) {
  const b = ctx.badge;
  if (!b) return null;
  return (
    <span className="tag warn status-badge">
      <ExternalLink url={b.receipt.url}>{badgeText(b)}</ExternalLink>
    </span>
  );
}

function Empty({ children }: { children: ReactNode }) {
  return <div className="empty">{children}</div>;
}

function Filed({ url, accession, children }: { url: string; accession: string; children: ReactNode }) {
  return (
    <ReceiptLink url={url} accession={accession}>
      {children}
    </ReceiptLink>
  );
}

/** The latest figures as filed, a small chart, and the share count. */
export function GlanceCard({ ctx }: { ctx: Ctx }) {
  const f = ctx.financials;
  const shown = f.metrics.filter((m) => m.latest);
  return (
    <div className="card">
      <h2>At a glance</h2>
      <div className="sub">
        Figures as the company first filed them (US dollars, from its 10-K and 10-Q reports). A later restatement is not
        used. A figure missing here was not filed under the standard tags we read.
      </div>
      {shown.length === 0 && f.shares_outstanding === null ? (
        <Empty>No financial figures loaded for this company.</Empty>
      ) : (
        <table>
          <thead>
            <tr>
              <th>Figure</th>
              <th className="num">Value</th>
              <th>Period</th>
              <th>Filed</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((m) => (
              <tr key={m.key}>
                <td>{m.label}</td>
                <td className="num">{money(m.latest!.value)}</td>
                <td>{periodText(m.latest!)}</td>
                <td>
                  <ExternalLink url={m.latest!.receipt.url}>{m.latest!.filed}</ExternalLink>
                </td>
              </tr>
            ))}
            {f.shares_outstanding && (
              <tr>
                <td>Shares outstanding</td>
                <td className="num">{count(Math.round(f.shares_outstanding.shares))}</td>
                <td>as of {f.shares_outstanding.as_of}</td>
                <td>
                  <ExternalLink url={f.shares_outstanding.receipt.url}>{f.shares_outstanding.receipt.accession}</ExternalLink>
                </td>
              </tr>
            )}
          </tbody>
        </table>
      )}
      <h3>Revenue and net income by fiscal year</h3>
      <FinancialChart years={f.annual} />
    </div>
  );
}

/** Companies with the same SEC industry code. */
export function PeersCard({ ctx }: { ctx: Ctx }) {
  const p = ctx.peers;
  if (!ctx.industry) {
    return (
      <div className="card" id="peers">
        <h2>Peers</h2>
        <Empty>The SEC lists no industry code for this company.</Empty>
      </div>
    );
  }
  return (
    <div className="card" id="peers">
      <h2>Peers</h2>
      <div className="sub">
        <Term id="sic">Industry code</Term> {ctx.industry.sic}, {ctx.industry.description}. {peersNote(p)} The same code
        is a rough match, not a list of rivals.
      </div>
      {p.items.length > 0 && (
        <table>
          <thead>
            <tr>
              <th>Company</th>
              <th className="num">{p.basis === "managers" ? "13F funds holding it" : "Shares outstanding"}</th>
            </tr>
          </thead>
          <tbody>
            {p.items.map((x) => (
              <tr key={x.cik}>
                <td>
                  <a href={hashFor("/company", { cik: String(x.cik) })}>{x.name}</a>
                  {x.ticker ? ` (${x.ticker})` : ""}
                </td>
                <td className="num">
                  {p.basis === "managers"
                    ? x.managers !== null
                      ? count(x.managers)
                      : "none known"
                    : x.shares !== null
                      ? count(Math.round(x.shares))
                      : "?"}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

/** Delisting, listing-notice, deregistration and bankruptcy filings. */
export function StatusCard({ ctx }: { ctx: Ctx }) {
  if (ctx.status.length === 0) return null;
  return (
    <div className="card">
      <h2>Listing and bankruptcy filings</h2>
      <div className="sub">
        What the company or its exchange filed about <Term id="delisting">delisting</Term>, its listing, or bankruptcy.
        A Form 25 or an Item 3.01 can concern one class of securities (a warrant or a note), not the common stock; a
        company that keeps filing afterwards is still reporting.
      </div>
      <table>
        <tbody>
          {ctx.status.map((s) => (
            <tr key={`${s.receipt.accession}-${s.item}`}>
              <td>{s.known_on}</td>
              <td>{s.label}</td>
              <td>
                <ExternalLink url={s.receipt.url}>
                  {s.form}
                  {s.item ? ` Item ${s.item}` : ""}
                </ExternalLink>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Months of 8-Ks shown before "show all". */
const MONTHS_SHOWN = 6;

/** 8-K items of the last three years, by month, in plain words. */
export function FilingsTimeline({ ctx }: { ctx: Ctx }) {
  const e = ctx.eight_k;
  const [all, setAll] = useState(false);
  const months = groupByMonth(e.filings);
  const shown = all ? months : months.slice(0, MONTHS_SHOWN);
  return (
    <div className="card">
      <h2>Company filings timeline</h2>
      <div className="sub">
        <Term id="8k">8-K</Term> reports of the last three years, by month: what the company announced, from the item
        numbers it ticked (not what the text says). {e.total > e.filings.length ? `Showing ${e.filings.length} of ${count(e.total)}.` : ""}
      </div>
      {e.filings.length === 0 ? (
        <Empty>No 8-K items loaded for this company.</Empty>
      ) : (
        shown.map((g) => (
          <div key={g.month} className="timeline-month">
            <h3>{monthTitle(g.month)}</h3>
            <ul className="timeline">
              {g.filings.map((f) => (
                <li key={f.receipt.accession}>
                  <span className="muted">{f.known_on.slice(8)}</span>{" "}
                  <ExternalLink url={f.receipt.url}>{f.form}</ExternalLink>
                  {f.items.length === 0 ? (
                    <span className="muted"> (no item listed)</span>
                  ) : (
                    <>
                      {": "}
                      {mainItems(f).map((i, n) => (
                        <span key={i.item} title={`Item ${i.item}`}>
                          {n > 0 ? "; " : ""}
                          {i.name} <span className="muted">({i.item})</span>
                        </span>
                      ))}
                    </>
                  )}
                  <span className="sr-only"> items {itemNumbers(f)}</span>
                </li>
              ))}
            </ul>
          </div>
        ))
      )}
      {months.length > MONTHS_SHOWN && (
        <button type="button" className="show-more" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? "Show the latest months only" : `Show all ${count(e.filings.length)} reports`}
        </button>
      )}
    </div>
  );
}

/** One line for the kinds of filing this company has none of, instead of an empty card each. */
export function NoneOnFile({ ctx }: { ctx: Ctx }) {
  const none = nothingOnFile(ctx);
  if (none.length === 0) return null;
  return <p className="none-on-file">Nothing on file for this company: {none.join(", ")}.</p>;
}

function PersonLink({ name, id }: { name: string; id: string | null }) {
  const shown = <Name name={name} />;
  return id ? <a href={hashFor("/lookup", { id })}>{shown}</a> : shown;
}

/** Proxy-contest filings about the company. */
export function ProxyFightsCard({ ctx }: { ctx: Ctx }) {
  const c = ctx.contests;
  if (c.filings.length === 0) return null;
  return (
    <div className="card">
      <h2>Proxy fights</h2>
      <div className="sub">
        Filings by people urging shareholders how to vote against the board (<Term id="proxy">proxy contest</Term>
        ), newest first. {c.total > c.filings.length ? `Latest ${c.filings.length} of ${count(c.total)}.` : ""}
      </div>
      <table>
        <thead>
          <tr>
            <th>Filed</th>
            <th>Form</th>
            <th>By</th>
          </tr>
        </thead>
        <tbody>
          {c.filings.map((f) => (
            <tr key={f.receipt.accession}>
              <td>{f.known_on}</td>
              <td>
                <Filed url={f.receipt.url} accession={f.receipt.accession}>
                  {f.form}
                </Filed>
              </td>
              <td>{f.filers.join("; ") || "?"}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Form 144 notices about the company's stock. */
export function PlannedSalesCard({ ctx }: { ctx: Ctx }) {
  const f = ctx.form144;
  const { shown, more } = useCapped(f.notices, 10, "notices");
  if (f.notices.length === 0) return null;
  return (
    <div className="card">
      <h2>Planned sales (Form 144)</h2>
      <div className="sub">
        Notices that an insider or large holder planned to sell (<Term id="form144">Form 144</Term>), newest first. A
        notice is an intention, not a completed sale.{" "}
        {f.total > f.notices.length ? `Latest ${f.notices.length} of ${count(f.total)}.` : ""}
      </div>
      <table>
        <thead>
          <tr>
            <th>Filed</th>
            <th>Seller</th>
            <th>Planned</th>
          </tr>
        </thead>
        <tbody>
          {shown.map((n) => (
            <tr key={n.receipt.accession}>
              <td>{n.filed_on}</td>
              <td>
                <PersonLink name={n.seller} id={n.investor_id} />
                {n.relationships.length > 0 && <span className="muted"> ({n.relationships.join(", ")})</span>}
              </td>
              <td>
                <Filed url={n.receipt.url} accession={n.receipt.accession}>
                  {plannedSaleLine(n)}
                </Filed>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {more}
    </div>
  );
}

/** Trading plans named in 10-Q and 10-K reports. */
export function TradingPlansCard({ ctx }: { ctx: Ctx }) {
  const p = ctx.plans;
  if (p.rows.length === 0) return null;
  return (
    <div className="card">
      <h2>Trading plans (Rule 10b5-1)</h2>
      <div className="sub">
        Plans for selling or buying the company's shares that its directors and officers adopted or ended, as its
        quarterly and annual reports disclose them (<Term id="plan">10b5-1 plan</Term>). Newest first.{" "}
        {p.total > p.rows.length ? `Latest ${p.rows.length} of ${count(p.total)}.` : ""}
      </div>
      <table>
        <thead>
          <tr>
            <th>Report filed</th>
            <th>Person</th>
            <th>What the report says</th>
          </tr>
        </thead>
        <tbody>
          {p.rows.map((r, n) => (
            <tr key={`${r.receipt.accession}-${n}`}>
              <td>{r.filed_on}</td>
              <td>
                {r.person ? <PersonLink name={r.person} id={r.investor_id} /> : <span className="muted">the company</span>}
                {r.title && <span className="muted"> ({r.title})</span>}
              </td>
              <td>
                <Filed url={r.receipt.url} accession={r.receipt.accession}>
                  {planText(r)}
                </Filed>
                {r.report_type && <span className="muted"> in a {r.report_type}</span>}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
