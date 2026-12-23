// Words for the company page's context cards (industry, financials, status,
// 8-K timeline, company-level lists). Pure, so the wording is tested.
import type { CompanyContextResponse, FinItem, StatusBadge } from "./api";
import { count, money } from "./format";

type Filing8k = CompanyContextResponse["eight_k"]["filings"][number];

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/** `2026-11` -> `November 2026`. */
export function monthTitle(month: string): string {
  const [y, m] = month.split("-");
  const name = MONTHS[Number(m) - 1];
  return name && y ? `${name} ${y}` : month;
}

/** 8-K filings (newest first) grouped by month, keeping their order. */
export function groupByMonth(filings: Filing8k[]): { month: string; filings: Filing8k[] }[] {
  const out: { month: string; filings: Filing8k[] }[] = [];
  for (const f of filings) {
    const month = f.known_on.slice(0, 7);
    const last = out[out.length - 1];
    if (last && last.month === month) last.filings.push(f);
    else out.push({ month, filings: [f] });
  }
  return out;
}

/** How long a figure's period was, in words: "full year to 2025-12-31". */
export function periodText(i: FinItem): string {
  if (i.kind === "year") return `full year to ${i.period_end}`;
  if (i.kind === "quarter") return `quarter to ${i.period_end}`;
  return `as of ${i.period_end}`;
}

/** `$404.55B`, with a plain minus sign for a loss. */
export function finValue(i: FinItem): string {
  return money(i.value);
}

/** The header badge: what was filed and when, never a verdict. */
export function badgeText(b: StatusBadge): string {
  if (b.kind === "bankruptcy") return `Reported bankruptcy ${b.known_on}`;
  if (b.kind === "deregistration") return `Filed Form 15 on ${b.known_on} (ended SEC reporting)`;
  return `Filed Form 25 on ${b.known_on} (delisting)`;
}

/** The peers' ranking, in words. */
export function peersNote(p: CompanyContextResponse["peers"]): string {
  if (p.items.length === 0) return "No other company with this industry code is in the database.";
  const shown = `${p.items.length} of ${count(p.total)} other ${p.total === 1 ? "company" : "companies"} with the same industry code`;
  if (p.basis === "managers") return `${shown}, those held by the most 13F funds first (quarter ending ${p.period}).`;
  if (p.basis === "shares") return `${shown}, those with the most shares outstanding first (no fund holdings known).`;
  return `${shown}.`;
}

/** One line per Form 144: who planned to sell what. */
export function plannedSaleLine(n: CompanyContextResponse["form144"]["notices"][number]): string {
  const classes = n.classes.map((c) => (c.units !== null ? `${count(c.units)} ${c.class_title}` : c.class_title));
  const known = n.classes.map((c) => c.market_value).filter((v): v is number => v !== null);
  const value = known.length > 0 ? `, worth about ${money(known.reduce((a, b) => a + b, 0))}` : "";
  return `${classes.join(" and ") || "shares"}${value}`;
}

/** What a trading-plan row says happened. A termination date after the filing is the plan's planned end. */
export function planText(p: CompanyContextResponse["plans"]["rows"][number]): string {
  const kind = p.rule_10b5_1 ? "Rule 10b5-1 plan" : "trading arrangement";
  const parts: string[] = [];
  if (p.adopted) parts.push(`adopted a ${kind}${p.adoption_date ? ` on ${p.adoption_date}` : ""}`);
  if (p.terminated) {
    const planned = p.termination_date !== null && p.termination_date > p.filed_on;
    parts.push(
      planned ? `set the plan to end on ${p.termination_date}` : `ended a ${kind}${p.termination_date ? ` on ${p.termination_date}` : ""}`,
    );
  }
  return parts.length > 0 ? parts.join(" and ") : `named a ${kind}`;
}

/** The newest 8-K item numbers as a short label list: "2.02 · 9.01". */
export function itemNumbers(f: Filing8k): string {
  return f.items.map((i) => i.item).join(" · ");
}

/** The items worth reading: "exhibits attached" (9.01) is dropped when the report ticks anything else. */
export function mainItems(f: Filing8k): Filing8k["items"] {
  const main = f.items.filter((i) => i.item !== "9.01");
  return main.length > 0 ? main : f.items;
}

/** The kinds of filing a company has none of, in words. */
export function nothingOnFile(ctx: Pick<CompanyContextResponse, "contests" | "form144" | "plans">): string[] {
  const out: string[] = [];
  if (ctx.form144.notices.length === 0) out.push("planned sales (Form 144)");
  if (ctx.plans.rows.length === 0) out.push("trading plans (Rule 10b5-1)");
  if (ctx.contests.filings.length === 0) out.push("proxy fights");
  return out;
}
