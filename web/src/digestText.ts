// The home page's "this week" digest: what each kind of filing did lately,
// against its usual week. Pure functions; the page fetches.

import type { CountsResponse, EventItem } from "./api";
import { daysBefore, ruleFamily } from "./format";

/** A kind of filing on the home page: one or more rule families. */
export interface Group {
  id: string;
  title: string;
  /** The question the card answers. */
  question: string;
  families: string[];
  /** Which items the card lists first. */
  sort: "largest" | "newest";
  color: string;
  /** Where "See all" goes. */
  href: string;
  /** Days the listed items may come from (default WEEK). */
  itemDays?: number;
  /** A line under the count, when the kind has a rhythm of its own. */
  note?: string;
}

/** Fixed order; the colors follow it (`--s1`... in order, never cycled). */
export const GROUPS: Group[] = [
  {
    id: "buys",
    title: "Insider buying",
    question: "Several insiders bought their own company's shares",
    families: ["insider.cluster_buy"],
    sort: "largest",
    color: "var(--s1)",
    href: "#/events?rule=insider.cluster_buy",
  },
  {
    id: "sales",
    title: "Planned insider sales",
    question: "Insiders said they intend to sell (Form 144), or ended a trading plan",
    families: ["insider.planned_sale", "insider.plan_terminated"],
    sort: "largest",
    color: "var(--s2)",
    href: "#/events?rule=insider.planned_sale",
  },
  {
    id: "activists",
    title: "Activists and 5% holders",
    question: "New 13Ds, passive holders turning active, proxy fights",
    families: ["activist.new_13d", "activist.passive_to_active", "activist.proxy_contest"],
    sort: "newest",
    color: "var(--s3)",
    href: "#/events?rule=activist.new_13d",
  },
  {
    id: "funds",
    title: "Fund moves (13F)",
    question: "Large new positions, exits and big changes by funds",
    families: ["fund.new_position", "fund.exit", "fund.big_change"],
    sort: "largest",
    color: "var(--s4)",
    href: "#/events?rule=fund.big_change",
    itemDays: 91,
    note:
      "13F reports come in during the 45 days after each quarter ends, and the SEC's data sets some weeks later, so most weeks have none.",
  },
];

/** The color of the House members' card (after the event groups). */
export const CONGRESS_COLOR = "var(--s5)";

export function groupOf(ruleId: string): Group | undefined {
  const f = ruleFamily(ruleId);
  return GROUPS.find((g) => g.families.includes(f));
}

/** Days in one window of the digest. */
export const WEEK = 7;
/** Earlier windows the sparkline shows and "usually" is taken from. */
export const HISTORY_WEEKS = 12;

export interface WeekCounts {
  /** The last day with data (`YYYY-MM-DD`): the digest's "today". */
  through: string;
  /** Events in each of the last HISTORY_WEEKS + 1 weeks, oldest first; the last is "this week". */
  weeks: { from: string; to: string; events: number }[];
  thisWeek: number;
  /** Median of the earlier weeks. */
  usual: number;
}

function median(xs: number[]): number {
  if (xs.length === 0) return 0;
  const s = [...xs].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m]! : (s[m - 1]! + s[m]!) / 2;
}

/** The last day any rule has an event, or null for an empty feed. */
export function lastDay(c: CountsResponse): string | null {
  let last: string | null = null;
  for (const r of c.counts) if (last === null || r.day > last) last = r.day;
  return last;
}

/** Weekly counts for one group, the weeks ending on `through`. */
export function weekCounts(c: CountsResponse, group: Group, through: string): WeekCounts {
  const weeks: WeekCounts["weeks"] = [];
  for (let i = HISTORY_WEEKS; i >= 0; i--) {
    const to = daysBefore(through, i * WEEK);
    weeks.push({ from: daysBefore(to, WEEK - 1), to, events: 0 });
  }
  const first = weeks[0]!.from;
  for (const r of c.counts) {
    if (r.day < first || r.day > through) continue;
    if (!group.families.includes(ruleFamily(r.rule_id))) continue;
    const w = weeks.find((x) => r.day >= x.from && r.day <= x.to);
    if (w) w.events += r.events;
  }
  const thisWeek = weeks[weeks.length - 1]!.events;
  return {
    through,
    weeks,
    thisWeek,
    usual: median(weeks.slice(0, -1).map((w) => w.events)),
  };
}

