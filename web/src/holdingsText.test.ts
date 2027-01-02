import { describe, expect, it } from "vitest";
import type { FundPosition } from "./api";
import { compact } from "./format";
import { biggestMoves, change, changeText, dateLabel, familyLines, insiderCoverage, partLabel, pct, historyCoverage, usableShareCount, quarterName, sourceLabel, topShare, yearsBetween } from "./holdingsText";

it("requires a positive finite share count for ownership percentages", () => {
  for (const value of [null, undefined, 0, -1, NaN, Infinity]) expect(usableShareCount(value)).toBe(false);
  expect(usableShareCount(1)).toBe(true);
});

it("keeps thin history separate from unknown denominators and excludes future quarters", () => {
  const row = (period: string, holders: number) => ({ period, holders, outstanding: null });
  const result = historyCoverage([row("2025-03-31", 2), row("2025-06-30", 3), row("2025-09-30", 5)],
    "2025-06-30", 12);
  expect(result.sparse).toBe(1);
  expect(result.missing).toEqual(["2025-06-30"]);
});

const pos = (o: Partial<FundPosition>): FundPosition => ({
  issuer_cik: 1,
  issuer_name: "Acme",
  class_title: "COM",
  put_call: null,
  share_type: "SH",
  shares: 100,
  value_usd: 1000,
  prev_shares: 100,
  prev_value_usd: 900,
  pct_of_company: null,
  shares_suspect: false,
  ...o,
});

describe("13F changes", () => {
  it("names the change in shares", () => {
    expect(changeText(change(150, 100, true))).toBe("+50%");
    expect(changeText(change(50, 100, true))).toBe("-50%");
    expect(changeText(change(100, null, true))).toBe("New");
    expect(changeText(change(0, 100, true))).toBe("Sold out");
    expect(changeText(change(100.2, 100, true))).toBe("No change");
    expect(changeText(change(100, null, false))).toBe(""); // no earlier quarter to compare with
  });

  it("values buys and sales at this quarter's price, sold-outs at the last one", () => {
    const rows = [
      pos({ issuer_name: "Up", shares: 200, value_usd: 2000, prev_shares: 100 }),
      pos({ issuer_name: "New", shares: 10, value_usd: 500, prev_shares: null, prev_value_usd: null }),
      pos({ issuer_name: "Gone", shares: 0, value_usd: 0, prev_shares: 40, prev_value_usd: 4000 }),
      pos({ issuer_name: "Call", put_call: "CALL", shares: 999, prev_shares: 1 }),
    ];
    const m = biggestMoves(rows, true);
    expect(m.buys.map((b) => [b.row.issuer_name, b.dollars])).toEqual([
      ["Up", 1000],
      ["New", 500],
    ]);
    expect(m.sells.map((s) => [s.row.issuer_name, s.dollars])).toEqual([["Gone", -4000]]);
    expect(biggestMoves(rows, false).buys).toEqual([]);
  });

  it("writes quarters and big numbers briefly", () => {
    expect(quarterName("2026-06-30")).toBe("Q2 2026");
    expect(quarterName("2025-12-31")).toBe("Q4 2025");
    expect(compact(1162996939)).toBe("1.16B");
    expect(compact(950)).toBe("950");
  });
});

describe("percent of the company", () => {
  it("is written briefly and the top holders add up", () => {
    expect(pct(7.83)).toBe("7.8%");
    expect(pct(0.042)).toBe("0.04%");
    expect(pct(112.4)).toBe("112%");
    expect(pct(0.001)).toBe("under 0.01%");
    expect(topShare([{ shares: 30 }, { shares: 20 }, { shares: 10 }], 100, 2)).toBe(50);
    expect(topShare([{ shares: 1 }], 0)).toBeNull();
  });
});

describe("holder sources", () => {
  it("are named in plain words", () => {
    expect(sourceLabel("13g")).toBe("13G (passive stake)");
    expect(sourceLabel("form4")).toBe("Form 3/4/5 (insider)");
    expect(dateLabel("13f")).toBe("at quarter end");
    expect(dateLabel("form4")).toBe("as of");
    expect(dateLabel("13g")).toBe("as of");
  });
  it("counts whole years", () => {
    expect(yearsBetween("2024-12-01", "2026-12-02")).toBe(2);
    expect(yearsBetween("2025-12-31", "2026-12-02")).toBe(0);
    expect(yearsBetween("2027-01-01", "2026-12-02")).toBe(0);
  });
});

