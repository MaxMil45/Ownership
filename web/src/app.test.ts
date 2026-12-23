import { describe, expect, it } from "vitest";
import { eventsQuery } from "./api";
import {
  axisMonths,
  stepMonth,
  flowSummary,
  monthlyEvents,
  monthlyFlow,
  monthName,
  monthUnfinished,
  niceMax,
  shortCount,
  shortMoney,
} from "./charts";
import { daysBefore, money, percent, ruleFamily, ruleLabel, safeUrl } from "./format";
import { hashFor, parseHash } from "./router";

describe("format", () => {
  it("writes money as the Rust side does", () => {
    expect(money(1234)).toBe("$1,234");
    expect(money(56_789)).toBe("$56.8K");
    expect(money(1_250_000)).toBe("$1.25M");
    expect(money(3_100_000_000)).toBe("$3.10B");
    expect(money(2_801_200_000_000)).toBe("$2.80T");
    expect(money(-5)).toBe("-$5");
  });

  it("rounds percentages for reading", () => {
    expect(percent(5.612004818614034)).toBe("5.61%");
    expect(percent(64.8)).toBe("64.8%");
    expect(percent(0.0001849601793117026)).toBe("0.000%");
    expect(percent(0.1209)).toBe("0.12%");
  });

  it("links only to the SEC and the House Clerk over https", () => {
    expect(safeUrl("https://www.sec.gov/Archives/edgar/data/1/2/")).not.toBeNull();
    expect(
      safeUrl("https://disclosures-clerk.house.gov/public_disc/ptr-pdfs/2026/20035780.pdf"),
    ).not.toBeNull();
    expect(safeUrl("http://www.sec.gov/x")).toBeNull();
    expect(safeUrl("https://www.sec.gov.evil.example/x")).toBeNull();
    expect(safeUrl("javascript:alert(1)")).toBeNull();
    expect(safeUrl("not a url")).toBeNull();
  });

  it("names rules by family, whatever the version", () => {
    expect(ruleFamily("insider.cluster_buy@1")).toBe("insider.cluster_buy");
    expect(ruleLabel("insider.planned_sale@2")).toBe("Planned sale (Form 144)");
    expect(ruleLabel("fund.new_position@1")).toBe("New 13F position");
    expect(ruleLabel("fund.exit@1")).toBe("13F exit");
    expect(ruleLabel("fund.big_change@1")).toBe("13F big change");
    expect(ruleLabel("company.leadership_change@1")).toBe("Officers or directors (8-K)");
    expect(ruleLabel("something.new@1")).toBe("something.new");
  });

  it("counts days back across month ends", () => {
    expect(daysBefore("2026-03-01", 1)).toBe("2026-02-28");
    expect(daysBefore("2026-11-25", 30)).toBe("2026-10-26");
  });
});

describe("api", () => {
  it("keeps only the filters that are set", () => {
    expect(eventsQuery({})).toBe("");
    expect(eventsQuery({ ticker: " TSLA ", q: "", limit: 50, offset: 0 })).toBe(
      "?ticker=TSLA&limit=50&offset=0",
    );
    expect(eventsQuery({ investor: "inv:cik:1067983" })).toBe("?investor=inv%3Acik%3A1067983");
    expect(eventsQuery({ q: "a b&c" })).toBe("?q=a+b%26c");
  });
});

describe("router", () => {
  it("round-trips a path and its parameters", () => {
    expect(parseHash("#/events?ticker=TSLA&page=2")).toEqual({
      path: "/events",
      params: { ticker: "TSLA", page: "2" },
    });
    expect(parseHash("")).toEqual({ path: "/", params: {} });
    expect(hashFor("/events", { ticker: "TSLA", q: undefined, page: "" })).toBe("#/events?ticker=TSLA");
  });
});

describe("charts", () => {
  it("rounds an axis up to a round number", () => {
    expect(niceMax(0)).toBe(1);
    expect(niceMax(0.9)).toBe(1);
    expect(niceMax(7)).toBe(8);
    expect(niceMax(130)).toBe(150);
    expect(niceMax(262)).toBe(300);
    expect(niceMax(2_300_000)).toBe(2_500_000);
  });

  it("sums days into months", () => {
    const m = monthlyFlow({
      implausible_rows_left_out: 0,
      days: [
        { day: "2026-10-31", buy_value: 1, buys: 1, sell_value: 2, sells: 1 },
        { day: "2026-11-01", buy_value: 10, buys: 1, sell_value: 20, sells: 1 },
        { day: "2026-11-02", buy_value: 5, buys: 1, sell_value: 0, sells: 0 },
      ],
    });
    expect(m).toEqual([
      { month: "2026-10", buy: 1, sell: 2 },
      { month: "2026-11", buy: 15, sell: 20 },
    ]);
  });

  it("groups event counts by month and rule family", () => {
    const m = monthlyEvents({
      counts: [
        { day: "2026-11-01", rule_id: "insider.planned_sale@2", events: 3 },
        { day: "2026-11-02", rule_id: "insider.planned_sale@2", events: 4 },
        { day: "2026-11-02", rule_id: "activist.new_13d@1", events: 1 },
      ],
    });
    expect(m).toHaveLength(1);
    expect(m[0]?.row.get("insider.planned_sale")).toBe(7);
    expect(m[0]?.row.get("activist.new_13d")).toBe(1);
  });
});

