// Words for the "Washington: lobbying and federal contracts" card (ADR 0020).
// Facts side by side; nothing here says one has to do with another.

import type { Contracts, Lobbying, LobbyingQuarter } from "./api";
import { money } from "./format";

export const quarterLabel = (q: { year: number; quarter: number }): string => `Q${q.quarter} ${q.year}`;

/** A lobbying amount as filed: a missing one is not zero. */
export function lobbyingAmount(v: number | null): string {
  return v === null ? "under $5,000 or none reported" : money(v);
}

/** How a quarter's total was worked out. */
export function basisText(q: LobbyingQuarter): string {
  if (q.basis === "own") return "the company's own expenses, which include what it pays outside firms";
  if (q.basis === "firms") return "the sum of the outside firms' reported income";
  return q.own_reports + q.firm_reports === 0 ? "no report found under this name" : "no amount stated";
}

export interface Bar {
  key: string;
  label: string;
  value: number;
  /** Full sentence, for the hover note and the label of the chart. */
  text: string;
}

export function quarterBars(quarters: LobbyingQuarter[]): Bar[] {
  return quarters.map((q) => ({
    key: `${q.year}-${q.quarter}`,
    label: `Q${q.quarter} ${String(q.year).slice(2)}`,
    value: q.total ?? 0,
    text: `${quarterLabel(q)}: ${q.total === null ? basisText(q) : `${money(q.total)}, ${basisText(q)}`}`,
  }));
}

export const fiscalYearLabel = (y: { fiscal_year: number; unfinished: boolean }): string =>
  `FY${y.fiscal_year}${y.unfinished ? " (unfinished)" : ""}`;

export function fiscalYearBars(years: Contracts["years"]): Bar[] {
  return years.map((y) => ({
    key: String(y.fiscal_year),
    label: `${String(y.fiscal_year).slice(2)}${y.unfinished ? "*" : ""}`,
    value: Math.max(0, y.amount),
    text: `${fiscalYearLabel(y)}: ${money(y.amount)} obligated`,
  }));
}

/** What to say when there is nothing to show, `null` when there is. */
export function lobbyingEmpty(l: Lobbying): string | null {
  if (l.status === "found") return null;
  if (l.status === "not_loaded") {
    return "Lobbying reports are not loaded yet (oe lda-reports).";
  }
  return `No lobbying report found under this name in the periods loaded (${periodsText(l)}). A company filing under another name is missed.`;
}

export function contractsEmpty(c: Contracts): string | null {
  if (c.status === "found") return null;
  if (c.status === "not_loaded") return "Federal contracts are not loaded yet (oe federal-contracts).";
  return "No confirmed contract recipient found under this name. Work under a subsidiary's or another name is missed.";
}

/** `Q3 2026` or `Q1 2025 to Q4 2026 (8 quarters)`. */
export function periodsText(l: Pick<Lobbying, "periods">): string {
  const first = l.periods[0];
  const last = l.periods[l.periods.length - 1];
  if (!first || !last) return "none";
  if (l.periods.length === 1) return quarterLabel(first);
  return `${quarterLabel(first)} to ${quarterLabel(last)}, ${l.periods.length} quarters`;
}
