import { useState } from "react";
import { RangeSwitch } from "../RangeSwitch";
import { getCounts, getEvents, getFlow, getOfficialTrades, getStatus, type EventItem } from "../api";
import { Digest } from "../Digest";
import { GROUPS, lastDay, mixedLatest, rowsOf, topItems } from "../digestText";
import { BuySellChart, flowSummary, FlowSummaryLine, monthlyFlow } from "../charts";
import { EventList } from "../EventList";
import { count, RULES } from "../format";
import { OfficialTradeTable } from "./Congress";
import { presetHref, SCREENER_PRESETS } from "../presets";
import { hashFor } from "../router";
import { SearchBox } from "../SearchBox";
import { Loaded, Term } from "../ui";
import { useAsync } from "../useAsync";
import { WatchNew } from "../WatchNew";
import { useWatchlist, watchHref, watchKey } from "../watchlist";

/** Events in the unified activity stream. */
const LATEST = 16;
/** In the mixed stream: rows shown of each kind, and how many events are read to fill them. */
const MIX_ROWS = 2;
const MIX_FETCH = 12;

const EXAMPLES = ["NVDA", "AAPL", "Berkshire Hathaway", "Nancy Pelosi", "Elliott Investment Management"];

type FeedTab = "all" | "watchlist" | "congress" | (typeof GROUPS)[number]["id"];

