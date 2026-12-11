// Pure helpers: no browser APIs, so they are tested on their own.

import type { PageHit } from "./messages.js";

export const DEFAULT_BASE_URL = "http://127.0.0.1:8730";
export const MAX_QUERY = 200;

/**
 * Text someone selected on a page, made into a search: one line, no
 * surrounding quotes or punctuation, no honorifics, at most 200 characters.
 * `null` if nothing useful is left.
 */
export function cleanQuery(raw: string): string | null {
  let q = raw.replace(/\s+/g, " ").trim();
  q = q.replace(/^[\s"'“”‘’(\[]+|[\s"'“”‘’)\].,;:!?]+$/g, "");
  q = q.replace(/^(mr|mrs|ms|dr|sen|rep|hon)\.?\s+/i, "");
  q = q.replace(/[’']s$/, "");
  if (q.length > MAX_QUERY) q = q.slice(0, MAX_QUERY).replace(/\s+\S*$/, "");
  return q.length >= 2 ? q : null;
}

/** `$TSLA`, `nvda`, `BRK.B` -> the ticker; a name -> null. */
export function asTicker(q: string): string | null {
  const m = /^\$?([A-Za-z]{1,6}(?:[.-][A-Za-z]{1,2})?)$/.exec(q.trim());
  return m ? m[1]!.toUpperCase() : null;
}

/**
 * The address of oe serve, only ever on this computer: the token must never
 * go anywhere else. Returns the normalized address or an error message.
 */
export function checkBaseUrl(raw: string): { ok: string } | { error: string } {
  let u: URL;
  try {
    u = new URL(raw.trim());
  } catch {
    return { error: "Not an address. Use http://127.0.0.1:8730" };
  }
  if (u.protocol !== "http:") return { error: "Use http:// (oe serve runs on this computer)." };
  if (u.hostname !== "127.0.0.1" && u.hostname !== "localhost") {
    return { error: "Only 127.0.0.1 or localhost: the token must not leave this computer." };
  }
  if (u.username || u.password || (u.pathname !== "/" && u.pathname !== "") || u.search || u.hash) {
    return { error: "Only the address and port, for example http://127.0.0.1:8730" };
  }
  return { ok: `http://${u.hostname}:${u.port || "80"}` };
}

/** A 64-character hex token, as `oe serve` writes to data/serve/token.txt. */
export function checkToken(raw: string): string | null {
  const t = raw.trim();
  return /^[0-9a-f]{64}$/i.test(t) ? t : null;
}

/** Only links to the SEC, the House Clerk's disclosure site, and Bioguide are made. */
export function safeUrl(url: string): string | null {
  try {
    const u = new URL(url);
    const ok =
      u.protocol === "https:" &&
      (u.hostname === "www.sec.gov" ||
        u.hostname === "disclosures-clerk.house.gov" ||
        u.hostname === "bioguide.congress.gov");
    return ok ? u.toString() : null;
  } catch {
    return null;
  }
}

export function money(v: number): string {
  const a = Math.abs(v);
  const sign = v < 0 ? "-" : "";
  if (a >= 1e12) return `${sign}$${(a / 1e12).toFixed(2)}T`;
  if (a >= 1e9) return `${sign}$${(a / 1e9).toFixed(2)}B`;
  if (a >= 1e6) return `${sign}$${(a / 1e6).toFixed(2)}M`;
  if (a >= 1e4) return `${sign}$${(a / 1e3).toFixed(1)}K`;
  return `${sign}$${Math.round(a).toLocaleString("en-US")}`;
}

export const count = (n: number): string => n.toLocaleString("en-US");

// ---- what the API answers (only the fields used here) ---------------------

export interface Role {
  issuer_cik: number;
  issuer_name: string;
  ticker: string | null;
  director: boolean;
  officer: boolean;
  ten_percent_owner: boolean;
  other: boolean;
  titles: string[];
  last_on: string;
}

export interface RelationshipSummary {
  total: number;
  reports_for: number;
  reported_by: number;
  group_member: number;
  joint_filer: number;
  co_reporter: number;
  parent_name: string | null;
}

export interface Candidate {
  key: string;
  investor_id?: string | null;
  investor_kind?: string | null;
  linked_keys?: string[];
  linked_total?: number;
  display_name: string;
  kinds: string[];
  filings: number;
  first_on: string | null;
  last_on: string | null;
  exact: boolean;
  roles: Role[];
  trades: {
    transaction_date: string;
    code: string;
    shares: number | null;
    value: number | null;
    issuer_name: string;
    ticker: string | null;
    receipt: { url: string };
  }[];
  holdings: { issuer_name: string; submission_type: string; percent: number | null }[];
  contests: { subject_name: string }[];
  official: { bioguide: string; terms: string[]; reports: number; last_filed: string | null } | null;
  fund?: { cik?: number; latest_period: string; positions: number; value_usd: number } | null;
  relationships?: RelationshipSummary | null;
}

export interface OfficialTrade {
  member?: string;
  owner: string | null;
  asset: string;
  ticker: string | null;
  tx_type: string;
  tx_date: string | null;
  amount: string;
  amount_min: number | null;
  amount_max: number | null;
  report_url: string;
}

export interface LookupResponse {
  result: "found" | "needs_a_name" | "too_broad";
  message: string;
  candidates: Candidate[];
}

export interface Company {
  cik: number;
  name: string;
  ticker: string | null;
}

export interface EventItem {
  rule_id: string;
  known_on: string | null;
  headline: string;
  people?: { cik: number | null; name: string; investor_id?: string | null }[];
  receipts: { url: string }[];
}

// ---- plain words ----------------------------------------------------------

export function roleWords(r: Role): string {
  const parts: string[] = [];
  if (r.officer) parts.push(r.titles[0] ? r.titles[0] : "officer");
  if (r.director) parts.push("director");
  if (r.ten_percent_owner) parts.push("10% owner");
  return parts.length ? parts.join(", ") : "insider";
}

export function kindLabel(kind: string): string {
  return (
    { insider: "Insider", holder: "5%+ holder", contest: "Proxy fight", official: "Congress", fund: "Fund (13F)" }[kind] ?? kind
  );
}

/** Who they are, in one line. */
export function whoLine(c: Candidate): string {
  if (c.official) return c.official.terms[0] ? `Member of Congress (${c.official.terms[0]})` : "Member of Congress";
  if (c.fund) {
    return c.fund.positions === 0
      ? "Files 13F notices (another manager reports for it)"
      : `Fund manager: ${money(c.fund.value_usd)} in ${count(c.fund.positions)} holdings (13F)`;
  }
  const roles = [...c.roles].sort((a, b) => b.last_on.localeCompare(a.last_on));
  const r = roles[0];
  if (r) {
    const more = roles.length > 1 ? ` +${roles.length - 1} more` : "";
    return `${roleWords(r)} at ${r.issuer_name}${more}`;
  }
  const h = c.holdings[0];
  if (h) return `Holds over 5% of ${h.issuer_name}`;
  const k = c.contests[0];
  if (k) return `Proxy fight at ${k.subject_name}`;
  return `${count(c.filings)} filings`;
}

/** What they did last, if anything. */
export function lastLine(c: Candidate): string | null {
  const t = c.trades[0];
  if (t) {
    const what = t.code === "P" ? "Bought" : "Sold";
    const value = t.value !== null ? ` (${money(t.value)})` : "";
    return `${what} ${t.ticker ?? t.issuer_name}${value} on ${t.transaction_date}`;
  }
  if (c.official && c.official.reports > 0) {
    return `${count(c.official.reports)} trade reports, latest filed ${c.official.last_filed ?? "?"}`;
  }
  const h = c.holdings[0];
  if (h) return `${h.submission_type}${h.percent !== null ? `, ${h.percent.toFixed(1)}%` : ""}`;
  return null;
}

/** `insider.cluster_buy@1` -> `Cluster buy`. */
export function ruleLabel(ruleId: string): string {
  const f = ruleId.split("@")[0] ?? ruleId;
  return (
    {
      "insider.cluster_buy": "Cluster buy",
      "insider.planned_sale": "Planned sale",
      "insider.plan_terminated": "Plan ended",
      "activist.new_13d": "New 13D",
      "activist.passive_to_active": "Passive to active",
      "activist.proxy_contest": "Proxy fight",
      "fund.new_position": "New 13F position",
      "fund.exit": "13F exit",
      "fund.big_change": "13F big change",
      "company.leadership_change": "Officers or directors (8-K)",
    }[f] ?? f
  );
}

/** Short registry note for one extension row (linked identities and fund family / groups). */
export function investorNote(c: Candidate): string | null {
  const parts: string[] = [];
  if (c.linked_total && c.linked_total > 1) {
    parts.push(`${count(c.linked_total)} linked identities`);
  }
  const rel = c.relationships;
  if (rel && rel.total > 0) {
    if (rel.parent_name) {
      parts.push(`13F reported by ${rel.parent_name}`);
    } else if (rel.reports_for > 0) {
      parts.push(`13F reports for ${count(rel.reports_for)} manager${rel.reports_for === 1 ? "" : "s"}`);
    }
    if (rel.group_member > 0) {
      parts.push(`${count(rel.group_member)} 13D/G group partner${rel.group_member === 1 ? "" : "s"}`);
    }
    if (parts.length === 0) {
      parts.push(`${count(rel.total)} related investor${rel.total === 1 ? "" : "s"}`);
    }
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

/** The app's address for a search or a profile, after its login link. */
export function appPath(
  login: string,
  to: { q: string } | { id: string; name?: string } | { name: string; key: string } | { cik: number },
): string {
  const p = new URLSearchParams();
  let route: string;
  if ("q" in to) {
    route = "/search";
    p.set("q", to.q);
  } else if ("cik" in to) {
    route = "/company";
    p.set("cik", String(to.cik));
  } else if ("id" in to) {
    route = "/lookup";
    p.set("id", to.id);
    if (to.name) p.set("name", to.name);
  } else {
    route = "/lookup";
    p.set("name", to.name);
    p.set("key", to.key);
  }
  return `${login}#${route}?${p.toString()}`;
}

/** A member's trade in a few words: "Spouse bought NVDA, $1.00M–$5.00M, 2026-01-14". */
export function officialTradeLine(t: OfficialTrade): string {
  const who = { SP: "Spouse", JT: "Joint", DC: "Child" }[t.owner ?? ""] ?? "Self";
  const what = t.tx_type === "P" ? "bought" : t.tx_type === "E" ? "exchanged" : t.tx_type === "S (partial)" ? "sold part of" : "sold";
  const range =
    t.amount_min === null
      ? t.amount || "?"
      : t.amount_max === null
        ? `over ${money(t.amount_min - 1)}`
        : `${money(t.amount_min)}–${money(t.amount_max)}`;
  const asset = t.ticker ?? (t.asset.length > 40 ? `${t.asset.slice(0, 40)}…` : t.asset);
  return `${who} ${what} ${asset}, ${range}${t.tx_date ? `, ${t.tx_date}` : ""}`;
}

// ---- who has a stake in a company (GET /v1/holders) -------------------------

export interface HolderSource {
  kind: string; // 13f, 13d, 13g, form4
  as_of: string;
  filed_on: string;
  shares: number | null;
  percent: number | null;
  detail: string;
  receipt: string;
}

export interface HolderRow {
  name: string;
  ciks: number[];
  linked_by: string;
  roles: string | null;
  shares: number;
  sources: HolderSource[];
}

export interface HolderView {
  cik: number;
  period: string | null;
  outstanding: { shares: number; as_of: string } | null;
  total_lines: number;
  managers_13f: number;
  stakes_listed: number;
  stakes_exited: number;
  insiders_listed: number;
  rows: HolderRow[];
}

/** What kind of filing a stake comes from, in a few words. */
export function stakeSource(kind: string): string {
  return (
    {
      "13f": "fund (13F)",
      "13g": "5%+ passive (13G)",
      "13d": "5%+ may seek change (13D)",
      form4: "insider (Form 4)",
    }[kind] ?? kind
  );
}

/** Share counts in a few characters: 1.2B, 34.5M, 12,300. */
export function shareCount(n: number): string {
  const a = Math.abs(n);
  if (a >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
  if (a >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  return count(Math.round(n));
}

/** One holder: its share of the company, how much, from which filing and when.
 *  "8.9% · 1.33B shares · fund (13F), 2026-09-30". The percent is the newest
 *  source's own figure, else shares / shares outstanding. */
export function stakeLine(row: HolderRow, outstanding: HolderView["outstanding"]): string {
  const src = row.sources[0];
  const withPct = row.sources.find((s) => s.percent !== null);
  let pct: number | null = withPct?.percent ?? null;
  if (pct === null && outstanding && outstanding.shares > 0 && row.shares > 0) {
    pct = (row.shares / outstanding.shares) * 100;
  }
  const parts: string[] = [];
  if (pct !== null && Number.isFinite(pct)) parts.push(`${pct < 0.1 ? pct.toFixed(2) : pct.toFixed(1)}%`);
  if (row.shares > 0) parts.push(`${shareCount(row.shares)} shares`);
  if (src) parts.push(`${stakeSource(src.kind)}, ${src.as_of || src.filed_on}`);
  return parts.join(" · ");
}

/** Who a holder is at the company: the roles filed on Forms 3/4/5, or how many
 *  kinds of filings show the stake. */
export function stakeWho(row: HolderRow): string | null {
  if (row.roles) return row.roles;
  const kinds = [...new Set(row.sources.map((s) => s.kind))];
  return kinds.length > 1 ? `seen in ${kinds.map(stakeSource).join(", ")}` : null;
}

// ---- names and tickers found on a page ------------------------------------

export interface MatchResponse {
  people: { text: string; card: Candidate }[];
  companies: { ticker: string; cik: number; name: string }[];
}

/** What the page scanner shows for each match of `POST /v1/match`. */
export function hitsFromMatch(r: MatchResponse): PageHit[] {
  const hits: PageHit[] = [];
  for (const p of r.people) {
    const c = p.card;
    hits.push({
      text: p.text,
      kind: "person",
      name: c.display_name,
      line: whoLine(c),
      last: lastLine(c),
      note: investorNote(c),
      open: c.investor_id ? { id: c.investor_id, name: c.display_name } : { name: c.display_name, key: c.key },
    });
  }
  for (const c of r.companies) {
    hits.push({
      text: c.ticker,
      kind: "company",
      name: c.name,
      line: `Company, ticker ${c.ticker}`,
      last: null,
      note: null,
      open: { cik: c.cik },
    });
  }
  return hits;
}

/**
 * A site the person typed ("reuters.com", "www.reuters.com/markets",
 * "https://www.reuters.com/x") as a host and the permission pattern for it
 * and its subdomains. Only https sites, never this computer.
 */
export function siteToPattern(raw: string): { host: string; pattern: string } | { error: string } {
  let t = raw.trim().toLowerCase();
  if (!t) return { error: "Type a site, for example reuters.com" };
  if (!/^[a-z][a-z0-9+.-]*:\/\//.test(t)) t = `https://${t}`;
  let u: URL;
  try {
    u = new URL(t);
  } catch {
    return { error: "Not a site address." };
  }
  if (u.protocol !== "https:") return { error: "Only https sites." };
  const host = u.hostname.replace(/^www\./, "");
  if (!/^(?:[a-z0-9-]+\.)+[a-z]{2,}$/.test(host)) return { error: "Use a site name like reuters.com." };
  return { host, pattern: `https://*.${host}/*` };
}
