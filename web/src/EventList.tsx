import type { EventItem } from "./api";
import { cleanTicker, groupOf, isRoutine, rowAmount, rowsOf, type EventRow } from "./digestText";
import { explainRule } from "./explain";
import { money, percent, ruleColor, ruleLabel } from "./format";
import { displayName } from "./names";
import { hashFor } from "./router";
import { ExternalLink, ReceiptLink } from "./ui";

/** A name for display, with the spelling as filed on hover when it differs. */
export function Name({ name }: { name: string }) {
  const shown = displayName(name);
  return shown === name ? <>{name}</> : <span title={`As filed: ${name}`}>{shown}</span>;
}

/** The kind of event: a colored mark and its label. */
export function KindBadge({ ruleId }: { ruleId: string }) {
  const g = groupOf(ruleId);
  return (
    <span className="kind">
      <i className="sw" style={{ background: g?.color ?? ruleColor(ruleId) }} aria-hidden="true" />
      {ruleLabel(ruleId)}
    </span>
  );
}

/** "Jane Doe", "Jane Doe and 2 more", across every event of a row. */
function whoText(row: EventRow): { first: string | null; more: number } {
  const names: string[] = [];
  for (const e of row.events) for (const p of e.people) if (!names.includes(p.name)) names.push(p.name);
  return { first: names[0] ?? null, more: Math.max(0, names.length - 1) };
}

function amountText(row: EventRow): string {
  const a = rowAmount(row);
  if (a !== null) return money(a);
  const p = row.events.find((e) => e.percent !== null)?.percent;
  return p !== undefined && p !== null ? percent(p) : "";
}

/** Events as a scannable table-like list, one row per company, day and kind; each opens to details and SEC receipts. */
export function EventList({ events, onCompanyPage = false }: { events: EventItem[]; onCompanyPage?: boolean }) {
  if (events.length === 0) return <div className="empty">No events match.</div>;
  return (
    <div className={onCompanyPage ? "events one-company" : "events"}>
      <div className="events-head" aria-hidden="true">
        <span>Public</span>
        <span>Event</span>
        <span>{onCompanyPage ? "Who" : "Company & filer"}</span>
        <span className="num">Amount</span>
      </div>
      {rowsOf(events).map((row) => (
        <Row key={row.key} row={row} onCompanyPage={onCompanyPage} />
      ))}
    </div>
  );
}

function Row({ row, onCompanyPage }: { row: EventRow; onCompanyPage: boolean }) {
  const e = row.events[0]!;
  const who = whoText(row);
  const routine = row.events.every(isRoutine);
  const ticker = cleanTicker(e.ticker);
  const company =
    e.issuer_name ?? (ticker ? null : e.issuer_cik !== null ? `SEC company ${e.issuer_cik}` : e.headline);
  return (
    <details className="ev">
      <summary>
        <span className="date">
          <span className="ev-chev" aria-hidden="true">▸</span>
          {e.known_on ?? "?"}
        </span>
        <KindBadge ruleId={e.rule_id} />
        <span className="what">
          {!onCompanyPage && ticker && <span className="ticker">{ticker}</span>}
          {!onCompanyPage && company && (
            <span className="company">
              <Name name={company} />
            </span>
          )}
          {who.first && (
            <span className="who">
              <Name name={who.first} />
              {who.more > 0 ? ` and ${who.more} more` : ""}
            </span>
          )}
          {routine && (
            <span className="tag" title="This seller has filed planned sales for six months or more">
              routine seller
            </span>
          )}
          {row.events.length > 1 && <span className="tag">{row.events.length} filings</span>}
        </span>
        <span className="amount">{amountText(row)}</span>
      </summary>
      <div className="body">
        {row.events.map((ev) => (
          <EventBody key={ev.key} e={ev} />
        ))}
        {explainRule(e.rule_id) && (
          <details className="explain">
            <summary>What does this mean?</summary>
            <p>{explainRule(e.rule_id)!.text}</p>
          </details>
        )}
        {!onCompanyPage && e.issuer_cik !== null && (
          <p>
            <a href={hashFor("/company", { cik: String(e.issuer_cik) })}>
              {company ? displayName(company) : e.ticker}: company page
            </a>
            {e.ticker && (
              <>
                {" · "}
                <a href={hashFor("/events", { ticker: e.ticker })}>all events for {e.ticker}</a>
              </>
            )}
          </p>
        )}
      </div>
    </details>
  );
}

function EventBody({ e }: { e: EventItem }) {
  return (
    <div className="ev-one">
      <p className="headline">{e.headline}</p>
      {e.details.map((d, i) => (
        <p key={i}>{d}</p>
      ))}
      {e.people.length > 0 && (
        <p>
          {e.people.slice(0, 8).map((p, i) => (
            <span key={`${p.name}-${i}`}>
              {i > 0 ? ", " : "Who: "}
              <a
                href={
                  p.investor_id ? hashFor("/lookup", { id: p.investor_id }) : hashFor("/lookup", { name: p.name })
                }
              >
                <Name name={p.name} />
              </a>
            </span>
          ))}
          {e.people.length > 8 ? ` and ${e.people.length - 8} more` : ""}
        </p>
      )}
      <p>
        {e.receipts.map((r) => (
          <span key={r.accession} style={{ marginRight: 12 }}>
            {r.form?.startsWith("8-K") ? (
              <ExternalLink url={r.url}>
                {`Form ${r.form} `}
                {r.accession}
              </ExternalLink>
            ) : (
              <ReceiptLink url={r.url} accession={r.accession}>
                {r.form ? `Form ${r.form} ` : ""}
                {r.accession}
              </ReceiptLink>
            )}
          </span>
        ))}
      </p>
    </div>
  );
}
