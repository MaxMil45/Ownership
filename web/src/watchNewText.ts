// "New since you last looked": the markers kept in this browser, and the words
// for what the server found. Pure functions; WatchNew.tsx fetches and shows.
//
// A marker is the server's own `read_at` and `recent` from the answer that was
// on screen, never the time of the click, so a filing loaded in between is
// still new next time (see crates/oe-store/src/watch_new.rs).

import type {
  WatchFiling,
  WatchItemNews,
  WatchNewest,
  WatchNewsResponse,
  WatchPin,
  WatchSource,
  WatchTrade,
} from "./api";
import { codeLabel } from "./asOfText";
import { percent } from "./format";
import { watchKey, type WatchItem } from "./watchlist";

const KEY = "oe_watch_seen_v1";
/** The server's limits for one request. */
export const PINS_PER_REQUEST = 8;
const MAX_SEEN = 300;

export interface Mark {
  since: string;
  seen: string[];
}
export type Marks = Record<string, Mark>;

/** Reads the markers. One that cannot be read is dropped: its pin starts again, showing more, not less. */
export function parseMarks(raw: string | null): Marks {
  if (!raw) return {};
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: Marks = {};
    for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
      const m = v as Partial<Mark> | null;
      if (
        m &&
        typeof m.since === "string" &&
        /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{6}Z$/.test(m.since) &&
        Array.isArray(m.seen) &&
        m.seen.length <= MAX_SEEN &&
        m.seen.every((x) => typeof x === "string" && /^[A-Za-z0-9-]{1,40}$/.test(x))
      ) {
        out[k] = { since: m.since, seen: m.seen };
      }
    }
    return out;
  } catch {
    return {};
  }
}

export function loadMarks(): Marks {
  try {
    return parseMarks(localStorage.getItem(KEY));
  } catch {
    return {};
  }
}

/** False when the browser would not keep them. */
export function saveMarks(marks: Marks): boolean {
  try {
    localStorage.setItem(KEY, JSON.stringify(marks));
    return true;
  } catch {
    return false;
  }
}

export function pinsFor(items: WatchItem[], marks: Marks): WatchPin[] {
  return items.map((w) => {
    const key = watchKey(w);
    return {
      key,
      ...(w.kind === "company" ? { kind: "company", cik: w.cik } : { kind: "investor", id: w.id }),
      ...marks[key],
    };
  });
}

/** One pin's answer, or why there is none. */
export type PinResult = { news: WatchItemNews; readAt: string } | { error: string };

export interface Look {
  results: Record<string, PinResult>;
  newest: WatchNewest | null;
}

/** Asks for every pin, a few at a time. A failed request leaves its own pins as errors and the rest standing. */
export async function look(
  pins: WatchPin[],
  ask: (pins: WatchPin[]) => Promise<WatchNewsResponse>,
): Promise<Look> {
  const groups: WatchPin[][] = [];
  for (let i = 0; i < pins.length; i += PINS_PER_REQUEST) groups.push(pins.slice(i, i + PINS_PER_REQUEST));
  const out: Look = { results: {}, newest: null };
  await Promise.all(
    groups.map(async (group) => {
      try {
        const answer = await ask(group);
        const byKey = new Map(answer.items.map((i) => [i.key, i]));
        out.newest = answer.newest;
        for (const p of group) {
          const news = byKey.get(p.key);
          out.results[p.key] = news
            ? { news, readAt: answer.read_at }
            : { error: "the answer left this pin out" };
        }
      } catch (e) {
        for (const p of group) out.results[p.key] = { error: e instanceof Error ? e.message : String(e) };
      }
    }),
  );
  return out;
}

/** The markers after "Mark as seen": only pins that were checked and shown in full move on, never backwards. */
export function markSeen(marks: Marks, shown: Look, pinned: string[]): Marks {
  const out: Marks = {};
  for (const key of pinned) {
    const old = marks[key];
    const r = shown.results[key];
    const next = r && "news" in r && r.news.markable ? { since: r.readAt, seen: r.news.recent } : undefined;
    const keep = next && (!old || next.since > old.since) ? next : old;
    if (keep) out[key] = keep;
  }
  return out;
}

const SOURCES: Record<WatchSource, { name: string; newest: keyof WatchNewest }> = {
  ownership: { name: "Forms 3/4/5", newest: "ownership" },
  form144: { name: "Form 144", newest: "form144" },
  schedule13: { name: "13D/G", newest: "schedule13" },
  schedule13d: { name: "13D", newest: "schedule13" },
  contest: { name: "proxy contests", newest: "contest" },
  house: { name: "House reports", newest: "house" },
};