describe("combination reports", () => {
  const advisors = { number: 2, name: "Fund Advisors" };
  const trust = { number: 3, name: "Trust Company" };
  const who = [advisors, trust];
  it("names the managers a part is for", () => {
    expect(partLabel({ managers: "2", who: [advisors] })).toBe("Fund Advisors");
    expect(partLabel({ managers: "2,3", who })).toBe("Shared by Fund Advisors, Trust Company");
    expect(partLabel({ managers: "9", who: [] })).toBe("manager no. 9 (not named in the filing)");
  });
  it("lists the filer's own lines first and shares of the total", () => {
    const lines = familyLines({
      total_value_usd: 1000,
      own_value_usd: 100,
      parts: [
        { managers: "3", who: [trust], value_usd: 300 },
        { managers: "2", who: [advisors], value_usd: 600 },
      ],
    });
    expect(lines.map((l) => [l.label, Math.round(l.pct)])).toEqual([
      ["Filed under their own name", 10],
      ["Fund Advisors", 60],
      ["Trust Company", 30],
    ]);
    expect(lines.reduce((a, l) => a + l.pct, 0)).toBeCloseTo(100);
  });
});

describe("insider coverage", () => {
  it.each([
    [3, "3 are missing details, so the insider list may be incomplete."],
    [1, "1 is missing details, so the insider list may be incomplete."],
    [0, "None are missing details."],
    [undefined, "How many are missing details is not known."],
  ] as const)("reports missing details (%s)", (missing, expected) => {
    expect(insiderCoverage({
      insider_filings: 12, insider_latest_filed_on: "2026-05-01", insider_details_missing: missing,
    })).toBe(`The insider count comes from 12 SEC Form 3, 4 and 5 filings made public in the last three years (newest 2026-05-01). ${expected} Filings not loaded here are not counted.`);
  });

  it("does not infer zero from an older response", () => {
    expect(insiderCoverage({})).toBe("The insider count comes from SEC Form 3, 4 and 5 filings made public in the last three years. How many are missing details is not known. Filings not loaded here are not counted.");
  });

  it("does not infer ownership when nothing is loaded", () => {
    expect(insiderCoverage({ insider_filings: 0, insider_latest_filed_on: null, insider_details_missing: 0 }))
      .toBe("No SEC Form 3, 4 or 5 filings from the last three years are loaded for this company, so insider ownership is unknown.");
  });

  it("names held-back, ambiguous, and unlinked amendments beside missing details", () => {
    expect(insiderCoverage({
      insider_filings: 12,
      insider_latest_filed_on: "2026-05-01",
      insider_details_missing: 0,
      insider_amendments_held_back: 1,
      insider_amendments_ambiguous: 0,
      insider_amendments_unlinked: 0,
    })).toBe(
      "The insider count comes from 12 SEC Form 3, 4 and 5 filings made public in the last three years (newest 2026-05-01). None are missing details. 1 amendment was excluded from holdings: 1 held back (did not restate the original report). Filings not loaded here are not counted."
    );

    expect(insiderCoverage({
      insider_filings: 12,
      insider_latest_filed_on: "2026-05-01",
      insider_details_missing: 1,
      insider_amendments_held_back: 2,
      insider_amendments_ambiguous: 1,
      insider_amendments_unlinked: 1,
    })).toBe(
      "The insider count comes from 12 SEC Form 3, 4 and 5 filings made public in the last three years (newest 2026-05-01). 1 is missing details, so the insider list may be incomplete. 4 amendments were excluded from holdings: 2 held back (did not restate the original report); 1 ambiguous (could amend more than one report); 1 waiting for its original report. Filings not loaded here are not counted."
    );

    expect(insiderCoverage({
      insider_filings: 12,
      insider_latest_filed_on: "2026-05-01",
      insider_details_missing: 0,
      insider_amendments_held_back: 0,
      insider_amendments_ambiguous: 0,
      insider_amendments_unlinked: 2,
    })).toBe(
      "The insider count comes from 12 SEC Form 3, 4 and 5 filings made public in the last three years (newest 2026-05-01). None are missing details. 2 amendments were excluded from holdings: 2 waiting for their original report. Filings not loaded here are not counted."
    );
  });
});
