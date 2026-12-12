import { describe, expect, it } from "vitest";
import type { ForwardStatus, ResearchRow, ResearchSummary, ResearchTarget } from "./api";
import { niceTicks } from "./ResearchCharts";
import {
  candidateRow,
  dayName,
  featureLabel,
  forwardMonths,
  forwardProgress,
  gateChecks,
  headline,
  lessError,
  signedPct,
} from "./researchText";

function row(over: Partial<ResearchRow>): ResearchRow {
  return {
    arm: "r2_filings",
    arm_label: "Round 1 + other SEC filings",
    learner: "lgbm_free",
    learner_label: "LightGBM",
    hypothesis: "H1",
    features: 25,
    vs_base: { skill: 0.0653, low: 0.0214, high: 0.1014 },
    vs_r1: { skill: 0.0157, low: 0.0044, high: 0.0344 },
    roc_auc: 0.77,
    ece: 0.0147,
    ece_low: 0.011,
    ece_high: 0.039,
    cox_intercept: -0.068,
    cox_slope: 0.96,
    positive_years_vs_base: 6,
    positive_years_vs_r1: 6,
    years_required: 5,
    graduates: true,
    ...over,
  };
}

const summary = {
  gates: { min_lift: 0.015, max_ece: 0.02, max_cox_abs_intercept: 0.2 },
} as ResearchSummary;

function target(over: Partial<ResearchTarget>): ResearchTarget {
  return {
    target: "next_buyer",
    question: "q",
    short: "Another insider buys",
    model_id: "insider.next_buyer@1",
    export_rows: 10,
    export_positives: 4,
    scored_rows: 8,
    scored_positives: 3,
    issuers: 2,
    first_year: 2019,
    last_year: 2024,
    decision: "d",
    candidate_arm: "r2_filings",
    drivers_arm: "r2_all",
    drivers: [],
    rows: [row({ arm: "r1_full", hypothesis: "reference", graduates: false }), row({})],
    ...over,
  };
}

describe("research words", () => {
  it("writes skills as signed percentages and plain sentences", () => {
    expect(signedPct(0.1342)).toBe("+13.4%");
    expect(signedPct(-0.004)).toBe("−0.4%");
    expect(signedPct(0.00001)).toBe("0.0%");
    expect(signedPct(null)).toBe("–");
    expect(lessError(0.1342)).toBe("13.4% less prediction error");
    expect(lessError(-0.02)).toBe("2.0% more prediction error");
  });

  it("names features in plain words and falls back to the id", () => {
    expect(featureLabel("prior_90d_other_buyers")).toBe("Other insiders who bought, last 90 days");
    expect(featureLabel("f13_holders_count")).toBe("13F: holders count");
    expect(featureLabel("some_new_input")).toBe("some new input");
  });

  it("reports the gates as written, with the ECE range disclosed but the point gate kept", () => {
    const checks = gateChecks(row({}), summary);
    expect(checks.every((c) => c.ok)).toBe(true);
    const ece = checks.find((c) => c.label.startsWith("Calibration"))!;
    expect(ece.detail).toContain("range reaches 0.039");
    const failing = gateChecks(row({ vs_r1: { skill: 0.0052, low: 0.001, high: 0.01 }, cox_intercept: 0.8 }), summary);
    expect(failing.filter((c) => !c.ok).map((c) => c.label)).toEqual([
      "At least +1.5% better than Round 1",
      "Overall bias small (Cox intercept within ±0.20)",
    ]);
  });

  it("finds the H1 candidate and words the headline", () => {
    expect(candidateRow(target({}))?.arm).toBe("r2_filings");
    expect(headline(target({}))).toContain("other SEC filings passed every registered check");
    expect(candidateRow(target({ candidate_arm: null }))).toBeNull();
    expect(headline(target({ candidate_arm: null }))).toContain("No feature set passed");
  });

  it("lays out the forward window month by month without labels", () => {
    const f = {
      lockbox_start: "2026-11-01",
      lockbox_end: "2027-10-31",
      ready_after: "2027-11-30",
      ledger_date: "2026-12-04",
      by_month: [
        { month: "2026-11", cases: 10, resolved: 4 },
        { month: "2026-12", cases: 3, resolved: 0 },
      ],
    } as ForwardStatus;
    const months = forwardMonths(f);
    expect(months).toHaveLength(12);
    expect(months[0]).toEqual({ month: "2026-11", cases: 10, resolved: 4 });
    expect(months[11]).toEqual({ month: "2027-10", cases: 0, resolved: 0 });
    expect(forwardProgress(f)).toBeCloseTo(33 / 394, 5);
    expect(dayName("2027-11-30")).toBe("30 Nov 2027");
  });

  it("picks round axis ticks", () => {
    expect(niceTicks(0, 0.13, 5)).toEqual([0, 0.05, 0.1]);
    expect(niceTicks(0, 0.1, 4)).toEqual([0, 0.025, 0.05, 0.075, 0.1]);
    expect(niceTicks(-0.01, 0.04, 5)).toEqual([-0.01, 0, 0.01, 0.02, 0.03, 0.04]);
  });
});
