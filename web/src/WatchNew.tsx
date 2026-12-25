import { useState } from "react";
import { getWatchNews, type WatchFiling, type WatchItemNews } from "./api";
import { Name } from "./EventList";
import { count } from "./format";
import { hashFor } from "./router";
import { ExternalLink, ReceiptLink, useCapped } from "./ui";
import { useAsync } from "./useAsync";
import {
  factText,
  formText,
  gaps,
  loadMarks,
  look,
  markSeen,
  newestText,
  pinsFor,
  saveMarks,
  standing,
  type Look,
} from "./watchNewText";
import { loadWatchlist, watchHref, watchKey, type WatchItem } from "./watchlist";

function Row({ f, company }: { f: WatchFiling; company: boolean }) {
  return (
    <li>
      <span>
        {f.public_on}
        <div className="muted small">public</div>
      </span>
      <span>
        {formText(f)}
        {f.amendment && (
          <>
            {" "}
            <span className="tag">Amendment</span>
          </>
        )}
      </span>
      <span className="fact">
        {!company && f.issuer_cik !== null && (
          <>
            <a href={hashFor("/company", { cik: String(f.issuer_cik) })}>
              <Name name={f.issuer_name ?? `SEC company ${f.issuer_cik}`} />
            </a>
            {" · "}
          </>
        )}
        {f.who.slice(0, 2).map((w, i) => (
          <span key={i}>
            {i > 0 && ", "}
            <Name name={w} />
          </span>
        ))}
        {f.who.length > 2 && ` and ${f.who.length - 2} more`}
        <div className="muted">{factText(f)}</div>
      </span>
      <span>
        {f.kind === "house" ? (
          <ExternalLink url={f.url}>report</ExternalLink>
        ) : (
          <ReceiptLink url={f.url} accession={f.id}>
            filing
          </ReceiptLink>
        )}
      </span>
    </li>
  );
}

function PinNews({ item, news, notes }: { item: WatchItem; news: WatchItemNews; notes: string[] }) {
  const { shown, more } = useCapped(news.rows, 5, "filings");
  return (
    <section>
      <h3>
        <a href={watchHref(item)}>
          <Name name={item.name} />
        </a>{" "}
        <span className="muted">
          {count(news.total)} {news.first_look ? "in the last 30 days (not marked as seen yet)" : "new"}
        </span>
      </h3>
      <ul className="watch-new-rows">
        {shown.map((f) => (
          <Row key={f.id} f={f} company={item.kind === "company"} />
        ))}
      </ul>
      {more}
      {news.total > news.rows.length && (
        <p className="notice small">
          Only the newest {count(news.rows.length)} of {count(news.total)} are listed.
        </p>
      )}
      {!news.markable && (
        <p className="notice small">
          Too many filings to mark as seen without hiding some. If they were loaded today, try again tomorrow.
        </p>
      )}
      {notes.length > 0 && <p className="muted small">Not complete: {notes.join("; ")}.</p>}
    </section>
  );
}

export function WatchNewView({
  items,
  data,
  note,
  onMark,
}: {
  items: WatchItem[];
  data: Look;
  note?: string | null;
  onMark: () => void;
}) {
  const pins = items.map((item) => {
    const r = data.results[watchKey(item)];
    const news = r && "news" in r ? r.news : null;
    return {
      item,
      news,
      error: r && "error" in r ? r.error : "no answer",
      standing: standing(r, data.newest),
      notes: news ? gaps(news, data.newest) : [],
    };
  });
  const of = (s: string) => pins.filter((p) => p.standing === s);
  const [fresh, quiet, uncovered, failed] = [of("new"), of("quiet"), of("uncovered"), of("failed")];
  const filings = new Set(fresh.flatMap((p) => p.news!.rows.map((f) => f.id))).size;
  const cut = fresh.some((p) => p.news!.total > p.news!.rows.length);
  const pinWord = (n: number) => `${count(n)} pin${n === 1 ? "" : "s"}`;
  const list = (ps: typeof pins) =>
    ps.map((p, i) => (
      <span key={watchKey(p.item)}>
        {i > 0 && "; "}
        <a href={watchHref(p.item)}>
          <Name name={p.item.name} />
        </a>
        {p.notes.length > 0 && ` (${p.notes.join("; ")})`}
      </span>
    ));
  return (
    <section className="card watch-new" aria-label="New since you last looked">
      <div className="card-head">
        <h2>New since you last looked</h2>
        {pins.some((p) => p.news?.markable) && (
          <button type="button" onClick={onMark}>
            Mark as seen
          </button>
        )}
      </div>
      <p role="status">
        {fresh.length > 0
          ? `${cut ? "More than " : ""}${count(filings)} new filing${filings === 1 ? "" : "s"} for ${pinWord(fresh.length)}.`
          : failed.length + uncovered.length === 0
            ? "Nothing new in the filings loaded and checked for your pins."
            : quiet.length > 0
              ? `Nothing new for ${pinWord(quiet.length)}; the others could not be checked.`
              : "Your pins could not be checked."}
      </p>
      {failed.length > 0 && (
        <p className="error">
          Could not check {pinWord(failed.length)}: {failed.map((p) => p.item.name).join("; ")}. There may be new
          filings. ({failed[0]!.error})
        </p>
      )}
      {note && <p className="notice">{note}</p>}
      {fresh.map((p) => (
        <PinNews key={watchKey(p.item)} item={p.item} news={p.news!} notes={p.notes} />
      ))}
      {quiet.length > 0 && <p className="sub">Nothing new among the loaded filings: {list(quiet)}.</p>}
      {uncovered.length > 0 && <p className="sub">Not covered, so nothing can be said: {list(uncovered)}.</p>}
      {data.newest && (
        <p className="muted small">
          Newest filings loaded: {newestText(data.newest)}. Not checked here: 13F, N-PORT, 8-K, 10-Q and 10-K, and
          Senate reports; a House member's trades appear under the member, not the company. Filings made public more
          than 90 days before they were loaded can be left out. Amounts are as filed, rows of one kind added up. “Mark
          as seen” is kept in this browser only.
        </p>
      )}
    </section>
  );
}

/** Every new filing of the pinned companies and investors, until they are marked as seen. */
export function WatchNew({ items }: { items: WatchItem[] }) {
  const [round, setRound] = useState(0);
  const [note, setNote] = useState<string | null>(null);
  const state = useAsync<Look>(
    (s) => look(pinsFor(items, loadMarks()), (pins) => getWatchNews(pins, s)),
    [items.map(watchKey).join(","), round],
  );
  if (items.length === 0) return null;
  // Every pin asked for has a result; a pin just added has none until the next answer.
  if (!state.data || items.some((w) => !state.data!.results[watchKey(w)])) {
    return (
      <section className="card watch-new">
        <h2>New since you last looked</h2>
        {state.error ? <p className="error">Could not check: {state.error}</p> : <p className="muted">Checking your pins…</p>}
      </section>
    );
  }
  const data = state.data;
  const mark = () => {
    const pinned = loadWatchlist().map(watchKey);
    if (saveMarks(markSeen(loadMarks(), data, pinned))) {
      setNote(null);
      setRound(round + 1);
    } else {
      setNote("This browser would not keep the mark (storage is blocked or full), so these stay new.");
    }
  };
  return <WatchNewView items={items} data={data} note={note} onMark={mark} />;
}
