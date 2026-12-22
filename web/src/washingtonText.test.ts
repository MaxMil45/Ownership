import { describe, expect, it } from "vitest";
import type { Contracts, Lobbying, LobbyingQuarter } from "./api";
import { safeUrl } from "./format";
import {
  basisText,
  contractsEmpty,
  fiscalYearBars,
  lobbyingAmount,
  lobbyingEmpty,
  periodsText,
  quarterBars,
} from "./washingtonText";

const quarter = (q: Partial<LobbyingQuarter>): LobbyingQuarter => ({
  year: 2026,
  quarter: 3,
  own: null,
  firms: null,
  total: null,
  basis: "none",
  own_reports: 0,
  firm_reports: 0,
  reports_without_amount: 0,
  ...q,
});

const lobbying = (status: Lobbying["status"], periods: Lobbying["periods"]): Lobbying => ({
  status,
  periods,
  accessed_on: null,
  quarters: [],
  issues: [],
  firms: [],
  latest: [],
  client_names: [],
  reports_total: 0,
  notice: "",
});

describe("Washington card wording", () => {
  it("never reads a missing amount as zero", () => {
    expect(lobbyingAmount(null)).toBe("under $5,000 or none reported");
    expect(lobbyingAmount(0)).toBe("$0");
  });

  it("says how a total was worked out", () => {
    expect(basisText(quarter({ basis: "own" }))).toContain("own expenses");
    expect(basisText(quarter({ basis: "firms" }))).toContain("outside firms");
    expect(basisText(quarter({}))).toBe("no report found under this name");
    expect(basisText(quarter({ firm_reports: 1 }))).toBe("no amount stated");
    expect(quarterBars([quarter({ total: 5_000_000, basis: "own" })])[0]!.text).toContain("Q3 2026: $5.00M");
  });

  it("tells not loaded from none found", () => {
    expect(lobbyingEmpty(lobbying("not_loaded", []))).toContain("not loaded yet");
    const none = lobbyingEmpty(lobbying("none_found", [{ year: 2026, quarter: 3, read_on: "2026-12-21" }]));
    expect(none).toContain("found under this name");
    expect(none).toContain("Q3 2026");
    const c: Contracts = { status: "not_loaded", fetched_on: null, years: [], agencies: [], recipients: [], notice: "" };
    expect(contractsEmpty(c)).toContain("not loaded");
    expect(contractsEmpty({ ...c, status: "none_found" })).toContain("found under this name");
    expect(contractsEmpty({ ...c, status: "found" })).toBeNull();
  });

  it("marks the unfinished fiscal year and draws no negative bar", () => {
    const bars = fiscalYearBars([
      { fiscal_year: 2026, amount: -5, unfinished: false },
      { fiscal_year: 2027, amount: 10, unfinished: true },
    ]);
    expect(bars.map((b) => b.value)).toEqual([0, 10]);
    expect(bars[1]!.label).toBe("27*");
    expect(bars[1]!.text).toContain("unfinished");
  });

  it("counts periods", () => {
    expect(periodsText({ periods: [] })).toBe("none");
    expect(
      periodsText({ periods: [{ year: 2025, quarter: 1, read_on: "" }, { year: 2026, quarter: 3, read_on: "" }] }),
    ).toBe("Q1 2025 to Q3 2026, 2 quarters");
  });

  it("links only to the two new hosts exactly", () => {
    expect(safeUrl("https://lda.gov/filings/public/filing/x/print/")).not.toBeNull();
    expect(safeUrl("https://www.usaspending.gov/recipient/a-P/latest")).not.toBeNull();
    for (const bad of [
      "http://lda.gov/",
      "https://lda.gov.example.org/",
      "https://evil-lda.gov/",
      "https://usaspending.gov/",
      "https://api.usaspending.gov/",
    ]) {
      expect(safeUrl(bad)).toBeNull();
    }
  });
});
