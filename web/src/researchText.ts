// Plain-language helpers for the Research page. Pure functions, tested in
// researchText.test.ts. Words describe how well past filings predicted later
// filings: never returns, prices or advice.

import type { ForwardStatus, ResearchRow, ResearchSummary, ResearchTarget } from "./api";

/** `0.1342` -> `+13.4%`; `-0.004` -> `−0.4%`. */
export function signedPct(v: number | null | undefined, digits = 1): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return "–";
  const t = (Math.abs(v) * 100).toFixed(digits);
  if (Number(t) === 0) return `${(0).toFixed(digits)}%`;
  return `${v > 0 ? "+" : "−"}${t}%`;
}

/** Log-loss skill in words: `0.134` -> `13.4% less prediction error`. */
export function lessError(v: number | null | undefined, digits = 1): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return "no figure";
  const t = (Math.abs(v) * 100).toFixed(digits);
  if (Number(t) === 0) return "no change in prediction error";
  return v > 0 ? `${t}% less prediction error` : `${t}% more prediction error`;
}

/** `[0.0389, 0.0749]` -> `+3.9% to +7.5%`. */
export function rangeText(low: number | null | undefined, high: number | null | undefined, digits = 1): string {
  if (low === null || low === undefined || high === null || high === undefined) return "too few to say";
  return `${signedPct(low, digits)} to ${signedPct(high, digits)}`;
}

/** Plain names of the model inputs (feature ids from the exports). */
export const FEATURE_LABELS: Record<string, string> = {
  prior_90d_other_buyers: "Other insiders who bought, last 90 days",
  same_day_other_buyers: "Other insiders buying the same day",
  prior_365d_other_buyers: "Other insiders who bought, last year",
  month_sin: "Time of year",
  month_cos: "Time of year (2)",
  is_ceo_or_cfo: "Buyer is the CEO or CFO",
  is_director: "Is a director",
  is_ten_pct: "Owns 10% or more",
  log1p_dollar_value: "Size of the purchase",
  bounded_stake_change: "Change in the buyer's stake",
  filing_delay_days: "Days between trade and filing",
  routine_opportunistic: "Not a routine trader",
  routine_regular: "Routine trader",
  is_10b5_1: "Under a 10b5-1 plan",
  net_insider_flow_180d: "Net insider buying, 180 days",
  eight_k_90d_log: "8-K filings, last 90 days",
  item_202_earnings_30d: "Earnings 8-K in the last 30 days",
  item_502_leadership_180d: "Leadership-change 8-Ks, 180 days",
  item_101_203_302_180d_log: "Deals, debt and share-sale 8-Ks",
  late_notices_365d_log: "Late-filing notices, last year",
  proxy_contest_365d: "Proxy fight in the last year",
  issuer_unique_insiders_365d_log: "Insiders filing at the company",
  issuer_sells_90d_log: "Insider selling days, 90 days",
  buyer_prior_buys_365d_log: "Buyer's own past buys",
  buyer_prior_sells_365d_log: "Buyer's own past sales",
  seller_prior_logit: "Seller's past follow-through",
  seller_prior_notices_log: "Seller's past notices",
  seller_form4_rows_365d_log: "Seller's Form 4 activity",
  log_notice_value: "Size of the planned sale",
  log_pct_outstanding: "Share of the company to be sold",
  is_officer: "Is an officer",
  has_plan: "Has a trading plan",
  plan_age_log: "Age of the trading plan",
  sale_lag_days: "Days until the planned sale",
  issuer_form144_90d_log: "Other sale notices at the company",
  item408_adopted_365d: "Trading plans adopted, last year",
  item408_terminated_365d: "Trading plans ended, last year",
  roa: "Return on assets (XBRL)",
  log_assets: "Company size: total assets (XBRL)",
  leverage: "Debt load (XBRL)",
  cash_to_assets: "Cash as a share of assets (XBRL)",
  insider_sell_val_180d_log: "Insider selling, dollars, 180 days",
  insider_buy_val_180d_log: "Insider buying, dollars, 180 days",
  insider_sellers_180d: "Insiders who sold, 180 days",
  insider_filings_365d: "Insider filings, last year",
  new_insiders_180d: "New insiders, 180 days",
  prior_listing_notice_3y: "Earlier listing-standards notice, 3 years",
  f13_holders_log: "Funds holding it (13F)",
};

/** A readable name for a feature id: the label, or the id with spaces. */
export function featureLabel(id: string): string {
  if (FEATURE_LABELS[id]) return FEATURE_LABELS[id]!;
  if (id.startsWith("f13_")) return `13F: ${id.slice(4).replace(/_/g, " ")}`;
  if (id.startsWith("fin_")) return `Financials: ${id.slice(4).replace(/_/g, " ")}`;
  return id.replace(/_/g, " ");
}

/** Feature-set rows (one learner, LightGBM) in their registered order. */
export function armRows(t: ResearchTarget): ResearchRow[] {
  return t.rows.filter((r) => r.learner === "lgbm_free");
}

