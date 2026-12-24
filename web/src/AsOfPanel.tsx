import { useEffect, useState } from "react";
import { getCompanyAsOf, type AsOfResponse, type AsOfRow, type Receipt } from "./api";
import { changeLines, codeLabel, lateText, ownerText, summary } from "./asOfText";
import { count, daysBefore, todayEastern } from "./format";
import { Loaded, ReceiptLink, Term } from "./ui";
import { useAsync } from "./useAsync";

/** The filing a fact comes from, and the day it became public. */
function Filing({ r }: { r: Receipt }) {
  return (
    <>
      <ReceiptLink url={r.url} accession={r.accession}>
        {r.accession}
      </ReceiptLink>
      <div className="muted small">
        public {r.known_on}
        {r.filing_date_only ? " (filing date; time of day not known)" : ""}
      </div>
    </>
  );
}

function amount(r: AsOfRow): string {
  const shares = r.shares === null ? "" : `${r.shares.toLocaleString("en-US", { maximumFractionDigits: 4 })} `;
  const price = r.price ? ` at $${r.price.toLocaleString("en-US", { maximumFractionDigits: 4 })}` : "";
  return `${shares}${r.derivative ? "options/derivatives" : "shares"}${price}`;
}

function More({ shown, total, what }: { shown: number; total: number; what: string }) {
  if (total <= shown) return null;
  return (
    <p className="muted small">
      Showing {count(shown)} of {count(total)} {what}. The terminal command <code>oe as-of</code> has the same limit.
    </p>
  );
}

