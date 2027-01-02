// Plain readings of 13F holdings: what changed since the previous quarter.
// Facts from the filings only; a 13F says what a manager held at a quarter
// end, not when or why they traded.

import type { FundPosition, HolderViewResponse } from "./api";
import { count } from "./format";

export function usableShareCount(n: number | null | undefined): n is number {
  return n != null && Number.isFinite(n) && n > 0;
}

export function historyCoverage<T extends { period: string; holders: number; outstanding: number | null }>(history: T[],
  period: string, managers: number) {
  const past = history.filter(p => p.period <= period);
  const shown = past.filter(p => p.holders * 4 >= managers);
  return {
    shown,
    sparse: past.length - shown.length,
    missing: shown.filter(p => !usableShareCount(p.outstanding)).map(p => p.period),
  };
}

export const missingShareCount =
  "Ownership percentage unavailable. The loaded filings provide no usable total shares outstanding for this comparison. This does not mean zero ownership.";

type InsiderCoverage = Pick<NonNullable<HolderViewResponse["holders"]>,
  "insider_filings" | "insider_latest_filed_on" | "insider_details_missing"
  | "insider_amendments_held_back" | "insider_amendments_ambiguous" | "insider_amendments_unlinked">;

export function insiderCoverage(d: InsiderCoverage): string {
  const {
    insider_filings: total,
    insider_latest_filed_on: latest,
    insider_details_missing: missing,
    insider_amendments_held_back: heldBack,
    insider_amendments_ambiguous: ambiguous,
    insider_amendments_unlinked: unlinked,
  } = d;
  if (total === 0) {
    return "No SEC Form 3, 4 or 5 filings from the last three years are loaded for this company, so insider ownership is unknown.";
  }
  const filings = `SEC Form 3, 4 and 5 ${total === 1 ? "filing" : "filings"}`;
  const from = total == null ? filings : `${count(total)} ${filings}`;
  const date = latest ? ` (newest ${latest})` : "";
  const gaps = missing == null ? "How many are missing details is not known."
    : missing === 0 ? "None are missing details."
    : missing === 1 ? "1 is missing details, so the insider list may be incomplete."
    : `${count(missing)} are missing details, so the insider list may be incomplete.`;
  const excludedParts: string[] = [];
  if (heldBack != null && heldBack > 0) {
    excludedParts.push(`${count(heldBack)} held back (did not restate the original report)`);
  }
  if (ambiguous != null && ambiguous > 0) {
    excludedParts.push(`${count(ambiguous)} ambiguous (could amend more than one report)`);
  }
  if (unlinked != null && unlinked > 0) {
    excludedParts.push(`${count(unlinked)} waiting for ${unlinked === 1 ? "its" : "their"} original report`);
  }
  const excludedTotal = (heldBack ?? 0) + (ambiguous ?? 0) + (unlinked ?? 0);
  const excluded = excludedParts.length === 0 ? ""
    : ` ${count(excludedTotal)} ${excludedTotal === 1 ? "amendment was" : "amendments were"} excluded from holdings: ${excludedParts.join("; ")}.`;
  return `The insider count comes from ${from} made public in the last three years${date}. ${gaps}${excluded} Filings not loaded here are not counted.`;
}

export type Change =
  | { kind: "new" }
  | { kind: "sold" }
  | { kind: "added"; pct: number }
  | { kind: "cut"; pct: number }
  | { kind: "same" }
  | { kind: "unknown" };

/** How a holding changed from `prev` (null: not held then) to `now` shares. */
export function change(now: number, prev: number | null, hadPrev: boolean): Change {
  if (!hadPrev) return { kind: "unknown" };
  if (prev === null || prev === 0) return now > 0 ? { kind: "new" } : { kind: "same" };
  if (now === 0) return { kind: "sold" };
  const pct = ((now - prev) / prev) * 100;
  if (Math.abs(pct) < 0.5) return { kind: "same" };
  return pct > 0 ? { kind: "added", pct } : { kind: "cut", pct };
}

export function changeText(c: Change): string {
  switch (c.kind) {
    case "new":
      return "New";
    case "sold":
      return "Sold out";
    case "added":
      return `+${c.pct >= 1000 ? Math.round(c.pct).toLocaleString("en-US") : c.pct.toFixed(c.pct < 10 ? 1 : 0)}%`;
    case "cut":
      return `${c.pct.toFixed(c.pct > -10 ? 1 : 0)}%`;
    case "same":
      return "No change";
    default:
      return "";
  }
}

export interface Move {
  row: FundPosition;
  /** Dollars bought (positive) or sold (negative), at this quarter's price. */
  dollars: number;
  change: Change;
}

