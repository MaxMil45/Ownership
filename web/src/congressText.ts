// Pure helpers for the Congress page: the filters that live in the address,
// the words for amounts that are ranges, and the rows of the sector view.
// Facts from the House reports only; nothing here says why anyone traded.

import type { CommitteeSeat, RankedCompany, RankedSector, RankingFilterQuery, RankingResponse, RankMember } from "./api";
import { count, daysBefore, money } from "./format";

export type PeriodId = "30d" | "90d" | "12m" | "all";

export const PERIODS: { id: PeriodId; label: string; days: number | null }[] = [
  { id: "30d", label: "30 days", days: 30 },
  { id: "90d", label: "90 days", days: 90 },
  { id: "12m", label: "12 months", days: 365 },
  { id: "all", label: "Since 2014", days: null },
];

export const WHOSE: { id: string; label: string }[] = [
  { id: "", label: "Anyone's account" },
  { id: "self", label: "The member" },
  { id: "spouse", label: "Spouse" },
  { id: "joint", label: "Joint" },
  { id: "child", label: "Child" },
];

export const ORDERS: { id: Order; label: string }[] = [
  { id: "members", label: "Most members" },
  { id: "trades", label: "Most trades" },
  { id: "value", label: "Largest amount" },
];

export type Order = "members" | "trades" | "value";
export type RankSide = "buy" | "sale";

/** SIC divisions as the API names them; `?` is the group with no industry code. */
export const SECTORS: { id: string; label: string }[] = [
  { id: "A", label: "Agriculture, forestry and fishing" },
  { id: "B", label: "Mining and energy extraction" },
  { id: "C", label: "Construction" },
  { id: "D", label: "Manufacturing" },
  { id: "E", label: "Transport, communications, utilities" },
  { id: "F", label: "Wholesale trade" },
  { id: "G", label: "Retail trade" },
  { id: "H", label: "Finance, insurance and real estate" },
  { id: "I", label: "Services" },
  { id: "J", label: "Public administration" },
  { id: "?", label: "No industry code on file" },
];

export const sectorLabel = (id: string): string => SECTORS.find((s) => s.id === id)?.label ?? id;

export interface CongressFilters {
  period: PeriodId;
  owner: string;
  committee: string;
  sector: string;
  rank: RankSide;
  order: Order;
  /** How many companies to list (the API allows up to 100). */
  top: number;
}

export const DEFAULT_TOP = 15;
export const MAX_TOP = 100;

const OWNERS = WHOSE.map((w) => w.id).filter(Boolean);
const SECTOR_IDS = SECTORS.map((s) => s.id);
const COMMITTEE = /^[A-Za-z0-9]{1,10}$/;

/** The filters in an address; anything unknown falls back to the default. `focused`: a member or company is chosen. */
export function readFilters(params: Record<string, string>, focused: boolean): CongressFilters {
  const period = PERIODS.find((p) => p.id === params.period)?.id ?? (focused ? "all" : "12m");
  const top = Math.round(Number(params.top));
  return {
    period,
    owner: OWNERS.includes(params.owner ?? "") ? params.owner! : "",
    committee: COMMITTEE.test(params.committee ?? "") ? params.committee! : "",
    sector: SECTOR_IDS.includes(params.sector ?? "") ? params.sector! : "",
    rank: params.rank === "sale" ? "sale" : "buy",
    order: ORDERS.find((o) => o.id === params.order)?.id ?? "members",
    top: top >= 1 && top <= MAX_TOP ? top : DEFAULT_TOP,
  };
}

/** The address parameters for these filters; defaults are left out so addresses stay short. */
export function filterParams(f: CongressFilters, focused: boolean): Record<string, string | undefined> {
  return {
    period: f.period === (focused ? "all" : "12m") ? undefined : f.period,
    owner: f.owner || undefined,
    committee: f.committee || undefined,
    sector: f.sector || undefined,
    rank: f.rank === "sale" ? "sale" : undefined,
    order: f.order === "members" ? undefined : f.order,
    top: f.top === DEFAULT_TOP ? undefined : String(f.top),
  };
}

/** First day of the period (`YYYY-MM-DD`), or undefined for the whole record. */
export function periodSince(id: PeriodId, today: string): string | undefined {
  const days = PERIODS.find((p) => p.id === id)?.days;
  return days ? daysBefore(today, days) : undefined;
}

export function rankingQuery(f: CongressFilters, today: string): RankingFilterQuery {
  return {
    side: f.rank,
    order: f.order,
    since: periodSince(f.period, today),
    owner: f.owner || undefined,
    committee: f.committee || undefined,
    sector: f.sector || undefined,
    limit: f.top,
  };
}

/** `1 trade`, `12 trades`. */
export const tradesText = (n: number): string => `${count(n)} trade${n === 1 ? "" : "s"}`;

/** `$1,001–$15,000`, or `at least $50.00M` when a top band has no upper end. */
export function amountText(low: number, high: number, open: boolean): string {
  if (open) return `at least ${money(low)}`;
  return low === high ? money(low) : `${money(low)}–${money(high)}`;
}

