import { useEffect, useState } from "react";
import { getCompanyAsOf, type AsOfResponse, type AsOfRow, type Receipt, type StakePoint } from "./api";
import {
  cappedLists,
  changeLines,
  codeLabel,
  lateText,
  ownerText,
  stakeJointLabel,
  stakeKindLabel,
  stakeTimingText,
  summary,
} from "./asOfText";
import { count, daysBefore, percent, todayEastern } from "./format";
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

function More({ shown, total, cap, what }: { shown: number; total: number; cap: number; what: string }) {
  if (total <= shown) return null;
  return (
    <p className="notice small" role="note">
      Showing {count(shown)} of {count(total)} {what} (each list is capped at {count(cap)}). The terminal command{" "}
      <code>oe as-of</code> has the same limit.
    </p>
  );
}

function stakeAmount(p: StakePoint): string {
  const pct = p.percent === null ? "percent not stated" : percent(p.percent);
  const sh = p.shares === null ? "shares not stated" : `${count(Math.round(p.shares))} shares`;
  return `${pct} (${sh})`;
}

export function ReplayResults({ v }: { v: AsOfResponse }) {
  const c = v;
  const st = v.stakes;
  const capped = cappedLists(v);
  return (
    <>
      <p role="status">{summary(v)}</p>
      {capped.length > 0 && (
        <p className="notice" role="note">
          Lists are capped at {count(v.list_cap)} rows; truncated here: {capped.join(", ")}. Totals count all loaded
          rows.
        </p>
      )}
      <p className="muted small">
        "Public then" means accepted by the SEC before {v.cutoff.replace("T", " ").replace("Z", " UTC")}, the end of{" "}
        {v.as_of} in New York, and not yet replaced by an amendment accepted before that moment. Insider trades cover{" "}
        {v.window_from} to {v.as_of}. A linked Form 4 amendment pairs rows by position, so reordered rows can look like
        corrections. Open both filings to check.
      </p>

      <details>
        <summary>Rows public by {v.as_of} ({count(c.then_total)})</summary>
        <More shown={c.then.length} total={c.then_total} cap={v.list_cap} what="rows" />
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
          <More shown={c.corrections.length} total={c.corrections_total} cap={v.list_cap} what="corrections" />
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
        </>
      )}

      <h3>Filed after that day ({count(c.late_total)})</h3>
      {c.late.length === 0 ? (
        <p className="muted">No later filings added rows in this window in the loaded data.</p>
      ) : (
        <>
          <More shown={c.late.length} total={c.late_total} cap={v.list_cap} what="late rows" />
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
        </>
      )}

      <h3>Holdings on that day: then and now ({count(c.holdings_total)})</h3>
      <p className="muted small">
        Each insider's latest reported holding (shares, not options) dated on or before {v.as_of}, as the public saw it
        and as it reads with everything filed since. {count(c.holdings_same)} read the same.
      </p>
      {c.holdings.length > 0 && (
        <>
          <More shown={c.holdings.length} total={c.holdings_total} cap={v.list_cap} what="holdings" />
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
        </>
      )}

      {c.held_back_total > 0 && (
        <>
          <h3>Amendments filed later but not applied ({count(c.held_back_total)})</h3>
          <p className="muted small">
            The ledger applies only linked restatements. These amendments were held back or had more than one
            possible match. Each entry gives the reason.
          </p>
          <More
            shown={c.held_back.length}
            total={c.held_back_total}
            cap={v.list_cap}
            what="unapplied amendments"
          />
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
        </>
      )}

      <h3>
        Large stakes: <Term id="13d">Schedules 13D</Term> and <Term id="13g">13G</Term>
      </h3>
      <p className="muted small">
        Structured XML 13D/G filings in the ledger begin on {st.coverage_from}; earlier plain-text filings are not
        replayed, so holders who filed before then and have not amended since are not listed. Joint filers on one
        filing are counted once using the largest stated percentage and share count. Figures are as written on the
        cover page; footnotes are not read.
        {v.as_of < st.coverage_from && ` ${v.as_of} is before structured 13D/G coverage began.`}
        {st.undated_after > 0 &&
          ` ${count(st.undated_after)} later 13D/G ${st.undated_after === 1 ? "filing" : "filings"} had no event date and ${st.undated_after === 1 ? "was" : "were"} left out rather than guessed.`}
      </p>

      <h4>Events on or before {v.as_of} filed after it ({count(st.changes_total)})</h4>
      {st.changes.length === 0 ? (
        <p className="muted">
          No loaded 13D/G filing accepted after {v.as_of} reported an event on or before that day.
        </p>
      ) : (
        <>
          <More
            shown={st.changes.length}
            total={st.changes_total}
            cap={v.list_cap}
            what="large-stake changes"
          />
          <table>
            <caption className="sr-only">
              Large stakes with an event on or before the day that became public after it
            </caption>
            <thead>
              <tr>
                <th scope="col">Holder</th>
                <th scope="col">Then (public by {v.as_of})</th>
                <th scope="col">Now (for {v.as_of})</th>
                <th scope="col">Event and filing</th>
              </tr>
            </thead>
            <tbody>
              {st.changes.map((ch) => {
                const joint = stakeJointLabel(ch.now.reporting_persons);
                return (
                  <tr key={`${ch.now.receipt.accession}-${ch.holder_name}`}>
                    <th scope="row">
                      {ch.holder_name}
                      <div className="muted small">
                        {stakeKindLabel(ch.kind)}
                        {joint ? ` · ${joint}` : ""}
                        {ch.now.class_title ? ` · ${ch.now.class_title}` : ""}
                      </div>
                    </th>
                    <td>
                      {ch.then ? (
                        <>
                          <div>{stakeAmount(ch.then)}</div>
                          <div className="muted small">
                            {ch.then.submission_type} ·{" "}
                            <ReceiptLink url={ch.then.receipt.url} accession={ch.then.receipt.accession}>
                              {ch.then.receipt.accession}
                            </ReceiptLink>{" "}
                            (event {ch.then.event_date ?? "not stated"})
                          </div>
                        </>
                      ) : (
                        <span className="muted">not public yet</span>
                      )}
                    </td>
                    <td>
                      <div>
                        {stakeAmount(ch.now)}
                        {ch.kind === "exited" ? " · below 5%" : ""}
                      </div>
                      <div className="muted small">{ch.now.submission_type}</div>
                    </td>
                    <td>
                      <div>{stakeTimingText(ch.now, v.as_of)}</div>
                      <Filing r={ch.now.receipt} />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </>
      )}

      <h4>Holders over 5% public by {v.as_of} ({count(st.then_total)})</h4>
      {(st.unchanged > 0 || st.exited_then > 0) && (
        <p className="muted small">
          {st.unchanged > 0 && `${count(st.unchanged)} read the same today. `}
          {st.exited_then > 0 &&
            `${count(st.exited_then)} other ${st.exited_then === 1 ? "holder had" : "holders had"} already reported dropping below 5% by ${v.as_of}.`}
        </p>
      )}
      {st.then.length === 0 ? (
        <p className="muted">No holders over 5% were public by {v.as_of} in the loaded structured 13D/G filings.</p>
      ) : (
        <>
          <More shown={st.then.length} total={st.then_total} cap={v.list_cap} what="large stakes" />
          <table>
            <caption className="sr-only">Large holders publicly known to hold over 5% at the end of the day</caption>
            <thead>
              <tr>
                <th scope="col">Holder</th>
                <th scope="col">Form</th>
                <th scope="col" className="num">
                  Percent
                </th>
                <th scope="col" className="num">
                  Shares
                </th>
                <th scope="col">Event date</th>
                <th scope="col">Filing</th>
              </tr>
            </thead>
            <tbody>
              {st.then.map((p) => {
                const joint = stakeJointLabel(p.reporting_persons);
                return (
                  <tr key={`${p.receipt.accession}-${p.holder_name}`}>
                    <th scope="row">
                      {p.holder_name}
                      {(joint || p.class_title) && (
                        <div className="muted small">
                          {[joint, p.class_title].filter(Boolean).join(" · ")}
                        </div>
                      )}
                    </th>
                    <td>{p.submission_type}</td>
                    <td className="num">{p.percent === null ? "–" : percent(p.percent)}</td>
                    <td className="num">{p.shares === null ? "–" : count(Math.round(p.shares))}</td>
                    <td>{p.event_date ?? "–"}</td>
                    <td>
                      <Filing r={p.receipt} />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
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
        What was public by the end of a day in New York? Compare a year of insider trades (Forms 3, 4 and 5) and large
        stakes (structured Schedules 13D and 13G since 2024-12-23) with later filings and amendments. Only filings
        loaded on this computer count. Gaps can hide trades, stakes or amendments. Events and 13F are outside this
        replay. See <Term id="known_on" />.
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
