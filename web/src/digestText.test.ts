import { describe, expect, it } from "vitest";
import type { CountsResponse, EventItem } from "./api";
import {
  cleanTicker,
  latestReported,
  mixedLatest,
  oneEach,
  GROUPS,
  groupOf,
  isRoutine,
  lastDay,
  rowAmount,
  rowsOf,
  topItems,
  usualText,
  weekCounts,
} from "./digestText";
import { displayName } from "./names";

const ev = (o: Partial<EventItem>): EventItem => ({
  key: "k",
  rule_id: "insider.planned_sale@2",
  known_on: "2026-12-04",
  issuer_cik: 1,
  issuer_name: "Acme",
  ticker: "ACME",
  headline: "Planned insider sale at Acme",
  details: [],
  people: [],
  receipts: [],
  text: "",
  amount_usd: null,
  percent: null,
  ...o,
});

const buys = GROUPS.find((g) => g.id === "buys")!;
const sales = GROUPS.find((g) => g.id === "sales")!;

describe("digest groups", () => {
  it("each rule family belongs to exactly one group, colors never repeat", () => {
    const families = GROUPS.flatMap((g) => g.families);
    expect(new Set(families).size).toBe(families.length);
    expect(new Set(GROUPS.map((g) => g.color)).size).toBe(GROUPS.length);
    expect(groupOf("insider.plan_terminated@2")?.id).toBe("sales");
    expect(groupOf("fund.exit@1")?.id).toBe("funds");
    expect(groupOf("something.else@1")).toBeUndefined();
  });
});

describe("weekCounts", () => {
  const counts: CountsResponse = {
    counts: [
      { day: "2026-12-05", rule_id: "insider.cluster_buy@1", events: 4 },
      { day: "2026-11-29", rule_id: "insider.cluster_buy@1", events: 1 }, // this week (7 days to 12-05)
      { day: "2026-11-28", rule_id: "insider.cluster_buy@1", events: 9 }, // the week before
      { day: "2026-12-05", rule_id: "insider.planned_sale@2", events: 50 }, // other group
      { day: "2026-08-01", rule_id: "insider.cluster_buy@1", events: 99 }, // before the window
    ],
  };

  it("counts the last 7 days ending on the data's last day and the 12 weeks before", () => {
    expect(lastDay(counts)).toBe("2026-12-05");
    const w = weekCounts(counts, buys, "2026-12-05");
    expect(w.weeks).toHaveLength(13);
    expect(w.weeks[12]).toEqual({ from: "2026-11-29", to: "2026-12-05", events: 5 });
    expect(w.weeks[11]).toEqual({ from: "2026-11-22", to: "2026-11-28", events: 9 });
    expect(w.thisWeek).toBe(5);
    expect(w.usual).toBe(0); // eleven empty weeks and one with 9
  });

  it("adds every family of a group", () => {
    const c: CountsResponse = {
      counts: [
        { day: "2026-12-01", rule_id: "insider.planned_sale@2", events: 3 },
        { day: "2026-12-02", rule_id: "insider.plan_terminated@2", events: 2 },
      ],
    };
    expect(weekCounts(c, sales, "2026-12-05").thisWeek).toBe(5);
  });

  it("an empty feed has no last day", () => {
    expect(lastDay({ counts: [] })).toBeNull();
  });
});

describe("usualText", () => {
  it("says none, a decimal for small numbers, a whole number for large", () => {
    expect(usualText(0)).toBe("usually none");
    expect(usualText(2.5)).toBe("usually about 2.5 a week");
    expect(usualText(312.4)).toBe("usually about 312 a week");
    expect(usualText(1234)).toBe("usually about 1,234 a week");
  });
});

describe("topItems", () => {
  const a = ev({ key: "a", amount_usd: 5, known_on: "2026-12-01" });
  const b = ev({ key: "b", amount_usd: 50, known_on: "2026-11-30" });
  const c = ev({ key: "c", amount_usd: null, known_on: "2026-12-04" });
  it("largest first, events without an amount last", () => {
    expect(topItems([[a], [b, c]], "largest", 3).map((e) => e.key)).toEqual(["b", "a", "c"]);
  });
  it("newest first, cut to n", () => {
    expect(topItems([[a], [b, c]], "newest", 2).map((e) => e.key)).toEqual(["c", "a"]);
  });
});

