import type { AsOfResponse, AsOfRow } from "./api";

/** Form 4 transaction codes, as the SEC's instructions name them. */
const CODES: Record<string, string> = {
  P: "bought on the market",
  S: "sold on the market",
  A: "grant or award",
  D: "returned to the company",
  F: "shares withheld for tax or price",
  M: "option exercise",
  X: "option exercise (in the money)",
  O: "option exercise (out of the money)",
  C: "conversion",
  G: "gift",
  J: "other",
  I: "discretionary trade",
  W: "inherited",
  Z: "trust deposit or withdrawal",
  K: "swap",
  L: "small acquisition",
  E: "short derivative expired",
  H: "long derivative expired",
  U: "tender of shares",
  V: "reported early",
};

export function codeLabel(code: string): string {
  return CODES[code] ? `${code} (${CODES[code]})` : code;
}

const FIELDS: Record<string, string> = {
  transaction_date: "trade date",
  code: "kind of trade",
  shares: "shares",
  price: "price",
  acquired_disposed: "acquired or disposed",
  shares_after: "holding after",
  direct_indirect: "direct or indirect",
  derivative: "share or option",
};

export function fieldLabel(field: string): string {
  return FIELDS[field] ?? field;
}

function num(v: number | null): string {
  if (v === null) return "–";
  return v.toLocaleString("en-US", { maximumFractionDigits: 4 });
}

/** One field of a row as text. */
export function fieldValue(r: AsOfRow, field: string): string {
  switch (field) {
    case "transaction_date":
      return r.transaction_date;
    case "code":
      return codeLabel(r.code);
    case "shares":
      return num(r.shares);
    case "price":
      return r.price === null ? "–" : `$${r.price.toLocaleString("en-US", { maximumFractionDigits: 4 })}`;
    case "acquired_disposed":
      return r.acquired_disposed === "A" ? "acquired" : r.acquired_disposed === "D" ? "disposed" : "–";
    case "shares_after":
      return num(r.shares_after);
    case "direct_indirect":
      return r.direct_indirect === "D" ? "direct" : r.direct_indirect === "I" ? "indirect" : "–";
    case "derivative":
      return r.derivative ? "option or other derivative" : "shares";
    default:
      return "";
  }
}

/** "shares 5,503 → 4,815" for each changed field. */
export function changeLines(before: AsOfRow, after: AsOfRow, changed: string[]): string[] {
  return changed.map((f) => `${fieldLabel(f)}: ${fieldValue(before, f)} → ${fieldValue(after, f)}`);
}

function dayNumber(day: string): number {
  return Math.round(Date.parse(`${day.slice(0, 10)}T00:00:00Z`) / 86_400_000);
}

/** Whole days from `from` to `to` (both `YYYY-MM-DD…`). */
export function daysBetween(from: string, to: string): number {
  return dayNumber(to) - dayNumber(from);
}

/** How long after the trade, and after the chosen day, a late row became public. */
export function lateText(r: AsOfRow, asOf: string): string {
  const afterTrade = daysBetween(r.transaction_date, r.receipt.known_on);
  const afterDay = daysBetween(asOf, r.receipt.known_on);
  const d = (n: number) => (n === 1 ? "1 day" : `${n} days`);
  return `public ${r.receipt.known_on}: ${d(afterTrade)} after the trade, ${d(afterDay)} after the day you chose`;
}

export function ownerText(owner_name: string | null, owner_cik: number): string {
  return owner_name ?? `CIK ${owner_cik}`;
}

/** The answer in one or two sentences. */
export function summary(v: AsOfResponse): string {
  const n = (k: number, one: string, many: string) => `${k.toLocaleString("en-US")} ${k === 1 ? one : many}`;
  const then = `By the end of ${v.as_of} (US Eastern), the loaded filings show ${n(v.then_total, "insider filing row", "insider filing rows")} public in the one-year window.`;
  const parts: string[] = [];
  if (v.late_total > 0) parts.push(`${n(v.late_total, "row", "rows")} dated on or before that day ${v.late_total === 1 ? "was" : "were"} filed after it`);
  if (v.corrections_total > 0)
    parts.push(
      `${n(v.corrections_total, "row", "rows")} public then ${v.corrections_total === 1 ? "was" : "were"} changed by a later amendment`,
    );
  if (v.holdings_total > 0)
    parts.push(`${n(v.holdings_total, "insider holding", "insider holdings")} on that day read differently today`);
  if (v.held_back_total > 0)
    parts.push(`${n(v.held_back_total, "amendment was", "amendments were")} filed later but not applied`);
  if (parts.length === 0)
    return `${then} ${v.then_total ? "No later changes found in the loaded filings." : "Check the dates covered by your download."}`;
  return `${then} ${parts.join(". ")}.`;
}