/** "about 9 a week", "usually none", "usually 1 a week". */
export function usualText(usual: number): string {
  if (usual === 0) return "usually none";
  const n = usual < 10 ? Math.round(usual * 10) / 10 : Math.round(usual);
  return `usually about ${n.toLocaleString("en-US")} a week`;
}

/** The items a card lists: merged from one answer per family, best first. */
export function topItems(lists: EventItem[][], sort: Group["sort"], n: number): EventItem[] {
  const all = lists.flat();
  const byNewest = (a: EventItem, b: EventItem) => (b.known_on ?? "").localeCompare(a.known_on ?? "");
  const amount = (e: EventItem) => e.amount_usd ?? -1;
  all.sort(sort === "largest" ? (a, b) => amount(b) - amount(a) || byNewest(a, b) : byNewest);
  return all.slice(0, n);
}

/** The first `n` items about different companies, so one busy company does not fill a card. */
export function oneEach(items: EventItem[], n: number): EventItem[] {
  const seen = new Set<number>();
  const out: EventItem[] = [];
  for (const e of items) {
    if (e.issuer_cik !== null) {
      if (seen.has(e.issuer_cik)) continue;
      seen.add(e.issuer_cik);
    }
    out.push(e);
    if (out.length === n) break;
  }
  return out;
}

/**
 * A mixed list: the newest few rows of every kind, newest first. Straight "newest"
 * is nothing but planned sales, which outnumber everything else each day.
 */
export function mixedLatest(lists: EventItem[][], perKind: number): EventItem[] {
  const picked = lists.map((l) => rowsOf(topItems([l], "newest", l.length)).slice(0, perKind).flatMap((r) => r.events));
  return topItems(picked, "newest", Number.MAX_SAFE_INTEGER);
}

/** A ticker as filed, or null for placeholders such as "N/A" or "NONE". */
export function cleanTicker(t: string | null): string | null {
  if (!t) return null;
  const u = t.trim().toUpperCase();
  return u === "" || u === "N/A" || u === "NA" || u === "NONE" || u === "-" ? null : t.trim();
}

/** The latest House trades by report date, leaving out trade dates after the report or the data (typos). */
export function latestReported<T extends { tx_date: string | null; filed_on: string | null }>(
  trades: T[],
  through: string,
  n: number,
): T[] {
  return trades
    .filter((t) => t.tx_date !== null && t.tx_date <= through && (t.filed_on === null || t.tx_date <= t.filed_on))
    .sort(
      (a, b) =>
        (b.filed_on ?? "").localeCompare(a.filed_on ?? "") || (b.tx_date ?? "").localeCompare(a.tx_date ?? ""),
    )
    .slice(0, n);
}

/** True for a planned sale whose seller sells on a routine schedule. */
export function isRoutine(e: EventItem): boolean {
  return e.headline.endsWith("(routine seller)");
}

/** Events of the same day, kind and company: one row in a list. */
export interface EventRow {
  key: string;
  events: EventItem[];
}

/** Groups consecutive-or-not events sharing day, rule family and company, keeping first-seen order. */
export function rowsOf(events: EventItem[]): EventRow[] {
  const rows: EventRow[] = [];
  const index = new Map<string, EventRow>();
  for (const e of events) {
    const id =
      e.issuer_cik === null
        ? null
        : `${e.known_on ?? "?"}|${ruleFamily(e.rule_id)}|${e.issuer_cik}`;
    const row = id === null ? undefined : index.get(id);
    if (row) {
      row.events.push(e);
    } else {
      const r = { key: e.key, events: [e] };
      rows.push(r);
      if (id !== null) index.set(id, r);
    }
  }
  return rows;
}

/** The sum of the rows' dollar amounts, or null when none has one. */
export function rowAmount(row: EventRow): number | null {
  const xs = row.events.map((e) => e.amount_usd).filter((v): v is number => v !== null);
  return xs.length ? xs.reduce((a, b) => a + b, 0) : null;
}
