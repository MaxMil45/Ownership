import { describe, expect, it } from "vitest";
import {
  cleanCompareParams,
  cleanMovesParams,
  compareFilter,
  countedText,
  movesFilter,
  nextSort,
  problemText,
  rowNotes,
  shareChangeText,
  signedMoney,
  splitText,
  toggleKindParam,
} from "./fundsText";

describe("compare address", () => {
  it("keeps only values the API accepts", () => {
    const p = cleanCompareParams({ cik: "1067983", from: "2026-03-31", to: "x", kind: "closed,new,bought", sort: "drop", order: "up" });
    expect(p).toEqual({ cik: "1067983", from: "2026-03-31", to: "", kind: "new,closed", q: "", sort: "", order: "" });
    expect(cleanCompareParams({ cik: "0" }).cik).toBe("");
    expect(compareFilter(p, 2, 50)).toMatchObject({ cik: 1067983, from: "2026-03-31", kind: "new,closed", limit: 50, offset: 100 });
    expect(compareFilter(p, 0, 50).to).toBeUndefined();
  });
  it("toggles a change kind", () => {
    expect(toggleKindParam("new", "closed")).toBe("new,closed");
    expect(toggleKindParam("new,closed", "new")).toBe("closed");
  });
  it("sorts a column, then the other way", () => {
    expect(nextSort({ sort: "", order: "" }, "value_to")).toEqual({ sort: "value_to", order: "" });
    expect(nextSort({ sort: "value_to", order: "" }, "value_to")).toEqual({ sort: "value_to", order: "asc" });
    expect(nextSort({ sort: "company", order: "" }, "company")).toEqual({ sort: "company", order: "desc" });
    expect(nextSort({ sort: "", order: "" }, "size")).toEqual({ sort: "", order: "asc" });
  });
});

describe("words for a change", () => {
  it("names splits", () => {
    expect(splitText(10)).toBe("10-for-1 split");
    expect(splitText(1.5)).toBe("3-for-2 split");
    expect(splitText(1 / 12)).toBe("1-for-12 reverse split");
  });
  it("shows share changes only when there is something to measure", () => {
    expect(shareChangeText(null)).toBe("");
    expect(shareChangeText(0.2)).toBe("0%");
    expect(shareChangeText(-50)).toBe("-50%");
    expect(shareChangeText(4.25)).toBe("+4.3%");
    expect(signedMoney(1_200_000)).toBe("+$1.20M");
    expect(signedMoney(-5)).toBe("-$5");
  });
  it("says when a class was written another way or a split applied", () => {
    expect(rowNotes({ class_before: "COM", split_factor: 4, matched_by_name: false })).toEqual([
      "4-for-1 split: change measured after it",
      'class written "COM" before',
    ]);
    expect(rowNotes({ class_before: null, split_factor: null, matched_by_name: true })[0]).toContain("by name");
    expect(rowNotes({ class_before: null, split_factor: null, matched_by_name: false })).toEqual([]);
  });
  it("never calls a missing report new or sold", () => {
    const c = { from: "2026-03-31", to: "2026-06-30", missing: [] as string[] };
    expect(problemText({ ...c, problem: "no_earlier_report" })).toContain("No earlier report");
    expect(problemText({ ...c, problem: "gap", missing: ["2026-03-31"] })).toContain("Q1 2026");
    expect(problemText({ ...c, problem: "wrong_order" })).toContain("must be earlier");
    expect(problemText({ ...c, problem: null })).toBe("");
  });
});

describe("moves address", () => {
  it("drops what a view does not take", () => {
    const p = cleanMovesParams({ view: "positions", kind: "closed", by: "value", min_managers: "5", min_value: "1e8" });
    expect(p).toMatchObject({ view: "positions", kind: "", by: "", min_managers: "", min_value: "1e8" });
    const c = cleanMovesParams({ kind: "closed", by: "value", min_managers: "20", min_value: "-1" });
    expect(c).toMatchObject({ view: "companies", kind: "closed", by: "value", min_managers: "20", min_value: "" });
    expect(movesFilter(c, 1, 50)).toMatchObject({ kind: "closed", offset: 50 });
  });
  it("says what a quarter counts", () => {
    const text = countedText({
      period: "2026-06-30",
      prev_period: "2026-03-31",
      managers_both: 8000,
      managers_only_now: 100,
      managers_only_prev: 50,
      companies: 5000,
      unlinked_positions: 10,
      unlinked_value_usd: 1e9,
      linked_value_usd: 9e9,
      suspect_left_out: 7,
      splits: 1,
      matched_by_name: 3,
    });
    expect(text).toContain("8,000 managers");
    expect(text).toContain("10.0%");
  });
});
