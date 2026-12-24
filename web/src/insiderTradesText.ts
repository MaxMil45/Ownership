// Pure helpers for the "Insider trades" page: the filters that live in the
// address, the preset chips, the saved screens kept in this browser, and the
// words of one row. Facts from filings only; nothing here says why.

import type { InsiderTrade, InsiderTradeFilter } from "./api";
import { roleWords } from "./describe";
import { daysBefore } from "./format";

export const ROLE_CHOICES = [
  { id: "ceo", label: "CEO" },
  { id: "cfo", label: "CFO" },
  { id: "officer", label: "Any officer" },
  { id: "director", label: "Director" },
  { id: "ten_percent", label: "10% owner" },
] as const;

const ROLE_IDS: string[] = ROLE_CHOICES.map((r) => r.id);
const SIDES = ["buy", "sell", "both"];
const SORTS = ["value", "filed", "pct_change"];
const DATE = /^\d{4}-\d{2}-\d{2}$/;

/** The filters kept in the address (page and the rest are separate). */
export const TRADE_FIELDS = [
  "side",
  "role",
  "min_value",
  "max_value",
  "ticker",
  "since",
  "until",
  "exclude_plan",
  "sort",
] as const;
export type TradeField = (typeof TRADE_FIELDS)[number];
export type TradeParams = Record<TradeField, string>;

export const EMPTY_PARAMS: TradeParams = {
  side: "",
  role: "",
  min_value: "",
  max_value: "",
  ticker: "",
  since: "",
  until: "",
  exclude_plan: "",
  sort: "",
};

/** The checked part of an address: unknown words and malformed values are dropped, so the server never gets them. */
export function cleanParams(raw: Record<string, string | undefined>): TradeParams {
  const out: TradeParams = { ...EMPTY_PARAMS };
  const num = (v: string | undefined) => {
    const t = (v ?? "").trim();
    return /^\d+(\.\d+)?(e\d+)?$/i.test(t) ? t : "";
  };
  if (raw.side && SIDES.includes(raw.side) && raw.side !== "both") out.side = raw.side;
  out.role = roleList(raw.role ?? "").join(",");
  out.min_value = num(raw.min_value);
  out.max_value = num(raw.max_value);
  const ticker = (raw.ticker ?? "").trim().toUpperCase();
  if (/^[A-Z0-9.-]{1,12}$/.test(ticker)) out.ticker = ticker;
  if (raw.since && DATE.test(raw.since)) out.since = raw.since;
  if (raw.until && DATE.test(raw.until)) out.until = raw.until;
  if (raw.exclude_plan === "1") out.exclude_plan = "1";
  if (raw.sort && SORTS.includes(raw.sort) && raw.sort !== "value") out.sort = raw.sort;
  return out;
}

/** `"ceo,cfo"` -> `["ceo","cfo"]`: known groups only, once each. */
export function roleList(role: string): string[] {
  const out: string[] = [];
  for (const w of role.split(",").map((x) => x.trim())) if (ROLE_IDS.includes(w) && !out.includes(w)) out.push(w);
  return out;
}

export function toggleRole(role: string, id: string): string {
  const now = roleList(role);
  const next = now.includes(id) ? now.filter((r) => r !== id) : [...now, id];
  // keep the display order
  return ROLE_IDS.filter((r) => next.includes(r)).join(",");
}

/** The request for the API (the address's words are already the API's). */
export function toFilter(p: TradeParams, page: number, pageSize: number): InsiderTradeFilter {
  return {
    since: p.since || undefined,
    until: p.until || undefined,
    side: p.side || undefined,
    role: p.role || undefined,
    min_value: p.min_value || undefined,
    max_value: p.max_value || undefined,
    ticker: p.ticker || undefined,
    exclude_plan: p.exclude_plan || undefined,
    sort: p.sort || undefined,
    limit: pageSize,
    offset: page * pageSize,
  };
}

export interface TradePreset {
  id: string;
  label: string;
  note: string;
  params: Partial<TradeParams>;
}

/** The one-click screens. `today` is `YYYY-MM-DD`; "this week" is the last 7 days including it. */
export function tradePresets(today: string): TradePreset[] {
  return [
    {
      id: "week_buys",
      label: "Biggest buys this week",
      note: "Open-market purchases made public in the last 7 days, largest first",
      params: { side: "buy", since: daysBefore(today, 6) },
    },
    {
      id: "ceo_cfo",
      label: "CEO & CFO buys",
      note: "Purchases by a chief executive or chief financial officer, last 30 days",
      params: { side: "buy", role: "ceo,cfo" },
    },
    {
      id: "director_100k",
      label: "Director buys over $100k",
      note: "Directors' purchases worth more than $100,000, last 30 days",
      params: { side: "buy", role: "director", min_value: "100000" },
    },
    {
      id: "sales_no_plan",
      label: "Biggest sales (plans left out)",
      note: "Open-market sales not marked as 10b5-1 plan trades, last 30 days",
      params: { side: "sell", exclude_plan: "1" },
    },
    {
      id: "ten_percent",
      label: "10% owners",
      note: "Trades by holders of more than 10% of a company, last 30 days",
      params: { role: "ten_percent" },
    },
  ];
}

