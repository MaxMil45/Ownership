import { describe, expect, it } from "vitest";
import type { CompanyContextResponse, FinItem } from "./api";
import { badgeText, groupByMonth, mainItems, monthTitle, nothingOnFile, peersNote, periodText, planText, plannedSaleLine } from "./contextText";

const receipt = { accession: "0000000001-26-000001", url: "https://www.sec.gov/x", known_on: "2026-01-01", filing_date_only: true };
const filing = (known_on: string) => ({ form: "8-K", known_on, items: [], receipt });
const item = (kind: string): FinItem => ({
  concept: "Assets",
  kind,
  period_start: null,
  period_end: "2025-12-31",
  filed: "2026-02-01",
  value: 1,
  receipt,
});

describe("context text", () => {
  it("names months and groups filings in order", () => {
    expect(monthTitle("2026-11")).toBe("November 2026");
    const g = groupByMonth([filing("2026-11-09"), filing("2026-11-02"), filing("2026-10-30")]);
    expect(g.map((x) => [x.month, x.filings.length])).toEqual([
      ["2026-11", 2],
      ["2026-10", 1],
    ]);
  });

  it("says what period a figure covers", () => {
    expect(periodText(item("year"))).toBe("full year to 2025-12-31");
    expect(periodText(item("quarter"))).toBe("quarter to 2025-12-31");
    expect(periodText(item("balance"))).toBe("as of 2025-12-31");
  });

  it("words the badge as what was filed", () => {
    const b = { kind: "delisting", label: "", known_on: "2024-01-02", receipt };
    expect(badgeText(b)).toBe("Filed Form 25 on 2024-01-02 (delisting)");
    expect(badgeText({ ...b, kind: "bankruptcy" })).toBe("Reported bankruptcy 2024-01-02");
    expect(badgeText({ ...b, kind: "deregistration" })).toContain("Form 15");
  });

  it("explains the peer ranking and the empty case", () => {
    const base = { basis: "managers", period: "2026-09-30", total: 20, items: [{ cik: 1, name: "A", ticker: null, managers: 5, shares: null }] };
    expect(peersNote(base)).toContain("held by the most 13F funds");
    expect(peersNote({ ...base, basis: "shares" })).toContain("most shares outstanding");
    expect(peersNote({ ...base, items: [], total: 0 })).toContain("No other company");
  });

  it("describes planned sales and plans", () => {
    const n = {
      notice_date: null,
      filed_on: "2026-05-01",
      seller: "X",
      investor_id: null,
      relationships: [],
      classes: [
        { class_title: "Common", units: 1000, market_value: 5000 },
        { class_title: "Preferred", units: 10, market_value: null },
      ],
      receipt,
    };
    expect(plannedSaleLine(n)).toBe("1,000 Common and 10 Preferred, worth about $5,000");
    const p = {
      filed_on: "2026-05-01",
      report_type: "10-Q",
      period_end: null,
      person: null,
      title: null,
      investor_id: null,
      adopted: true,
      terminated: true,
      rule_10b5_1: true,
      adoption_date: "2026-02-01",
      termination_date: "2026-09-01",
      receipt,
    } satisfies CompanyContextResponse["plans"]["rows"][number];
    expect(planText(p)).toBe("adopted a Rule 10b5-1 plan on 2026-02-01 and set the plan to end on 2026-09-01");
    expect(planText({ ...p, adopted: false, termination_date: "2026-03-01", filed_on: "2026-05-01" })).toBe(
      "ended a Rule 10b5-1 plan on 2026-03-01",
    );
  });
});

describe("what a company page leaves out", () => {
  const items = (...n: string[]) => ({ ...filing("2026-11-09"), items: n.map((item) => ({ item, name: item })) });
  it("drops the exhibits item only when the filing says something else", () => {
    expect(mainItems(items("5.02", "9.01")).map((i) => i.item)).toEqual(["5.02"]);
    expect(mainItems(items("9.01")).map((i) => i.item)).toEqual(["9.01"]);
  });
  it("names the kinds of filing a company has none of", () => {
    const none = { contests: { filings: [] }, form144: { notices: [] }, plans: { rows: [] } } as unknown as CompanyContextResponse;
    expect(nothingOnFile(none)).toHaveLength(3);
    const some = { ...none, plans: { rows: [{}] } } as unknown as CompanyContextResponse;
    expect(nothingOnFile(some)).toEqual(["planned sales (Form 144)", "proxy fights"]);
  });
});
