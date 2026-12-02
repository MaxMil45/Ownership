import { describe, expect, it } from "vitest";
import type { FundPosition } from "./api";
import { compact } from "./format";
import { biggestMoves, change, changeText, dateLabel, pct, quarterName, sourceLabel, topShare, yearsBetween } from "./holdingsText";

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
    expect(sourceLabel("form4")).toBe("Form 4 (insider)");
    expect(dateLabel("13f")).toBe("at quarter end");
    expect(dateLabel("13g")).toBe("as of");
  });
  it("counts whole years", () => {
    expect(yearsBetween("2024-12-01", "2026-12-02")).toBe(2);
    expect(yearsBetween("2025-12-31", "2026-12-02")).toBe(0);
    expect(yearsBetween("2027-01-01", "2026-12-02")).toBe(0);
  });
});