/** Does the address hold exactly this preset? Dates drift, so only whether `since` is set is compared. */
export function presetIsOn(p: TradePreset, applied: TradeParams): boolean {
  const want: TradeParams = { ...EMPTY_PARAMS, ...p.params };
  return TRADE_FIELDS.every((f) => {
    if (f === "since") return Boolean(want.since) === Boolean(applied.since);
    return want[f] === applied[f];
  });
}

export function sortLabel(sort: string): string {
  return sort === "filed" ? "newest" : sort === "pct_change" ? "largest change of holding" : "largest value";
}

/** "CEO and director", "10% owner": the title as filed first. */
export function tradeRoleWords(t: Pick<InsiderTrade, "officer" | "title" | "director" | "ten_percent_owner" | "other">): string {
  return roleWords({
    officer: t.officer,
    titles: t.title ? [t.title] : [],
    director: t.director,
    ten_percent_owner: t.ten_percent_owner,
    other: t.other,
  });
}

/** "Buy" / "Sale" for code P / S. */
export function sideWord(code: string): string {
  return code === "P" ? "Buy" : code === "S" ? "Sale" : code;
}

/** The plan column: a tag only when the filing says it. */
export function planWord(plan: boolean | null): "plan" | "no plan" | "" {
  return plan === true ? "plan" : plan === false ? "no plan" : "";
}

/** `$12.50`, `$0.0431`, `$1,234`: a per-share price, more places when it is tiny. */
export function priceText(p: number | null): string {
  if (p === null) return "";
  const digits = p >= 100 ? 0 : p >= 1 ? 2 : 4;
  return `$${p.toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits })}`;
}

/** `+12.5%`; "new" cannot be told apart from "unknown", so a missing figure is a dash. */
export function pctText(p: number | null): string {
  if (p === null || !Number.isFinite(p)) return "–";
  const a = Math.abs(p);
  const digits = a >= 100 ? 0 : a >= 10 ? 1 : 2;
  return `${p.toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits })}%`;
}

// ---- saved screens (this browser only) ---------------------------------------

export interface SavedScreen {
  name: string;
  /** The address's query string without `?`, in a fixed field order. */
  query: string;
}

export const SAVED_KEY = "oe_insider_screens_v1";
export const MAX_SCREENS = 20;

/** A canonical query string of the checked parameters (fixed order, only the ones set). */
export function paramsQuery(p: TradeParams): string {
  const u = new URLSearchParams();
  for (const f of TRADE_FIELDS) if (p[f]) u.set(f, p[f]);
  return u.toString();
}

export function queryParams(query: string): TradeParams {
  const raw: Record<string, string> = {};
  new URLSearchParams(query).forEach((v, k) => {
    raw[k] = v;
  });
  return cleanParams(raw);
}

export function parseSavedScreens(raw: string | null): SavedScreen[] {
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const out: SavedScreen[] = [];
    for (const x of parsed) {
      if (!x || typeof x !== "object") continue;
      const { name, query } = x as { name?: unknown; query?: unknown };
      if (typeof name !== "string" || typeof query !== "string") continue;
      const n = name.trim().slice(0, 40);
      if (!n || out.some((s) => s.name === n)) continue;
      out.push({ name: n, query: paramsQuery(queryParams(query)) });
    }
    return out.slice(0, MAX_SCREENS);
  } catch {
    return [];
  }
}

/** Adds or replaces (by name) and returns the new list; the newest first, at most 20. */
export function addScreen(list: SavedScreen[], name: string, params: TradeParams): SavedScreen[] {
  const n = name.trim().slice(0, 40);
  if (!n) return list;
  return [{ name: n, query: paramsQuery(params) }, ...list.filter((s) => s.name !== n)].slice(0, MAX_SCREENS);
}

export function removeScreen(list: SavedScreen[], name: string): SavedScreen[] {
  return list.filter((s) => s.name !== name);
}

export function loadScreens(): SavedScreen[] {
  try {
    return parseSavedScreens(window.localStorage.getItem(SAVED_KEY));
  } catch {
    return [];
  }
}

export function storeScreens(list: SavedScreen[]): boolean {
  try {
    window.localStorage.setItem(SAVED_KEY, JSON.stringify(list));
    return true;
  } catch {
    return false;
  }
}

/** Why a row is marked "check filing", in a sentence (the tag's hover text). */
export function suspectWhy(reason: string | null): string {
  switch (reason) {
    case "shares_over_outstanding":
      return "More shares than the company is known to have outstanding.";
    case "implausible_rows":
      return "Some of this filing's figures are impossible amounts, so the rest are doubtful too.";
    case "price_far_from_company":
      return "The price is over 5 times above or below the company's other recent insider trades.";
    case "price_far_from_market":
      return "The price is over 3 times above or below the market close around the trade day (from your own price file).";
    case "unverifiable_size":
      return "A trade over $1 billion with no share count, other trades or market price to check it against.";
    default:
      return "Probably a typo in the filing.";
  }
}