export interface SideView {
  trades: number;
  members: number;
  low: number;
  high: number;
  open: boolean;
  top: RankMember[];
}

/** The figures of the side being ranked. */
export function sideView(c: RankedCompany, side: RankSide): SideView {
  return side === "buy"
    ? { trades: c.buys, members: c.buyers, low: c.buy_low, high: c.buy_high, open: c.buy_open, top: c.top_buyers }
    : { trades: c.sales, members: c.sellers, low: c.sale_low, high: c.sale_high, open: c.sale_open, top: c.top_sellers };
}

/** Where a company's name links: its page, or the trades of its ticker when it has no CIK. */
export function companyKey(c: Pick<RankedCompany, "issuer_cik" | "ticker">): { cik?: string; ticker?: string } {
  if (c.ticker) return { ticker: c.ticker };
  if (c.issuer_cik) return { cik: String(c.issuer_cik) };
  return {};
}

/** What did not enter the numbers, in words; empty when nothing was left out. */
export function leftOutText(r: Pick<RankingResponse, "left_out" | "repeats_merged">): string {
  const l = r.left_out;
  const parts: string[] = [];
  if (l.no_company) parts.push(`${count(l.no_company)} with no ticker or company (bonds, funds and the like)`);
  if (l.exchanges) parts.push(`${count(l.exchanges)} exchanges, which are neither buys nor sales`);
  if (l.after_report) parts.push(`${count(l.after_report)} dated after the report that lists them`);
  if (l.not_linked) parts.push(`${count(l.not_linked)} from reports not yet matched to a member`);
  const merged =
    r.repeats_merged > 0
      ? `${count(r.repeats_merged)} line${r.repeats_merged === 1 ? "" : "s"} listed again in a later report counted once.`
      : "";
  const left = parts.length ? `Left out: ${parts.join("; ")}.` : "";
  return [left, merged].filter(Boolean).join(" ");
}

export interface SectorRow {
  sector: string;
  name: string;
  companies: number;
  buys: number;
  sales: number;
  /** Bar widths as a share of the largest count, 0 to 100. */
  buyWidth: number;
  saleWidth: number;
  buyText: string;
  saleText: string;
}

/** The rows of the sector view, largest first, with bar widths on one shared scale. */
export function sectorRows(sectors: RankedSector[]): SectorRow[] {
  const max = Math.max(1, ...sectors.flatMap((s) => [s.buys, s.sales]));
  return sectors
    .map((s) => ({
      sector: s.sector,
      name: s.name,
      companies: s.companies,
      buys: s.buys,
      sales: s.sales,
      buyWidth: Math.round((s.buys / max) * 100),
      saleWidth: Math.round((s.sales / max) * 100),
      buyText: s.buys ? amountText(s.buy_low, s.buy_high, s.buy_open) : "",
      saleText: s.sales ? amountText(s.sale_low, s.sale_high, s.sale_open) : "",
    }))
    .sort((a, b) => b.buys + b.sales - (a.buys + a.sales) || a.sector.localeCompare(b.sector));
}

/** `Chair`, `Ranking Member`, or the side when there is no title. */
export function seatTitle(s: Pick<CommitteeSeat, "title" | "side">): string {
  if (s.title) return s.title;
  return s.side === "minority" ? "Minority" : s.side === "majority" ? "Majority" : "";
}

/** A one-line seat: `Chair · House Committee on Agriculture`. */
export function seatLine(s: CommitteeSeat): string {
  const t = seatTitle(s);
  return t ? `${t} · ${s.name}` : s.name;
}

/** The sentence to show with any committee filter or list. */
export function committeeNote(asOf: string | null): string {
  return asOf
    ? `Committee seats as of ${asOf}, the only date stored. A member may not have sat there when they traded, and nothing here links a trade to a committee's work.`
    : "No committee seats are stored yet.";
}

/** The sentence under the ranking: what is counted, and its delay. */
export const RANKING_NOTE =
  "Ranked by trades as members reported them, up to 45 days after they happened, and in dollar ranges: the amounts are the ranges' ends added up, never exact figures. It says what was reported, not why.";

/** The text of the active filters, for the heading of the ranking. */
export function filterSummary(f: CongressFilters, committeeName: string | null): string {
  const bits: string[] = [PERIODS.find((p) => p.id === f.period)?.label ?? ""];
  if (f.owner) bits.push(WHOSE.find((w) => w.id === f.owner)?.label.toLowerCase() ?? f.owner);
  if (committeeName) bits.push(`on ${committeeName}`);
  if (f.sector) bits.push(sectorLabel(f.sector).toLowerCase());
  return bits.filter(Boolean).join(" · ");
}

/** An asset as a House report names it, without the ticker, type code and share-class words: for tight spaces. */
export function shortAsset(asset: string): string {
  const s = asset
    .replace(/\s*\[[A-Z]{2}\]\s*$/, "")
    .replace(/\s*\([A-Z][A-Z0-9.\-/]{0,6}\)\s*$/, "")
    .replace(/[\s\-–,]*(?:Series [A-Z] |Class [A-Z] )?(?:Common Stock|Common Shares|Ordinary Shares)\s*$/i, "")
    .trim();
  return s || asset;
}