/**
 * The fund's largest buys and sales since its previous quarter, valued at
 * this quarter's price (shares changed × value per share): the shares are
 * what the filings state; the price is an estimate. Options left out.
 */
export function biggestMoves(rows: FundPosition[], hadPrev: boolean, n = 8): { buys: Move[]; sells: Move[] } {
  if (!hadPrev) return { buys: [], sells: [] };
  const moves: Move[] = [];
  for (const r of rows) {
    if (r.put_call || r.share_type !== "SH") continue;
    const prev = r.prev_shares ?? 0;
    const delta = r.shares - prev;
    if (delta === 0) continue;
    // Sold out: no price this quarter, use last quarter's.
    const price =
      r.shares > 0 ? r.value_usd / r.shares : prev > 0 && r.prev_value_usd !== null ? r.prev_value_usd / prev : 0;
    moves.push({ row: r, dollars: delta * price, change: change(r.shares, r.prev_shares, hadPrev) });
  }
  const buys = moves.filter((m) => m.dollars > 0).sort((a, b) => b.dollars - a.dollars);
  const sells = moves.filter((m) => m.dollars < 0).sort((a, b) => a.dollars - b.dollars);
  return { buys: buys.slice(0, n), sells: sells.slice(0, n) };
}

/** `2026-06-30` -> `Q2 2026`. */
export function quarterName(period: string): string {
  const [y, m] = period.split("-");
  const q = Math.ceil(Number(m) / 3);
  return Number.isFinite(q) && q >= 1 && q <= 4 ? `Q${q} ${y}` : period;
}

/** What a holder source is called, in a few words. */
export function sourceLabel(kind: string): string {
  switch (kind) {
    case "13f":
      return "13F report";
    case "13g":
      return "13G (passive stake)";
    case "13d":
      return "13D (stake that may seek change)";
    case "form4":
      return "Form 3/4/5 (insider)";
    default:
      return kind;
  }
}

/** What the date of a source means. */
export function dateLabel(kind: string): string {
  switch (kind) {
    case "13f":
      return "at quarter end";
    case "form4":
      return "as of";
    default:
      return "as of";
  }
}

/** Whole years from `from` to `to` (`YYYY-MM-DD`), rounded down. */
export function yearsBetween(from: string, to: string): number {
  const a = new Date(`${from}T00:00:00Z`).getTime();
  const b = new Date(`${to}T00:00:00Z`).getTime();
  return Math.max(0, Math.floor((b - a) / (365.25 * 86_400_000)));
}

/** `7.83` -> `7.8%`, `0.042` -> `0.04%`, `112.4` -> `112%`. */
export function pct(p: number): string {
  if (p >= 100) return `${Math.round(p)}%`;
  if (p >= 1) return `${p.toFixed(1)}%`;
  if (p >= 0.01) return `${p.toFixed(2)}%`;
  return "under 0.01%";
}

/** The share of the company the largest `n` holders have together. */
export function topShare(rows: { shares: number }[], outstanding: number, n = 10): number | null {
  if (!(outstanding > 0) || rows.length === 0) return null;
  return (rows.slice(0, n).reduce((a, r) => a + r.shares, 0) / outstanding) * 100;
}

/** Who a part of a combination report is for: one manager, or the several that share the account. */
export function partLabel(p: { managers: string; who: { number: number; name: string }[] }): string {
  const numbers = p.managers.split(",").filter((n) => n !== "");
  const names = numbers.map((n) => p.who.find((w) => String(w.number) === n)?.name ?? `manager no. ${n} (not named in the filing)`);
  if (names.length === 0) return p.managers || "not named";
  return names.length === 1 ? (names[0] as string) : `Shared by ${names.join(", ")}`;
}

export interface FamilyLine {
  label: string;
  value: number;
  /** Of the whole report (or the company's part of it), 0-100. */
  pct: number;
  /** Several managers share these lines. */
  shared: boolean;
  /** The filer itself. */
  own: boolean;
}

/** Own lines first, then each part largest first; shares of the total. */
export function familyLines(f: {
  total_value_usd: number;
  own_value_usd: number;
  parts: { managers: string; who: { number: number; name: string }[]; value_usd: number }[];
}): FamilyLine[] {
  const total = f.total_value_usd > 0 ? f.total_value_usd : 1;
  const lines: FamilyLine[] = [];
  if (f.own_value_usd > 0) {
    lines.push({ label: "Filed under their own name", value: f.own_value_usd, pct: (f.own_value_usd / total) * 100, shared: false, own: true });
  }
  for (const p of [...f.parts].sort((a, b) => b.value_usd - a.value_usd)) {
    lines.push({ label: partLabel(p), value: p.value_usd, pct: (p.value_usd / total) * 100, shared: p.managers.includes(","), own: false });
  }
  return lines;
}
