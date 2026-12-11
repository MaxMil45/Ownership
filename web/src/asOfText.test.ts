import { describe, expect, it } from "vitest";
import type { AsOfResponse, AsOfRow } from "./api";
import { changeLines, codeLabel, daysBetween, lateText, ownerText, summary } from "./asOfText";

const row = (o: Partial<AsOfRow>): AsOfRow => ({
  id: 1,
  accession: "0000000010-26-000001",
  row: 0,
  owner_cik: 10,
  owner_name: "Doe Jane",
  derivative: false,
  transaction_date: "2023-01-31",
  code: "M",
  shares: 5503,
  price: 0,
  acquired_disposed: "A",
  shares_after: 53548,
  direct_indirect: "D",
  form_type: "4",
  known_at: "2023-02-02T21:00:00Z",
  receipt: { accession: "0000000010-26-000001", url: "", known_on: "2023-02-02", filing_date_only: false },
  ...o,
});

const view = (o: Partial<AsOfResponse>): AsOfResponse => ({
  cik: 1,
  as_of: "2023-02-10",
  window_from: "2022-02-11",
  cutoff: "2023-02-11T05:00:00Z",
  then_total: 272,
  then: [],
  late_total: 0,
  late: [],
  corrections_total: 0,
  corrections: [],
  restated_unchanged: 0,
  holdings_total: 0,
  holdings: [],
  holdings_same: 0,
  held_back_total: 0,
  held_back: [],
  list_cap: 200,
  ...o,
});

describe("then vs. now words", () => {
  it("names trade codes", () => {
    expect(codeLabel("P")).toBe("P (bought on the market)");
    expect(codeLabel("Q")).toBe("Q");
  });

  it("writes each changed field as before → after", () => {
    const before = row({});
    const after = row({ shares: 4815, shares_after: 52860, transaction_date: "2023-01-31" });
    expect(changeLines(before, after, ["shares", "shares_after"])).toEqual([
      "shares: 5,503 → 4,815",
      "holding after: 53,548 → 52,860",
    ]);
    expect(changeLines(row({ acquired_disposed: "D" }), row({}), ["acquired_disposed"])).toEqual([
      "acquired or disposed: disposed → acquired",
    ]);
  });

  it("counts days and says how late a row was", () => {
    expect(daysBetween("2023-02-02", "2023-05-30")).toBe(117);
    const late = row({
      transaction_date: "2023-02-02",
      receipt: { accession: "a", url: "", known_on: "2023-05-30", filing_date_only: false },
    });
    expect(lateText(late, "2023-02-10")).toBe(
      "public 2023-05-30: 117 days after the trade, 109 days after the day you chose",
    );
  });

  it("falls back to the CIK without a name", () => {
    expect(ownerText(null, 42)).toBe("CIK 42");
  });

  it("sums up, quiet when nothing changed", () => {
    expect(summary(view({}))).toContain("Nothing filed since changes that picture.");
    const s = summary(view({ late_total: 1, corrections_total: 65, holdings_total: 6 }));
    expect(s).toContain("272 insider filing rows");
    expect(s).toContain("1 row dated on or before that day was filed after it");
    expect(s).toContain("65 rows public then were changed by a later amendment");
    expect(s).toContain("6 insider holdings on that day read differently today");
  });
});
