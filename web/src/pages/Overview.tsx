import { useState } from "react";
import { RangeSwitch } from "../RangeSwitch";
import { getCounts, getEvents, getFlow, getStatus } from "../api";
import { Digest, longDay } from "../Digest";
import { GROUPS, lastDay, rowsOf, topItems } from "../digestText";
import { BuySellChart, flowSummary, FlowSummaryLine, monthlyFlow } from "../charts";
import { EventList } from "../EventList";
import { count } from "../format";
import { hashFor } from "../router";
import { SearchBox } from "../SearchBox";
import { Loaded, Term } from "../ui";
import { useAsync } from "../useAsync";

/** Events in the latest-events list. */
const LATEST = 12;

const EXAMPLES = ["Elon Musk", "NVDA", "Nancy Pelosi", "Elliott Investment Management", "Meta"];

/** What each part of the app answers, with a way in. */
const SECTIONS: { title: string; question: string; text: string; href: string; link: string }[] = [
  {
    title: "Insiders",
    question: "Are the people running a company buying or selling?",
    text: "Directors, officers and 10% owners report each trade within two business days (Form 4).",
    href: hashFor("/events", { rule: "insider.cluster_buy" }),
    link: "Latest cluster buys",
  },
  {
    title: "Planned sales",
    question: "Who has said they intend to sell?",
    text: "A Form 144 is filed before selling restricted shares.",
    href: hashFor("/events", { rule: "insider.planned_sale" }),
    link: "Latest planned sales",
  },
  {
    title: "Big holders",
    question: "Who owns more than 5%, and do they want changes?",
    text: "A 13D when they may push for change, a 13G when passive.",
    href: hashFor("/events", { rule: "activist.new_13d" }),
    link: "Latest new 13Ds",
  },
  {
    title: "Funds",
    question: "Which funds own a company, and what does a fund hold?",
    text: "Managers over $100 million list holdings each quarter (13F).",
    href: hashFor("/search", { q: "Berkshire Hathaway" }),
    link: "Example: Berkshire Hathaway",
  },
  {
    title: "Congress",
    question: "What are members of the House trading?",
    text: "Reported within 45 days, as value ranges.",
    href: "#/congress",
    link: "Members' trades",
  },
  {
    title: "What happened after",
    question: "How did stocks do after filings like these?",
    text: "Past results against the S&P 500. History, not advice.",
    href: "#/history",
    link: "See the history",
  },
];

export function Overview() {
  const [years, setYears] = useState<number | null>(5);
  const status = useAsync((s) => getStatus(s), []);
  const flow = useAsync((s) => getFlow(s), []);
  const counts = useAsync((s) => getCounts(s), []);
  const [kind, setKind] = useState<string>("all");
  const latest = useAsync(async (s) => {
    const group = GROUPS.find((g) => g.id === kind);
    if (!group) return getEvents({ limit: LATEST }, s).then((r) => r.events);
    const lists = await Promise.all(
      group.families.map((rule) => getEvents({ rule, limit: LATEST }, s).then((r) => r.events)),
    );
    return topItems(lists, "newest", LATEST);
  }, [kind]);
  const through = counts.data ? lastDay(counts.data) : null;

  return (
    <>
      <section className="hero">
        <h1>Who owns, buys and sells what: from the public filings</h1>
        <p className="intro">
          Look up a person, a fund or a company: what they filed with the SEC (or the House), what they bought and
          sold, and when it became public. Every fact links to its <Term id="receipt">source filing</Term>.
        </p>
        <SearchBox big />
        <p className="examples">
          Try:{" "}
          {EXAMPLES.map((e, i) => (
            <span key={e}>
              {i > 0 && " · "}
              <a href={hashFor("/search", { q: e })}>{e}</a>
            </span>
          ))}
        </p>
        {through && (
          <p className="freshness">
            <span className="dot" aria-hidden="true" /> Newest event on this computer: <b>{longDay(through)}</b>
          </p>
        )}
      </section>

      <Loaded state={counts}>
        {(c) => (through ? <Digest counts={c} through={through} /> : <div className="empty">No events yet.</div>)}
      </Loaded>

      <div className="card">
        <div className="card-head">
          <h2>Latest events</h2>
          <div className="seg" role="group" aria-label="Kind of event">
            {[{ id: "all", title: "All" }, ...GROUPS].map((g) => (
              <button key={g.id} type="button" aria-pressed={kind === g.id} onClick={() => setKind(g.id)}>
                {g.id === "all" ? "All" : g.title}
              </button>
            ))}
          </div>
        </div>
        <div className="sub">
          Filings that matched one of the rules, newest first; filings of the same day, kind and company share a
          row. Click one for what it means and the filings behind it. <a href="#/guide">New here? Read the guide.</a>
        </div>
        <Loaded state={latest}>{(l) => <EventList events={l} />}</Loaded>
        <p className="sr-only" aria-live="polite">
          {latest.data
            ? `Showing ${rowsOf(latest.data).length} rows: ${GROUPS.find((g) => g.id === kind)?.title ?? "all kinds"}`
            : ""}
        </p>
        <p>
          <a href="#/events">All events, with filters →</a>
        </p>
      </div>

      <div className="card">
        <div className="card-head">
          <h2>Insider buying and selling, per month</h2>
          <RangeSwitch years={years} set={setYears} />
        </div>
        <div className="sub">
          Dollar value of <Term id="open_market">open-market</Term> buys and sales by insiders (Form 4). Buying and
          selling each have their own scale: selling is normally many times larger, because insiders are paid in
          shares and sell some.
        </div>
        <Loaded state={flow}>
          {(f) => {
            const end = f.days.reduce((a, d) => (d.day > a ? d.day : a), "") || null;
            const summary = flowSummary(monthlyFlow(f), end);
            return (
              <>
                {summary && <FlowSummaryLine summary={summary} />}
                <BuySellChart flow={f} years={years} through={end} />
                {f.implausible_rows_left_out > 0 && (
                  <div className="muted">
                    {count(f.implausible_rows_left_out)} rows with impossible amounts as filed are left out.
                  </div>
                )}
              </>
            );
          }}
        </Loaded>
        <p>
          <a href="#/events">Events per month, by kind, on the Latest events page →</a>
        </p>
      </div>

      <h2 className="section-heading">Explore</h2>
      <section className="sections">
        {SECTIONS.map((s) => (
          <a key={s.title} className="section-card" href={s.href}>
            <span className="section-title">{s.title}</span>
            <span className="section-q">{s.question}</span>
            <span className="section-text">{s.text}</span>
            <span className="section-link">{s.link} →</span>
          </a>
        ))}
      </section>

      <Loaded state={status}>
        {(st) => (
          <p className="data-line">
            On this computer: {count(st.filings)} filings ({st.earliest_accepted?.slice(0, 4) ?? "?"} to{" "}
            {st.latest_accepted?.slice(0, 10) ?? "?"}) · {count(st.transactions_known_now)} insider trade rows ·{" "}
            {count(st.form144_notices)} planned-sale notices · {count(st.schedule13_filings)} 13D/G filings.{" "}
            <a href="#/settings">Details</a>
          </p>
        )}
      </Loaded>
    </>
  );
}