describe("rows", () => {
  it("joins events of the same day, kind and company, and keeps the others apart", () => {
    const x1 = ev({ key: "x1", amount_usd: 15 });
    const other = ev({ key: "o", issuer_cik: 2 });
    const x2 = ev({ key: "x2", amount_usd: 14 });
    const otherDay = ev({ key: "d", known_on: "2026-12-03" });
    const otherKind = ev({ key: "k", rule_id: "insider.cluster_buy@1" });
    const noCompany = ev({ key: "n1", issuer_cik: null });
    const noCompany2 = ev({ key: "n2", issuer_cik: null });
    const rows = rowsOf([x1, other, x2, otherDay, otherKind, noCompany, noCompany2]);
    expect(rows.map((r) => r.events.map((e) => e.key))).toEqual([
      ["x1", "x2"],
      ["o"],
      ["d"],
      ["k"],
      ["n1"],
      ["n2"],
    ]);
    expect(rowAmount(rows[0]!)).toBe(29);
    expect(rowAmount(rows[1]!)).toBeNull();
  });

  it("a routine seller is read from the headline the server writes", () => {
    expect(isRoutine(ev({ headline: "Planned insider sale at X: Y, $1M (routine seller)" }))).toBe(true);
    expect(isRoutine(ev({ headline: "Planned insider sale at X: Y, $1M" }))).toBe(false);
  });
});

describe("displayName", () => {
  it("puts names filed in capitals into ordinary case", () => {
    expect(displayName("WORKDAY, INC.")).toBe("Workday, Inc.");
    expect(displayName("GARRETT MARK")).toBe("Garrett Mark");
    expect(displayName("SMUCKER MARK T")).toBe("Smucker Mark T");
    expect(displayName("BANK OF AMERICA CORP /DE/")).toBe("Bank of America Corp /DE/");
    expect(displayName("MCDONALDS CORP")).toBe("McDonalds Corp");
    expect(displayName("O'BRIEN JOHN JR")).toBe("O'Brien John Jr");
    expect(displayName("BESSEMER VENTURE PARTNERS X LP")).toBe("Bessemer Venture Partners X LP");
    expect(displayName("CVS HEALTH CORP")).toBe("CVS Health Corp");
    expect(displayName("AT&T INC.")).toBe("AT&T Inc.");
    expect(displayName("ALPHABET INC CLASS A")).toBe("Alphabet Inc Class A");
  });

  it("leaves mixed-case names, dates and numbers as filed", () => {
    expect(displayName("Tobias Lutke")).toBe("Tobias Lutke");
    expect(displayName("Shopify Inc.")).toBe("Shopify Inc.");
    expect(displayName("DAVID A. DUFFIELD TRUST U/T/A 7/14/88")).toBe("David A. Duffield Trust U/T/A 7/14/88");
    expect(displayName("3M CO")).toBe("3M Co");
    expect(displayName("")).toBe("");
  });
});

describe("cleanTicker and latestReported", () => {
  it("drops placeholder tickers", () => {
    expect(cleanTicker("N/A")).toBeNull();
    expect(cleanTicker("none")).toBeNull();
    expect(cleanTicker(null)).toBeNull();
    expect(cleanTicker(" MNR ")).toBe("MNR");
  });

  it("orders House trades by report date and leaves out impossible trade dates", () => {
    const t = (tx_date: string | null, filed_on: string | null) => ({ tx_date, filed_on });
    const rows = [
      t("2026-11-01", "2026-11-20"),
      t("2027-04-30", "2026-12-01"), // typed a year ahead
      t("2026-11-25", "2026-12-03"),
      t(null, "2026-12-04"),
      t("2026-12-06", null), // after the data
      t("2026-10-01", "2026-12-03"),
    ];
    expect(latestReported(rows, "2026-12-05", 3)).toEqual([
      t("2026-11-25", "2026-12-03"),
      t("2026-10-01", "2026-12-03"),
      t("2026-11-01", "2026-11-20"),
    ]);
  });
});

describe("mixed lists", () => {
  it("keeps one event per company, and every event without a company", () => {
    const rows = [
      ev({ key: "a", issuer_cik: 1 }),
      ev({ key: "b", issuer_cik: 1 }),
      ev({ key: "c", issuer_cik: null }),
      ev({ key: "d", issuer_cik: null }),
      ev({ key: "e", issuer_cik: 2 }),
    ];
    expect(oneEach(rows, 10).map((e) => e.key)).toEqual(["a", "c", "d", "e"]);
    expect(oneEach(rows, 2).map((e) => e.key)).toEqual(["a", "c"]);
  });

  it("takes the newest rows of each kind, so a busy kind does not crowd out the rest", () => {
    const sales = [3, 2, 1].map((n) => ev({ key: `s${n}`, issuer_cik: n, headline: `s${n}`, known_on: `2026-12-1${n}` }));
    const buy = ev({ key: "buy", rule_id: "insider.cluster_buy@1", issuer_cik: 9, headline: "buy", known_on: "2026-12-01" });
    expect(mixedLatest([sales, [buy]], 2).map((e) => e.key)).toEqual(["s3", "s2", "buy"]);
  });
});

describe("displayName", () => {
  it("cases each half of a hyphenated name", () => {
    expect(displayName("CLEVELAND-CLIFFS INC.")).toBe("Cleveland-Cliffs Inc.");
    expect(displayName("Bio-Rad")).toBe("Bio-Rad");
  });
});
