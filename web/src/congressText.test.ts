import { describe, expect, it } from "vitest";
import type { RankedCompany, RankedSector } from "./api";
import {
  amountText,
  committeeNote,
  companyKey,
  DEFAULT_TOP,
  filterParams,
  filterSummary,
  leftOutText,
  periodSince,
  rankingQuery,
  readFilters,
  sectorRows,
  shortAsset,
  seatLine,
  sideView,
  tradesText,
} from "./congressText";

const company = (o: Partial<RankedCompany>): RankedCompany => ({
  issuer_cik: 1,
  ticker: "ABC",
  tickers: ["ABC"],
  name: "Abc",
  sector: "D",
  sector_name: "Manufacturing",
  sic_description: null,
  buys: 3,
  buyers: 2,
  buy_low: 3003,
  buy_high: 45000,
  buy_open: false,
  sales: 1,
  sellers: 1,
  sale_low: 1001,
  sale_high: 15000,
  sale_open: false,
  latest: "2026-01-01",
  top_buyers: [],
  top_sellers: [],
  ...o,
});

describe("filters in the address", () => {
  it("defaults to 12 months, or the whole record once a member or company is chosen", () => {
    expect(readFilters({}, false).period).toBe("12m");
    expect(readFilters({}, true).period).toBe("all");
    expect(readFilters({ period: "30d" }, true).period).toBe("30d");
    expect(readFilters({ period: "decade" }, false).period).toBe("12m");
  });

  it("ignores values it does not know", () => {
    const f = readFilters({ owner: "cousin", committee: "HS AG", sector: "Z", rank: "x", order: "luck", top: "9999" }, false);
    expect(f).toMatchObject({ owner: "", committee: "", sector: "", rank: "buy", order: "members", top: DEFAULT_TOP });
    const g = readFilters({ owner: "spouse", committee: "HSAG", sector: "?", rank: "sale", order: "value", top: "40" }, false);
    expect(g).toMatchObject({ owner: "spouse", committee: "HSAG", sector: "?", rank: "sale", order: "value", top: 40 });
  });

  it("writes only what differs from the default, and reads it back", () => {
    const f = readFilters({ owner: "joint", rank: "sale", period: "90d" }, false);
    const p = filterParams(f, false);
    expect(p).toEqual({
      period: "90d",
      owner: "joint",
      committee: undefined,
      sector: undefined,
      rank: "sale",
      order: undefined,
      top: undefined,
    });
    expect(filterParams(readFilters({}, false), false).period).toBeUndefined();
    expect(filterParams(readFilters({}, true), true).period).toBeUndefined();
    expect(filterParams(readFilters({ period: "12m" }, true), true).period).toBe("12m");
  });

  it("turns a period into a first day", () => {
    expect(periodSince("30d", "2026-12-21")).toBe("2026-11-21");
    expect(periodSince("12m", "2026-12-21")).toBe("2025-12-21");
    expect(periodSince("all", "2026-12-21")).toBeUndefined();
  });

  it("builds the API query from the filters", () => {
    const q = rankingQuery(readFilters({ rank: "sale", order: "trades", owner: "spouse", committee: "HSAG", sector: "H" }, false), "2026-12-21");
    expect(q).toEqual({
      side: "sale",
      order: "trades",
      since: "2025-12-21",
      owner: "spouse",
      committee: "HSAG",
      sector: "H",
      limit: DEFAULT_TOP,
    });
  });

  it("summarises the filters", () => {
    const f = readFilters({ owner: "spouse", sector: "H" }, false);
    expect(filterSummary(f, "Agriculture")).toBe("12 months · spouse · on Agriculture · finance, insurance and real estate");
  });
});

describe("amounts and names", () => {
  it("shows ranges and says at least for an open band", () => {
    expect(amountText(1001, 15000, false)).toBe("$1,001–$15.0K");
    expect(amountText(50000001, 50000001, true)).toBe("at least $50.00M");
    expect(amountText(5000, 5000, false)).toBe("$5,000");
  });

  it("counts trades in the singular too", () => {
    expect(tradesText(1)).toBe("1 trade");
    expect(tradesText(1234)).toBe("1,234 trades");
  });

  it("reads the side being ranked", () => {
    const c = company({});
    expect(sideView(c, "buy")).toMatchObject({ trades: 3, members: 2, low: 3003 });
    expect(sideView(c, "sale")).toMatchObject({ trades: 1, members: 1, high: 15000 });
  });

  it("links a company by ticker, else by CIK, else not at all", () => {
    expect(companyKey({ issuer_cik: 5, ticker: "XYZ" })).toEqual({ ticker: "XYZ" });
    expect(companyKey({ issuer_cik: 5, ticker: null })).toEqual({ cik: "5" });
    expect(companyKey({ issuer_cik: null, ticker: null })).toEqual({});
  });
});

describe("what was left out", () => {
  it("lists every kind and the repeats merged", () => {
    const t = leftOutText({
      left_out: { no_company: 8849, after_report: 67, exchanges: 575, not_linked: 0 },
      repeats_merged: 184,
    });
    expect(t).toContain("8,849 with no ticker or company");
    expect(t).toContain("575 exchanges");
    expect(t).toContain("67 dated after the report");
    expect(t).not.toContain("not yet matched");
    expect(t).toContain("184 lines listed again in a later report counted once.");
  });

  it("says nothing when nothing was left out", () => {
    expect(leftOutText({ left_out: { no_company: 0, after_report: 0, exchanges: 0, not_linked: 0 }, repeats_merged: 0 })).toBe("");
  });
});

describe("sector rows and committees", () => {
  const sec = (sector: string, buys: number, sales: number, open = false): RankedSector => ({
    sector,
    name: sector,
    companies: 1,
    buys,
    buyers: 1,
    buy_low: buys * 1001,
    buy_high: buys * 15000,
    buy_open: open,
    sales,
    sellers: 1,
    sale_low: sales * 1001,
    sale_high: sales * 15000,
    sale_open: false,
  });

  it("scales both bars on one scale and sorts by activity", () => {
    const rows = sectorRows([sec("H", 10, 20), sec("D", 40, 30), sec("A", 0, 0)]);
    expect(rows.map((r) => r.sector)).toEqual(["D", "H", "A"]);
    expect(rows[0]).toMatchObject({ buyWidth: 100, saleWidth: 75 });
    expect(rows[1]).toMatchObject({ buyWidth: 25, saleWidth: 50 });
    expect(rows[2]!.buyText).toBe("");
    expect(sectorRows([sec("D", 1, 0, true)])[0]!.buyText).toBe("at least $1,001");
  });

  it("writes a seat with its title and a note that does not claim a link", () => {
    const seat = { id: "HSAG", name: "House Committee on Agriculture", chamber: "house", title: "Chair", rank: 1, side: "majority" };
    expect(seatLine(seat)).toBe("Chair · House Committee on Agriculture");
    expect(seatLine({ ...seat, title: null, side: "minority" })).toBe("Minority · House Committee on Agriculture");
    expect(committeeNote("2026-11-24")).toContain("as of 2026-11-24");
    expect(committeeNote("2026-11-24")).toContain("nothing here links a trade");
    expect(committeeNote(null)).toBe("No committee seats are stored yet.");
  });
});

describe("shortAsset", () => {
  it("leaves the company's name, and never an empty line", () => {
    expect(shortAsset("Bloom Energy Corporation Class A Common Stock (BE) [ST]")).toBe("Bloom Energy Corporation");
    expect(shortAsset("REOF XXX, LLC [AB]")).toBe("REOF XXX, LLC");
    expect(shortAsset("Common Stock")).toBe("Common Stock");
  });
});
