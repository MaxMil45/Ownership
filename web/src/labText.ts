// Plain words for the personal Strategy Lab (ADR 0018). Pure, so it is tested.

import type { LabInterval, LabResult } from "./api";

/** `0.153` -> `+15.3%`; anything missing or not finite -> `–`. */
export function signedPercent(v: number | null | undefined, digits = 1): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return "–";
  const t = (v * 100).toFixed(digits);
  if (Number(t) === 0) return `${(0).toFixed(digits)}%`;
  return `${v > 0 ? "+" : ""}${t}%`;
}

export const TIER_WORDS: Record<string, string> = {
  T0: "Written down, not tested",
  T1: "Tested on the past only",
  T2: "Passed its one test on held-back years",
  T3: "Passed twelve months of paper trading",
  retired: "Failed a test or retired",
};

export const TIER_NOTES: Record<string, string> = {
  T0: "No backtest yet.",
  T1: "Looks only at years it was built on. Many ideas look good there by luck.",
  T2: "Judged once on years it never saw, against random same-size companies.",
  T3: "Picks were written down before the prices existed and held up for a year.",
  retired: "Do not rely on it.",
};

export function tierWords(tier: string): string {
  return TIER_WORDS[tier] ?? tier;
}

/** Does the interval leave out zero? A range that spans zero is not an edge. */
export function intervalVerdict(i: LabInterval | null | undefined): "above" | "below" | "spans" | "none" {
  if (!i || i.lo === null || i.hi === null || !Number.isFinite(i.lo) || !Number.isFinite(i.hi)) return "none";
  if (i.lo > 0) return "above";
  if (i.hi < 0) return "below";
  return "spans";
}

export function intervalText(i: LabInterval | null | undefined): string {
  if (!i || i.mean === null) return "–";
  return `${signedPercent(i.mean)} a year (range ${signedPercent(i.lo)} to ${signedPercent(i.hi)})`;
}

/** One sentence on what a backtest says, facts only. */
export function resultSentence(r: LabResult): string {
  const spy = signedPercent(r.spy.ann_return);
  const strat = signedPercent(r.headline.ann_return);
  const verdict = intervalVerdict(r.excess_placebo);
  const tail =
    verdict === "above"
      ? "Its range against random same-size companies stays above zero."
      : verdict === "below"
        ? "Its range against random same-size companies stays below zero."
        : verdict === "spans"
          ? "Its range against random same-size companies includes zero, so luck explains it as well as skill."
          : "There is no range against random companies.";
  return `${strat} a year against ${spy} for the S&P 500 over ${r.window.start} to ${r.window.end}. ${tail}`;
}

/** The lab's rank order of flags: serious first. */
export function flagOrder(sev: string): number {
  return sev === "serious" ? 0 : sev === "warn" ? 1 : 2;
}

/** A pick's receipt is a filing page only when it is an accession number. */
export function receiptAccession(receipt: string): string | null {
  return /^\d{10}-\d{2}-\d{6}$/.test(receipt) ? receipt : null;
}

/** Indexes to draw from `n` points: about `max` of them, always the first and last. */
export function thin(n: number, max: number): number[] {
  if (n <= 0) return [];
  if (n <= max) return Array.from({ length: n }, (_, i) => i);
  const step = (n - 1) / (max - 1);
  const out: number[] = [];
  for (let k = 0; k < max; k++) out.push(Math.round(k * step));
  return [...new Set(out)];
}

/** The value at `i`, or the nearest earlier finite one. */
export function growthAt(arr: (number | null)[], i: number): number | null {
  for (let k = Math.min(i, arr.length - 1); k >= 0; k--) {
    const v = arr[k];
    if (v !== null && v !== undefined && Number.isFinite(v)) return v;
  }
  return null;
}

/** What testing says about a pick's strategy, in a few words, and its tone. */
export function evidenceBadge(lo: number | null, hi: number | null): { text: string; tone: "good" | "weak" | "none" } {
  if (lo === null || hi === null || !Number.isFinite(lo) || !Number.isFinite(hi)) return { text: "Not tested", tone: "none" };
  if (lo > 0) return { text: "Beat random companies in testing", tone: "good" };
  if (hi < 0) return { text: "Did worse than random companies", tone: "none" };
  return { text: "No edge shown in testing", tone: "weak" };
}

const FAMILY_WORDS: Record<string, string> = {
  "insider.cluster_buy": "several insiders bought the company's shares on the open market within a short time",
  "insider.buy": "an insider bought the company's shares on the open market",
  "insider.sale": "an insider sold the company's shares",
  "insider.planned_sale": "an insider filed notice of a planned sale",
  "insider.plan_terminated": "an insider ended a pre-arranged trading plan",
  "activist.new_13d": "an investor reported owning over 5% and said it may push for change",
  "activist.passive_to_active": "an investor that held a stake passively said it may now push for change",
  "activist.proxy_contest": "a shareholder fight over the company's board was filed",
  "fund.new_position": "a large fund opened a new holding",
  "official.buy": "a member of Congress reported buying the shares",
  "official.sale": "a member of Congress reported selling the shares",
};

/** One plain sentence for why a strategy's rule picked a company. Unknown families fall back to a generic line. */
export function whyPicked(family: string, knownOn: string): string {
  const what = FAMILY_WORDS[family];
  return what
    ? `Picked because ${what}; the filing became public on ${knownOn}.`
    : `Picked by this strategy's rule on a filing made public on ${knownOn}.`;
}