describe("chart ranges", () => {
  it("keeps the last years of months, or everything", async () => {
    const { inRange } = await import("./charts");
    const rows = ["2020-12", "2021-11", "2021-12", "2025-12", "2026-11"].map((month) => ({ month }));
    expect(inRange(rows, null)).toHaveLength(5);
    expect(inRange(rows, 1).map((r) => r.month)).toEqual(["2025-12", "2026-11"]);
    expect(inRange(rows, 5).map((r) => r.month)).toEqual(["2021-12", "2025-12", "2026-11"]);
    expect(inRange([], 1)).toEqual([]);
  });
});

describe("chart labels and summaries", () => {
  it("writes short axis labels", () => {
    expect(shortMoney(40e9)).toBe("$40B");
    expect(shortMoney(2.5e9)).toBe("$2.5B");
    expect(shortMoney(750e6)).toBe("$750M");
    expect(shortMoney(12_000)).toBe("$12K");
    expect(shortMoney(0)).toBe("$0");
    expect(shortCount(12_500)).toBe("12.5K");
    expect(shortCount(5_000)).toBe("5K");
    expect(shortCount(300)).toBe("300");
    expect(monthName("2026-11")).toBe("Nov 2026");
  });

  it("knows when a month is not over", () => {
    expect(monthUnfinished("2026-12-05")).toBe(true);
    expect(monthUnfinished("2026-11-30")).toBe(false);
    expect(monthUnfinished("2024-02-28")).toBe(true); // leap year
    expect(monthUnfinished("2026-02-28")).toBe(false);
  });

  it("compares the last full month with the 12 before it", () => {
    const months = [
      { month: "2026-09", buy: 10, sell: 100 },
      { month: "2026-10", buy: 30, sell: 300 },
      { month: "2026-11", buy: 40, sell: 50 },
      { month: "2026-12", buy: 1, sell: 1 },
    ];
    // December is unfinished on the 5th: November is the last full month.
    expect(flowSummary(months, "2026-12-05")).toEqual({
      month: "2026-11",
      buy: 40,
      sell: 50,
      avgBuy: 20,
      avgSell: 200,
    });
    // On the 31st December counts.
    expect(flowSummary(months, "2026-12-31")?.month).toBe("2026-12");
    expect(flowSummary(months.slice(0, 1), null)).toBeNull();
  });

  it("labels years on long ranges and every third month on short ones, never crowded", () => {
    const long = Array.from({ length: 60 }, (_, i) => {
      const y = 2022 + Math.floor(i / 12);
      return `${y}-${String((i % 12) + 1).padStart(2, "0")}`;
    });
    expect([...axisMonths(long, 900)].map((i) => long[i])).toEqual([
      "2022-01",
      "2023-01",
      "2024-01",
      "2025-01",
      "2026-01",
    ]);
    const short = long.slice(48); // 2026-01 .. 2026-12
    expect([...axisMonths(short, 900)].map((i) => short[i])).toEqual(["2026-01", "2026-04", "2026-07", "2026-10"]);
    // On a phone only labels at least 56 px apart stay.
    expect(axisMonths(short, 200).size).toBeLessThan(4);
    expect(axisMonths([], 500).size).toBe(0);
  });
});

describe("stepMonth", () => {
  it("starts at the newest month and steps within the range", () => {
    expect(stepMonth(null, "ArrowLeft", 12)).toBe(11);
    expect(stepMonth(null, "ArrowRight", 12)).toBe(11);
    expect(stepMonth(5, "ArrowLeft", 12)).toBe(4);
    expect(stepMonth(0, "ArrowLeft", 12)).toBe(0);
    expect(stepMonth(11, "ArrowRight", 12)).toBe(11);
  });
  it("jumps with Home and End, leaves with Escape, ignores other keys", () => {
    expect(stepMonth(5, "Home", 12)).toBe(0);
    expect(stepMonth(5, "End", 12)).toBe(11);
    expect(stepMonth(5, "Escape", 12)).toBeNull();
    expect(stepMonth(5, "Tab", 12)).toBeUndefined();
    expect(stepMonth(null, "ArrowLeft", 0)).toBeUndefined();
  });
});

describe("months on an axis", () => {
  it("keeps months without a trade as zero, so the axis is real time", () => {
    const day = (d: string, buy: number) => ({ day: d, buys: 1, sells: 0, buy_value: buy, sell_value: 0 });
    const m = monthlyFlow({ days: [day("2025-11-03", 5), day("2026-02-10", 7)] } as unknown as Parameters<typeof monthlyFlow>[0]);
    expect(m.map((x) => [x.month, x.buy])).toEqual([["2025-11", 5], ["2025-12", 0], ["2026-01", 0], ["2026-02", 7]]);
    expect(monthlyFlow({ days: [] } as unknown as Parameters<typeof monthlyFlow>[0])).toEqual([]);
  });
});
