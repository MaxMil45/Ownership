import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { ReplayResults, AsOfPanel } from "./AsOfPanel";
import { companyTab, sectionParams } from "./companyTabs";
import { hashFor, parseHash } from "./router";
import { describe, expect, it } from "vitest";
import type { AsOfResponse, AsOfRow, StakePoint } from "./api";
import {
  cappedLists,
  changeLines,
  codeLabel,
  daysBetween,
  lateText,
  ownerText,
  stakeJointLabel,
  stakeKindLabel,
  stakeTimingText,
  summary,
} from "./asOfText";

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

const stake = (o: Partial<StakePoint> = {}): StakePoint => ({
  holder_name: "Alpha Fund LP",
  holder_cik: 10,
  reporting_persons: 2,
  submission_type: "SCHEDULE 13D",
  schedule: "D",
  class_title: "Common Stock",
  event_date: "2026-02-05",
  shares: 840_000,
  percent: 8.4,
  days_after_event: 12,
  receipt: { accession: "0000000010-26-000010", url: "", known_on: "2026-02-17", filing_date_only: false },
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
  stakes: {
    coverage_from: "2024-12-23",
    then_total: 0,
    then: [],
    exited_then: 0,
    changes_total: 0,
    changes: [],
    unchanged: 0,
    undated_after: 0,
  },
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
    expect(summary(view({}))).toContain("No later changes found in the loaded filings.");
    expect(summary(view({ then_total: 0 }))).toContain("Check the dates covered");
    const s = summary(view({ late_total: 1, corrections_total: 65, holdings_total: 6 }));
    expect(s).toContain("272 insider filing rows");
    expect(s).toContain("1 row dated on or before that day was filed after it");
    expect(s).toContain("65 rows public then were changed by a later amendment");
    expect(s).toContain("6 insider holdings on that day read differently today");
  });
});

describe("company replay", () => {
  it("opens dated receipts and old bookmarks, then clears the date when leaving", () => {
    const dated = { cik: "42", owner: "9", as_of: "2023-02-10" };
    expect(companyTab(dated, true)).toBe("replay");
    expect(companyTab({ ...dated, tab: "insiders" }, true)).toBe("replay");
    expect(companyTab(dated, false)).toBe("holders");
    const route = parseHash(hashFor("/company", sectionParams(dated, "replay", dated.as_of)));
    expect(companyTab(route.params, true)).toBe("replay");
    const back = parseHash(hashFor("/company", sectionParams(route.params, "overview")));
    expect(back.params).toEqual({ cik: "42", owner: "9" });
    expect(companyTab(back.params, true)).toBe("overview");
  });

  it("offers a calendar day before the most recent filing", () => {
    const html = renderToStaticMarkup(createElement(AsOfPanel, {
      cik: 42, date: null, lastOn: "2024-03-01", onDate: () => {},
    }));
    expect(html).toContain("Try 2024-02-29");
  });

  it("puts the past and both correction receipts ahead of late trades, with totals even when capped", () => {
    const before = row({});
    const after = row({ shares: 4815, receipt: { ...before.receipt, accession: "0000000010-26-000002", known_on: "2023-02-11" } });
    const v = view({
      then: [before], corrections_total: 1, corrections: [{ before, after, changed: ["shares"] }],
      held_back_total: 2, held_back: [{ amendment: { ...after.receipt, accession: "0000000010-26-000003" },
        original_accession: null, outcome: "ambiguous", reason: "Two candidates" }],
    });
    const html = renderToStaticMarkup(createElement(ReplayResults, { v }));
    expect(html).toContain("Rows public by 2023-02-10 (272)");
    expect(html).toContain("Showing 1 of 272 rows");
    const correction = html.slice(html.indexOf("Corrected later"), html.indexOf("Filed after that day"));
    expect(correction).toContain("shares: 5,503 → 4,815");
    for (const r of [before, after]) expect(correction).toContain("#/filing?accession=" + r.receipt.accession);
    expect(html).toContain("Two candidates");
    expect(html).toContain("Showing 1 of 2 unapplied amendments");
    expect(html).toContain("capped at 200");
    expect(cappedLists(v)).toEqual(["rows public then", "unapplied amendments"]);
  });

  it("describes 13D/G event-to-filing days without judging legality", () => {
    const text = stakeTimingText(stake(), "2026-02-10");
    expect(text).toBe("event 2026-02-05: filed 12 days after the event (7 days after the day you chose)");
    expect(text.toLowerCase()).not.toContain("late");
    expect(text.toLowerCase()).not.toContain("violation");
    expect(stakeTimingText(stake({ event_date: null, days_after_event: null }), "2026-02-10")).toBe(
      "event date not stated (public 2026-02-17)",
    );
    expect(stakeJointLabel(1)).toBeNull();
    expect(stakeJointLabel(2)).toBe("+1 joint filer");
    expect(stakeJointLabel(4)).toBe("+3 joint filers");
    expect(stakeKindLabel("exited")).toBe("dropped below 5% before that day");
  });

  it("renders large stakes then vs. now with receipts, joint filers, exits and cap notes", () => {
    const pub = stake({
      holder_name: "Quiet Seller LP",
      reporting_persons: 1,
      percent: 7.5,
      shares: 750_000,
      event_date: "2025-11-01",
      days_after_event: 4,
      receipt: { accession: "0000000080-25-000001", url: "", known_on: "2025-11-05", filing_date_only: false },
    });
    const exited = stake({
      holder_name: "Quiet Seller LP",
      reporting_persons: 1,
      submission_type: "SCHEDULE 13D/A",
      percent: 2.1,
      shares: 210_000,
      event_date: "2026-02-08",
      days_after_event: 5,
      receipt: { accession: "0000000080-26-000002", url: "", known_on: "2026-02-13", filing_date_only: true },
    });
    const hidden = stake({});
    const v = view({
      as_of: "2026-02-10",
      then_total: 0,
      stakes: {
        coverage_from: "2024-12-23",
        then_total: 1,
        then: [pub],
        exited_then: 1,
        changes_total: 2,
        changes: [
          { holder_name: hidden.holder_name, holder_cik: hidden.holder_cik, kind: "new", then: null, now: hidden },
          { holder_name: exited.holder_name, holder_cik: exited.holder_cik, kind: "exited", then: pub, now: exited },
        ],
        unchanged: 0,
        undated_after: 1,
      },
    });
    const html = renderToStaticMarkup(createElement(ReplayResults, { v }));
    const section = html.slice(html.indexOf("Large stakes:"));
    expect(section).toContain("Alpha Fund LP");
    expect(section).toContain("+1 joint filer");
    expect(section).toContain("filed 12 days after the event");
    expect(section).toContain("below 5%");
    expect(section).toContain("filing date; time of day not known");
    expect(section).toContain("1 later 13D/G filing had no event date");
    expect(section).toContain("#/filing?accession=0000000010-26-000010");
    expect(section.toLowerCase()).not.toMatch(/\blate\b/);
    expect(section.toLowerCase()).not.toContain("violation");
  });
});
