import { describe, expect, it } from "vitest";
import type { Form144Notice, PlanDisclosure } from "./api";
import { noticeLine, planLine } from "./InvestorNotices";

const notice = (o: Partial<Form144Notice>): Form144Notice => ({
  accession: "0000000001-26-000001",
  url: "https://www.sec.gov/x/",
  company_cik: 1,
  company: "Example Corp",
  ticker: "EXM",
  notice_date: "2026-05-01",
  filed_on: "2026-05-01",
  class_title: "Common",
  units: 1000,
  market_value: 250000,
  classes: [{ class_title: "Common", units: 1000, market_value: 250000 }],
  plan_adoption_dates: [],
  relationships: ["Officer"],
  ...o,
});

const plan = (o: Partial<PlanDisclosure>): PlanDisclosure => ({
  accession: "0000000002-26-000002",
  url: "https://www.sec.gov/y/",
  company_cik: 1,
  company: "Example Corp",
  ticker: null,
  report_type: "10-Q",
  period_end: "2026-03-31",
  filed_on: "2026-05-05",
  title: "Chief Financial Officer",
  adopted: true,
  terminated: false,
  rule_10b5_1: true,
  adoption_date: "2026-02-10",
  termination_date: null,
  securities_amount: 5000,
  duration_days: 180,
  ...o,
});

describe("notice lines", () => {
  it("says what was planned and under which plan, nothing about why", () => {
    const line = noticeLine(notice({ plan_adoption_dates: ["2026-01-15"] }));
    expect(line).toContain("Planned to sell 1,000 Common");
    expect(line).toContain("worth about");
    expect(line).toContain("plan adopted 2026-01-15");
    expect(noticeLine(notice({ units: null, market_value: null, classes: [{ class_title: "Common", units: null, market_value: null }] }))).toBe("Planned to sell Common");
    // A notice that names two classes shows both and the value of both.
    const two = noticeLine(
      notice({
        classes: [
          { class_title: "Common", units: 1000, market_value: 250000 },
          { class_title: "Class B", units: 500, market_value: 100000 },
        ],
      }),
    );
    expect(two).toContain("Planned to sell 1,000 Common and 500 Class B");
    expect(two).toContain("worth about $350.0K in all");
  });

  it("describes an adopted, an ended and an unspecified plan", () => {
    expect(planLine(plan({}))).toBe("adopted a Rule 10b5-1 trading plan on 2026-02-10, up to 5,000 securities, lasting 180 days");
    expect(
      planLine(plan({ adopted: false, terminated: true, termination_date: "2026-04-01", securities_amount: null, duration_days: null })),
    ).toBe("ended a Rule 10b5-1 trading plan on 2026-04-01");
    expect(planLine(plan({ terminated: true, termination_date: "2027-12-01", securities_amount: null, duration_days: null }))).toBe(
      "adopted a Rule 10b5-1 trading plan on 2026-02-10 and set the plan to end on 2027-12-01",
    );
    expect(planLine(plan({ adopted: false, rule_10b5_1: false, securities_amount: null, duration_days: null }))).toBe(
      "named a trading arrangement",
    );
  });
});