/** Learner rows on the all-inputs arm (comparison family H2, plus LightGBM on it for reference). */
export function learnerRows(t: ResearchTarget): ResearchRow[] {
  return t.rows.filter((r) => r.arm === "r2_all");
}

/** The H1 candidate row, if one cleared every registered gate. */
export function candidateRow(t: ResearchTarget): ResearchRow | null {
  if (!t.candidate_arm) return null;
  return t.rows.find((r) => r.arm === t.candidate_arm && r.learner === "lgbm_free") ?? null;
}

/** The row the details show: the candidate, else the Round 2 filings row, else Round 1. */
export function focusRow(t: ResearchTarget): ResearchRow | null {
  return (
    candidateRow(t) ??
    t.rows.find((r) => r.arm === "r2_filings" && r.learner === "lgbm_free") ??
    t.rows.find((r) => r.arm === "r1_full" && r.learner === "lgbm_free") ??
    null
  );
}

export interface GateCheck {
  label: string;
  ok: boolean;
  detail: string;
}

/** The registered adoption gates for one row, as written in the spec. */
export function gateChecks(r: ResearchRow, s: ResearchSummary): GateCheck[] {
  const g = s.gates;
  const lift = r.vs_r1?.skill ?? null;
  const liftLow = r.vs_r1?.low ?? null;
  const out: GateCheck[] = [
    {
      label: `At least ${signedPct(g.min_lift)} better than Round 1`,
      ok: lift !== null && lift >= g.min_lift,
      detail: signedPct(lift, 2),
    },
    {
      label: "Range of that gain stays above zero",
      ok: liftLow !== null && liftLow > 0,
      detail: rangeText(r.vs_r1?.low, r.vs_r1?.high, 2),
    },
    {
      label: "Better than Round 1 in enough years",
      ok: (r.positive_years_vs_r1 ?? 0) >= (r.years_required ?? Infinity),
      detail: `${r.positive_years_vs_r1 ?? 0} years, ${r.years_required ?? "?"} needed`,
    },
    {
      label: `Calibration error (ECE) at most ${g.max_ece.toFixed(2)}`,
      ok: r.ece !== null && r.ece <= g.max_ece,
      detail:
        r.ece === null
          ? "–"
          : `${r.ece.toFixed(4)}` +
            (r.ece_high !== null && r.ece_high > g.max_ece
              ? ` (its 95% range reaches ${r.ece_high.toFixed(3)})`
              : ""),
    },
    {
      label: `Overall bias small (Cox intercept within ±${g.max_cox_abs_intercept.toFixed(2)})`,
      ok: r.cox_intercept !== null && Math.abs(r.cox_intercept) <= g.max_cox_abs_intercept,
      detail: r.cox_intercept === null ? "–" : (r.cox_intercept >= 0 ? "+" : "") + r.cox_intercept.toFixed(3),
    },
  ];
  return out;
}

const MS_DAY = 86_400_000;

/** Whole days from `a` to `b` (`YYYY-MM-DD`). */
export function daysBetween(a: string, b: string): number {
  return Math.round((Date.parse(`${b}T00:00:00Z`) - Date.parse(`${a}T00:00:00Z`)) / MS_DAY);
}

/** How far the forward window has come at the ledger date: 0..1 of the way to `ready_after`. */
export function forwardProgress(f: ForwardStatus): number {
  const total = daysBetween(f.lockbox_start, f.ready_after);
  const done = daysBetween(f.lockbox_start, f.ledger_date);
  if (total <= 0) return 1;
  return Math.min(1, Math.max(0, done / total));
}

/** Every month of the forward window, with zero for months not reached yet. */
export function forwardMonths(f: ForwardStatus): { month: string; cases: number; resolved: number }[] {
  const by = new Map(f.by_month.map((m) => [m.month, m]));
  const out: { month: string; cases: number; resolved: number }[] = [];
  let [y, m] = f.lockbox_start.slice(0, 7).split("-").map(Number) as [number, number];
  const end = f.lockbox_end.slice(0, 7);
  for (let guard = 0; guard < 36; guard++) {
    const key = `${y}-${String(m).padStart(2, "0")}`;
    if (key > end) break;
    const row = by.get(key);
    out.push({ month: key, cases: row?.cases ?? 0, resolved: row?.resolved ?? 0 });
    m += 1;
    if (m > 12) {
      m = 1;
      y += 1;
    }
  }
  return out;
}

/** `2027-11-30` -> `30 Nov 2027`. */
export function dayName(day: string): string {
  const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
  const [y, m, d] = day.split("-").map(Number) as [number, number, number];
  return `${d} ${MONTHS[m - 1] ?? m} ${y}`;
}

/** One headline sentence per question. */
export function headline(t: ResearchTarget): string {
  const c = candidateRow(t);
  if (c) {
    return `Adding ${c.arm_label.replace(/^Round 1 \+ /, "")} passed every registered check: ${lessError(c.vs_base?.skill)} than the simple baseline.`;
  }
  const f = focusRow(t);
  return `No feature set passed every registered check${f ? ` (best tried: ${lessError(f.vs_base?.skill)} than the baseline)` : ""}.`;
}