export function Overview() {
  const [years, setYears] = useState<number | null>(5);
  const status = useAsync((s) => getStatus(s), []);
  const flow = useAsync((s) => getFlow(s), []);
  const counts = useAsync((s) => getCounts(s), []);
  const watchlist = useWatchlist();
  const [kind, setKind] = useState<FeedTab>("all");

  const watchSig = watchlist.items.map(watchKey).join(",");

  const latest = useAsync<EventItem[]>(async (s) => {
    if (kind === "congress") return [];
    if (kind === "watchlist") {
      if (watchlist.items.length === 0) return [];
      const lists = await Promise.all(
        // A failed request fails the list: it must not look like "no events".
        watchlist.items.map((w) =>
          getEvents(w.kind === "company" ? { cik: String(w.cik), limit: 6 } : { investor: w.id, limit: 6 }, s).then(
            (r) => r.events,
          ),
        ),
      );
      return topItems(lists, "newest", LATEST);
    }
    const group = GROUPS.find((g) => g.id === kind);
    if (!group) {
      const kinds = await Promise.all(
        RULES.map(({ family: rule }) =>
          getEvents({ rule, limit: MIX_FETCH }, s).then((r) => r.events),
        ),
      );
      return mixedLatest(kinds, MIX_ROWS);
    }
    const lists = await Promise.all(
      group.families.map((rule) => getEvents({ rule, limit: LATEST }, s).then((r) => r.events)),
    );
    return topItems(lists, "newest", LATEST);
  }, [kind, watchSig]);

  const congress = useAsync(
    (s) => (kind === "congress" ? getOfficialTrades({ limit: 18 }, s) : Promise.resolve(null)),
    [kind],
  );

  const through = counts.data ? lastDay(counts.data) : null;

  return (
    <>
      <section className="command-bar">
        <div className="command-bar-main">
          <SearchBox big />
        </div>
        <div className="quick-bar">
          {watchlist.items.length > 0 ? (
            <>
              <span className="micro-label">Watchlist</span>
              {watchlist.items.slice(0, 8).map((w) => (
                <a key={watchKey(w)} className="quick-link" href={watchHref(w)}>
                  {w.kind === "company" && w.ticker ? <span className="ticker">{w.ticker}</span> : null}
                  <span>{w.name}</span>
                </a>
              ))}
            </>
          ) : (
            <>
              <span className="micro-label">Jump to</span>
              {EXAMPLES.map((e) => (
                <a key={e} className="quick-link" href={hashFor("/search", { q: e })}>
                  {e}
                </a>
              ))}
            </>
          )}
        </div>
      </section>

      <WatchNew items={watchlist.items} />

      <Loaded state={counts}>
        {(c) => (through ? <Digest counts={c} through={through} /> : <div className="empty">No events yet.</div>)}
      </Loaded>

      <div className="workspace-grid">
        <div className="workspace-main">
          <div className="card">
            <div className="card-head">
              <h2>Rule matches</h2>
              <div className="seg" role="group" aria-label="Kind of filing">
                <button type="button" aria-pressed={kind === "all"} onClick={() => setKind("all")}>
                  Mixed
                </button>
                <button type="button" aria-pressed={kind === "watchlist"} onClick={() => setKind("watchlist")}>
                  Watchlist{watchlist.items.length > 0 ? ` (${watchlist.items.length})` : ""}
                </button>
                {GROUPS.map((g) => (
                  <button key={g.id} type="button" aria-pressed={kind === g.id} onClick={() => setKind(g.id)}>
                    {g.title}
                  </button>
                ))}
                <button type="button" aria-pressed={kind === "congress"} onClick={() => setKind("congress")}>
                  Congress
                </button>
              </div>
            </div>
            <div className="sub">
              {kind === "watchlist"
                ? "Newest filings of your pins that matched one of the app's rules. Many filings match no rule: the full list is in “New since you last looked”, above."
                : kind === "congress"
                  ? "Latest stock trades reported by House members, newest first."
                  : kind === "all"
                    ? "Filings that matched one of the app's rules, not every filing: the newest few of every kind. Open a row for details and its filings."
                    : "Filings that matched one of the app's rules, newest first; those of the same day and company share a row."}
            </div>

            {kind === "congress" ? (
              <Loaded state={congress}>
                {(r) =>
                  r && r.trades.length > 0 ? (
                    <OfficialTradeTable trades={r.trades} />
                  ) : (
                    <div className="empty">No House trades loaded yet.</div>
                  )
                }
              </Loaded>
            ) : kind === "watchlist" && watchlist.items.length === 0 ? (
              <div className="empty">
                No watched companies or investors yet. Open any profile and click <strong>Watch</strong> to filter
                this stream to your list.
              </div>
            ) : (
              <Loaded state={latest}>{(l) => <EventList events={l} />}</Loaded>
            )}

            <p className="sr-only" aria-live="polite">
              {kind !== "congress" && latest.data
                ? `Showing ${rowsOf(latest.data).length} rows: ${
                    kind === "watchlist" ? "watchlist" : (GROUPS.find((g) => g.id === kind)?.title ?? "all kinds")
                  }`
                : ""}
            </p>
            <p>
              <a href={kind === "congress" ? "#/congress" : "#/events"}>
                {kind === "congress" ? "Full Congress table & filters →" : "All events, with filters →"}
              </a>
            </p>
          </div>
        </div>

        <aside className="workspace-side" aria-label="Watchlist and quick screens">
          <div className="card">
            <div className="card-head">
              <h2>Your watchlist</h2>
              {watchlist.items.length > 0 && (
                <button type="button" className="link-btn" onClick={() => setKind("watchlist")}>
                  Show rule matches
                </button>
              )}
            </div>
            {watchlist.items.length === 0 ? (
              <p className="sub">
                Pin companies, insiders, funds, or members of Congress from any profile with <strong>Watch</strong>.
                Stored locally in this browser.
              </p>
            ) : (
              <ul className="watch-list">
                {watchlist.items.map((w) => (
                  <li key={watchKey(w)}>
                    <a href={watchHref(w)} className="watch-link">
                      {w.kind === "company" && w.ticker && <span className="ticker">{w.ticker}</span>}
                      <span>{w.name}</span>
                      {w.kind === "investor" && w.sub && <span className="muted"> · {w.sub}</span>}
                    </a>
                    <button
                      type="button"
                      className="watch-rm"
                      aria-label={`Remove ${w.name} from watchlist`}
                      title="Remove"
                      onClick={() => watchlist.remove(w)}
                    >
                      ×
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>

          <div className="card">
            <h2>Quick screens</h2>
            <p className="sub">One-click views into the events screener.</p>
            <ul className="preset-list">
              {SCREENER_PRESETS.map((p) => (
                <li key={p.id}>
                  <a href={presetHref(p)}>
                    <span className="preset-list-title">{p.label}</span>
                    <span className="preset-list-note">{p.note}</span>
                  </a>
                </li>
              ))}
            </ul>
          </div>
        </aside>
      </div>

      <div className="card">
        <div className="card-head">
          <h2>Market insider buying and selling, per month</h2>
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
      </div>

      <Loaded state={status}>
        {(st) => (
          <p className="data-line">
            On this computer: {count(st.filings)} filings ({st.earliest_accepted?.slice(0, 4) ?? "?"} to{" "}
            {st.latest_accepted?.slice(0, 10) ?? "?"}) · {count(st.transactions_known_now)} insider trade rows ·{" "}
            {count(st.form144_notices)} planned-sale notices · {count(st.schedule13_filings)} 13D/G filings ·{" "}
            <a href="#/data">Data health</a> · <a href="#/guide">Guide</a>
          </p>
        )}
      </Loaded>
    </>
  );
}