/**
 * What a pin's answer means. `quiet` is the only one that may be shown as
 * "nothing new"; `uncovered` was not, or could not be, looked at.
 */
export type Standing = "failed" | "uncovered" | "new" | "quiet";

export function standing(r: PinResult | undefined, newest: WatchNewest | null): Standing {
  if (!r || "error" in r) return "failed";
  if (r.news.total > 0) return "new";
  const loaded = r.news.checked.some((s) => newest?.[SOURCES[s].newest]);
  return loaded && r.news.any_loaded ? "quiet" : "uncovered";
}

/** What was not looked at for this pin, in words. */
export function gaps(n: WatchItemNews, newest: WatchNewest | null): string[] {
  const out: string[] = [];
  if (n.problem === "no_number") out.push("known by name only, and filings are never matched by name");
  if (n.problem === "unknown_id") out.push("no longer in the investor registry: open it from Search and pin it again");
  if (n.problem === "no_house_reports") out.push("no House reports loaded for this member (Senate reports are not supported)");
  const none = n.checked.filter((s) => !newest?.[SOURCES[s].newest]).map((s) => SOURCES[s].name);
  if (none.length > 0) out.push(`no ${none.join(", ")} loaded at all`);
  if (n.checked.length > 0 && !n.any_loaded) out.push("no filing of the kinds checked is loaded for it, of any date");
  if (n.checked.includes("schedule13d")) out.push("13G not checked");
  if (n.files_13f) out.push("13F reports not checked");
  return out;
}

const num = (n: number) => n.toLocaleString("en-US", { maximumFractionDigits: 4 });

function tradeText(t: WatchTrade): string {
  const what = t.derivative ? "options or other derivatives" : "shares";
  const amount = t.shares === null ? `${what}, number not stated on every row` : `${num(t.shares)} ${what}`;
  let price = "";
  // Prices only where they are what was paid: open-market rows of shares.
  if (!t.derivative && (t.code === "P" || t.code === "S") && t.price_min !== null && t.price_max !== null) {
    price =
      t.price_min === t.price_max ? ` at $${num(t.price_min)}` : ` at $${num(t.price_min)} to $${num(t.price_max)}`;
    if (t.price_missing) price += " (price missing on some rows)";
  }
  const rows = t.rows > 1 ? ` in ${t.rows} rows` : "";
  return `${codeLabel(t.code)}: ${amount}${price}${rows}`;
}

/** What the filing states, as filed; no totals in dollars and no reading of why. */
export function factText(f: WatchFiling): string {
  switch (f.kind) {
    case "ownership":
      return f.trades.length > 0
        ? f.trades.map(tradeText).join("; ")
        : "No trades in the filing; open it for the holdings it lists";
    case "form144": {
      const parts = f.notices.map(
        (n) => `${n.units === null ? "number not stated" : num(n.units)} ${n.class_title}`,
      );
      return `Notice of a proposed sale${parts.length > 0 ? `: ${parts.join("; ")}` : ""}`;
    }
    case "schedule13":
      return f.percent === null
        ? "Percent of the class not stated"
        : `${percent(f.percent)} of the class${f.shares === null ? "" : `, ${num(f.shares)} shares`}${
            f.who.length > 1 ? " (the largest stated by one filer)" : ""
          }`;
    case "contest":
      return "Contested proxy filing";
    case "house": {
      if (!f.read) return "This report's trades were not read; open the report";
      if (f.house.length === 0) return "No trades were found in this report; open it to check";
      const first = f.house.slice(0, 3).map((t) => {
        const side =
          t.tx_type === "P" ? "Buy" : t.tx_type === "E" ? "Exchange" : t.tx_type === "S (partial)" ? "Partial sale" : "Sale";
        const owner =
          t.owner === "SP" ? " (spouse)" : t.owner === "JT" ? " (joint)" : t.owner === "DC" ? " (dependent child)" : "";
        return `${side}${owner}: ${t.asset}, ${t.amount}`;
      });
      const more = f.house.length - first.length;
      return first.join("; ") + (more > 0 ? `; and ${more} more` : "");
    }
  }
}

export function formText(f: WatchFiling): string {
  if (f.kind === "house") return "House report";
  const base = f.form.replace(/\/A$/, "");
  return f.kind === "schedule13" ? base.replace(/^SCHEDULE /, "Schedule ") : `Form ${base}`;
}

/** "Forms 3/4/5 to 2026-12-15 · Form 144: none loaded". */
export function newestText(n: WatchNewest): string {
  return (["ownership", "form144", "schedule13", "contest", "house"] as const)
    .map((k) => {
      const name = SOURCES[k].name;
      return n[k] ? `${name} to ${n[k]}` : `${name}: none loaded`;
    })
    .join(" · ");
}
