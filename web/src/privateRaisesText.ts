// Plain-language helpers for the Form D (private offering) sections. Facts as
// filed, never why; the SEC data set is not guaranteed accurate.

import type { PrivateOffering } from "./api";
import { count, money } from "./format";

/** A Form D exemption code as the filing wrote it, in words. `null`: not worth showing alone. */
export function exemptionLabel(code: string): string | null {
  const c = code.trim().toUpperCase();
  if (c === "06B") return "Rule 506(b)";
  if (c === "06C") return "Rule 506(c)";
  if (c === "06") return "Rule 506";
  if (c === "05") return "Rule 505";
  if (c === "4A5") return "Section 4(a)(5)";
  if (c === "04" || c.startsWith("04.")) return "Rule 504";
  if (c === "3C") return null; // the general box; the specific 3C.n code follows it
  const m = /^3C\.(\d+)$/.exec(c);
  if (m) return `Investment Company Act 3(c)(${m[1]})`;
  return code.trim() === "" ? null : `code ${code.trim()}`;
}

/** The exemptions an offering claimed, without repeats: `Rule 506(b), Investment Company Act 3(c)(7)`. */
export function exemptionsText(codes: string[]): string {
  const seen: string[] = [];
  for (const code of codes) {
    const l = exemptionLabel(code);
    if (l !== null && !seen.includes(l)) seen.push(l);
  }
  return seen.length > 0 ? seen.join(", ") : "not stated";
}

/** `$5.00M`, `indefinite` or `not stated`. */
export function offeredText(o: Pick<PrivateOffering, "total_offering" | "total_offering_indefinite">): string {
  if (o.total_offering_indefinite) return "indefinite";
  return o.total_offering === null ? "not stated" : money(o.total_offering);
}

/** `$1.00M of $5.00M`, `$1.00M` or `nothing reported sold`. */
export function soldText(o: Pick<PrivateOffering, "amount_sold" | "total_offering" | "total_offering_indefinite">): string {
  if (o.amount_sold === null) return "not stated";
  if (o.amount_sold === 0) return "nothing reported sold";
  if (o.total_offering_indefinite || o.total_offering === null || o.total_offering <= 0) return money(o.amount_sold);
  return `${money(o.amount_sold)} of ${money(o.total_offering)}`;
}

/** `Executive Officer, Director` -> `officer, director`; the filing's words, lower-cased. */
export function relationshipText(rel: string[]): string {
  return rel.map((r) => r.replace(/^Executive Officer$/i, "executive officer").toLowerCase()).join(", ");
}

/** The year bars: the amount sold per year of an offering's first Form D. */
export function yearBars(
  years: { year: number; offerings: number; amount_sold: number }[],
): { year: number; offerings: number; v: number }[] {
  return [...years].sort((a, b) => a.year - b.year).map((y) => ({ year: y.year, offerings: y.offerings, v: y.amount_sold }));
}

/** One line over the section: how many, the biggest year. */
export function raisesSummary(total: number, years: { year: number; offerings: number; amount_sold: number }[]): string {
  if (total === 0) return "No Form D filed by this company.";
  const best = [...years].sort((a, b) => b.amount_sold - a.amount_sold)[0];
  const first = years.length > 0 ? Math.min(...years.map((y) => y.year)) : null;
  const sold = years.reduce((a, y) => a + y.amount_sold, 0);
  const from = first !== null ? ` since ${first}` : "";
  const peak = best && best.amount_sold > 0 ? ` The most was reported sold in ${best.year} (${money(best.amount_sold)}).` : "";
  return `${count(total)} private offering${total === 1 ? "" : "s"}${from}, ${money(sold)} reported sold in all.${peak}`;
}
