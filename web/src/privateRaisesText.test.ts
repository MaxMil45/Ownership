import { describe, expect, it } from "vitest";
import {
  exemptionLabel,
  exemptionsText,
  offeredText,
  raisesSummary,
  relationshipText,
  soldText,
  yearBars,
} from "./privateRaisesText";

describe("Form D wording", () => {
  it("names the exemptions and drops the general 3(c) box", () => {
    expect(exemptionLabel("06b")).toBe("Rule 506(b)");
    expect(exemptionLabel("06c")).toBe("Rule 506(c)");
    expect(exemptionLabel("3C")).toBeNull();
    expect(exemptionLabel("3C.7")).toBe("Investment Company Act 3(c)(7)");
    expect(exemptionLabel("04.2")).toBe("Rule 504");
    expect(exemptionLabel("4a5")).toBe("Section 4(a)(5)");
    expect(exemptionLabel("zz")).toBe("code zz");
    expect(exemptionsText(["06b", "3C", "3C.7"])).toBe("Rule 506(b), Investment Company Act 3(c)(7)");
    expect(exemptionsText(["04", "04.1"])).toBe("Rule 504");
    expect(exemptionsText([])).toBe("not stated");
  });

  it("writes amounts as filed", () => {
    expect(offeredText({ total_offering: 5_000_000, total_offering_indefinite: false })).toBe("$5.00M");
    expect(offeredText({ total_offering: null, total_offering_indefinite: true })).toBe("indefinite");
    expect(offeredText({ total_offering: null, total_offering_indefinite: false })).toBe("not stated");
    const o = { amount_sold: 1_000_000, total_offering: 5_000_000, total_offering_indefinite: false };
    expect(soldText(o)).toBe("$1.00M of $5.00M");
    expect(soldText({ ...o, total_offering_indefinite: true })).toBe("$1.00M");
    expect(soldText({ ...o, amount_sold: 0 })).toBe("nothing reported sold");
    expect(soldText({ ...o, amount_sold: null })).toBe("not stated");
  });

  it("reads relationships and summarises the years", () => {
    expect(relationshipText(["Executive Officer", "Director"])).toBe("executive officer, director");
    const years = [
      { year: 2025, offerings: 2, amount_sold: 3_000_000 },
      { year: 2023, offerings: 1, amount_sold: 500_000 },
    ];
    expect(yearBars(years).map((y) => y.year)).toEqual([2023, 2025]);
    expect(raisesSummary(3, years)).toBe(
      "3 private offerings since 2023, $3.50M reported sold in all. The most was reported sold in 2025 ($3.00M).",
    );
    expect(raisesSummary(0, [])).toBe("No Form D filed by this company.");
    expect(raisesSummary(1, [{ year: 2024, offerings: 1, amount_sold: 0 }])).toBe(
      "1 private offering since 2024, $0 reported sold in all.",
    );
  });
});