export function ReplayResults({ v }: { v: AsOfResponse }) {
  const c = v;
  return (
    <>
      <p role="status">{summary(v)}</p>
      <p className="muted small">
        "Public then" means accepted by the SEC before {v.cutoff.replace("T", " ").replace("Z", " UTC")}, the end of{" "}
        {v.as_of} in New York, and not yet replaced by an amendment accepted before that moment. Trades dated{" "}
        {v.window_from} to {v.as_of}. A linked amendment pairs rows by position, so reordered rows can look like
        corrections. Open both filings to check.
      </p>

      <details>
        <summary>Rows public by {v.as_of} ({count(c.then_total)})</summary>
        <table>
          <caption className="sr-only">Insider rows public at the end of the day</caption>
          <thead>
            <tr>
              <th scope="col">Insider</th>
              <th scope="col">Trade</th>
              <th scope="col">Trade date</th>
              <th scope="col" className="num">
                Holding after
              </th>
              <th scope="col">Filing</th>
            </tr>
          </thead>
          <tbody>
            {c.then.map((r) => (
              <tr key={r.id}>
                <th scope="row">{ownerText(r.owner_name, r.owner_cik)}</th>
                <td>
                  {codeLabel(r.code)}
                  <div className="muted small">{amount(r)}</div>
                </td>
                <td>{r.transaction_date}</td>
                <td className="num">{r.shares_after === null ? "–" : count(Math.round(r.shares_after))}</td>
                <td>
                  <Filing r={r.receipt} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        <More shown={c.then.length} total={c.then_total} what="rows" />
      </details>

      <h3>Corrected later ({count(c.corrections_total)})</h3>
      {c.corrections.length === 0 ? (
        <p className="muted">
          None.
          {c.restated_unchanged > 0 &&
            ` ${count(c.restated_unchanged)} rows were filed again in an amendment with the same values.`}
        </p>
      ) : (
        <>
          {c.restated_unchanged > 0 && (
            <p className="muted small">
              {count(c.restated_unchanged)} more rows were filed again in an amendment with the same values.
            </p>
          )}
          <table>
            <caption className="sr-only">Rows public on the day and the amended version that stands today</caption>
            <thead>
              <tr>
                <th scope="col">Insider</th>
                <th scope="col">What changed</th>
                <th scope="col">As the public saw it</th>
                <th scope="col">Amended by</th>
              </tr>
            </thead>
            <tbody>
              {c.corrections.map((k) => (
                <tr key={k.before.id}>
                  <th scope="row">
                    {ownerText(k.before.owner_name, k.before.owner_cik)}
                    <div className="muted small">
                      row {k.before.row + 1}, trade {k.before.transaction_date}
                    </div>
                  </th>
                  <td>
                    <ul className="plain">
                      {changeLines(k.before, k.after, k.changed).map((line) => (
                        <li key={line}>{line}</li>
                      ))}
                    </ul>
                  </td>
                  <td>
                    <Filing r={k.before.receipt} />
                  </td>
                  <td>
                    <Filing r={k.after.receipt} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <More shown={c.corrections.length} total={c.corrections_total} what="corrections" />
        </>
      )}

      <h3>Filed after that day ({count(c.late_total)})</h3>
      {c.late.length === 0 ? (
        <p className="muted">No later filings added rows in this window in the loaded data.</p>
      ) : (
        <>
          <table>
            <caption className="sr-only">Trades dated on or before the day that became public after it</caption>
            <thead>
              <tr>
                <th scope="col">Insider</th>
                <th scope="col">Trade</th>
                <th scope="col">Trade date</th>
                <th scope="col">When it became public</th>
                <th scope="col">Filing</th>
              </tr>
            </thead>
            <tbody>
              {c.late.map((r) => (
                <tr key={r.id}>
                  <th scope="row">{ownerText(r.owner_name, r.owner_cik)}</th>
                  <td>
                    {codeLabel(r.code)}
                    <div className="muted small">{amount(r)}</div>
                  </td>
                  <td>{r.transaction_date}</td>
                  <td>{lateText(r, v.as_of)}</td>
                  <td>
                    <Filing r={r.receipt} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <More shown={c.late.length} total={c.late_total} what="late rows" />
        </>
      )}

      <h3>Holdings on that day: then and now ({count(c.holdings_total)})</h3>
      <p className="muted small">
        Each insider's latest reported holding (shares, not options) dated on or before {v.as_of}, as the public saw it
        and as it reads with everything filed since. {count(c.holdings_same)} read the same.
      </p>
      {c.holdings.length > 0 && (
        <>
          <table>
            <caption className="sr-only">Insider holdings on the day, as reported then and as known today</caption>
            <thead>
              <tr>
                <th scope="col">Insider</th>
                <th scope="col" className="num">
                  Then
                </th>
                <th scope="col" className="num">
                  Now
                </th>
                <th scope="col">From</th>
              </tr>
            </thead>
            <tbody>
              {c.holdings.map((h) => (
                <tr key={`${h.owner_cik}-${h.direct_indirect ?? ""}`}>
                  <th scope="row">
                    {ownerText(h.owner_name, h.owner_cik)}
                    <div className="muted small">
                      {h.direct_indirect === "I" ? "owned indirectly" : "owned directly"}
                    </div>
                  </th>
                  <td className="num">{h.then ? count(Math.round(h.then.shares)) : "not reported yet"}</td>
                  <td className="num">{h.now ? count(Math.round(h.now.shares)) : "–"}</td>
                  <td>
                    {h.then && (
                      <div className="small">
                        then: <ReceiptLink url={h.then.receipt.url} accession={h.then.receipt.accession}>{h.then.receipt.accession}</ReceiptLink> (trade{" "}
                        {h.then.transaction_date})
                      </div>
                    )}
                    {h.now && (
                      <div className="small">
                        now: <ReceiptLink url={h.now.receipt.url} accession={h.now.receipt.accession}>{h.now.receipt.accession}</ReceiptLink> (trade{" "}
                        {h.now.transaction_date}, public {h.now.receipt.known_on})
                      </div>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <More shown={c.holdings.length} total={c.holdings_total} what="holdings" />
        </>
      )}

      {c.held_back_total > 0 && (
        <>
          <h3>Amendments filed later but not applied ({count(c.held_back_total)})</h3>
          <p className="muted small">
            The ledger applies only linked restatements. These amendments were held back or had more than one
            possible match. Each entry gives the reason.
          </p>
          <ul className="plain">
            {c.held_back.map((b) => (
              <li key={b.amendment.accession}>
                <ReceiptLink url={b.amendment.url} accession={b.amendment.accession}>
                  {b.amendment.accession}
                </ReceiptLink> (public{" "}
                {b.amendment.known_on}, {b.outcome === "ambiguous" ? "could amend more than one report" : "held back"}
                ): {b.reason}
              </li>
            ))}
          </ul>
          <More shown={c.held_back.length} total={c.held_back_total} what="unapplied amendments" />
        </>
      )}
    </>
  );
}

/** Then vs. now: the company's insider filings as the public saw them on one day. */
export function AsOfPanel({
  cik,
  lastOn,
  date,
  onDate,
}: {
  cik: number;
  lastOn: string | null;
  date: string | null;
  onDate: (d: string | null) => void;
}) {
  const [draft, setDraft] = useState(date ?? "");
  useEffect(() => setDraft(date ?? ""), [date]);
  const state = useAsync((s) => (date ? getCompanyAsOf(cik, date, s) : Promise.resolve(null)), [cik, date]);
  const max = todayEastern();
  const example = lastOn && lastOn > "2001-01-01" && lastOn <= max ? daysBefore(lastOn, 1) : null;
  return (
    <div className="card" id="then-vs-now">
      <h2>
        <Term id="then_now">Then vs. now</Term>
      </h2>
      <p className="sub">
        What was public by the end of a day in New York? Compare a year of insider trades with later filings and
        amendments. Only Forms 3, 4 and 5 loaded on this computer count. Gaps can hide trades or corrections.
        Events, 13F and 13D/G are outside this replay. See <Term id="known_on" />.
      </p>
      <form
        className="filters"
        onSubmit={(e) => {
          e.preventDefault();
          onDate(draft && draft <= max && draft >= "2001-01-01" ? draft : null);
        }}
      >
        <label>
          Day{" "}
          <input
            type="date"
            min="2001-01-01"
            max={max}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            required
          />
        </label>
        <button type="submit">Compare filings</button>
        {!date && example && (
          <button type="button" onClick={() => onDate(example)}>
            Try {example} · day before the latest loaded filing
          </button>
        )}
        {date && (
          <button type="button" onClick={() => onDate(null)}>
            Back to overview
          </button>
        )}
      </form>
      {date && (
        <Loaded state={state}>
          {(v) => v && v.as_of === date && v.cik === cik && <ReplayResults key={v.as_of} v={v} />}
        </Loaded>
      )}
    </div>
  );
}
