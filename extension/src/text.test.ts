import { describe, expect, it } from "vitest";
import {
  appPath,
  asTicker,
  checkBaseUrl,
  checkToken,
  cleanQuery,
  investorNote,
  hitsFromMatch,
  lastLine,
  officialTradeLine,
  ruleLabel,
  safeUrl,
  siteToPattern,
  stakeLine,
  stakeWho,
  whoLine,
  type Candidate,
} from "./text.js";

const base: Candidate = {
  key: "cik:1",
  display_name: "Jane Doe",
  kinds: ["insider"],
  filings: 3,
  first_on: "2020-01-01",
  last_on: "2026-01-01",
  exact: true,
  roles: [],
  trades: [],
  holdings: [],
  contests: [],
  official: null,
};

const role = (o: Partial<Candidate["roles"][number]>): Candidate["roles"][number] => ({
  issuer_cik: 1,
  issuer_name: "Acme",
  ticker: null,
  director: false,
  officer: false,
  ten_percent_owner: false,
  other: false,
  titles: [],
  last_on: "2026-01-01",
  ...o,
});

describe("cleanQuery", () => {
  it("makes selected text a search", () => {
    expect(cleanQuery("  “Elon\n Musk,”  ")).toBe("Elon Musk");
    expect(cleanQuery("Mr. Jensen Huang")).toBe("Jensen Huang");
    expect(cleanQuery("Pelosi’s")).toBe("Pelosi");
    expect(cleanQuery("(NVDA)")).toBe("NVDA");
    expect(cleanQuery(" x ")).toBeNull();
    expect(cleanQuery("ab ".repeat(300))!.length).toBeLessThanOrEqual(200);
  });
  it("formats fund-position rule labels", () => {
    expect(ruleLabel("fund.new_position@1")).toBe("New 13F position");
    expect(ruleLabel("fund.exit@1")).toBe("13F exit");
    expect(ruleLabel("fund.big_change@1")).toBe("13F big change");
  });

  it("sees tickers", () => {
    expect(asTicker("$tsla")).toBe("TSLA");
    expect(asTicker("Tim Cook")).toBeNull();
  });
});

describe("the token stays on this computer", () => {
  it("accepts only 127.0.0.1 and localhost over http", () => {
    expect(checkBaseUrl("http://127.0.0.1:8730")).toEqual({ ok: "http://127.0.0.1:8730" });
    expect(checkBaseUrl("http://localhost:9000/")).toEqual({ ok: "http://localhost:9000" });
    for (const bad of [
      "https://127.0.0.1:8730",
      "http://example.com:8730",
      "http://127.0.0.1.example.com",
      "http://user:pw@127.0.0.1:8730",
      "http://127.0.0.1:8730/v1",
      "nonsense",
    ]) {
      expect("error" in checkBaseUrl(bad), bad).toBe(true);
    }
  });
  it("checks the token's shape", () => {
    expect(checkToken(` ${"a".repeat(64)}\n`)).toBe("a".repeat(64));
    expect(checkToken("abc")).toBeNull();
  });
  it("links only to the SEC, the House Clerk, and Bioguide", () => {
    expect(safeUrl("https://www.sec.gov/Archives/x")).not.toBeNull();
    expect(safeUrl("https://bioguide.congress.gov/search/bio/P000197")).not.toBeNull();
    expect(safeUrl("javascript:alert(1)")).toBeNull();
    expect(safeUrl("http://www.sec.gov/x")).toBeNull();
  });
});

describe("plain words", () => {
  it("says who and what last", () => {
    const c: Candidate = {
      ...base,
      roles: [
        role({ issuer_name: "Old", director: true, last_on: "2019-01-01" }),
        role({ director: true, officer: true, titles: ["CEO"] }),
      ],
      trades: [
        { transaction_date: "2026-01-02", code: "P", shares: 10, value: 25000, issuer_name: "Acme", ticker: "ACME", receipt: { url: "" } },
      ],
    };
    expect(whoLine(c)).toBe("CEO, director at Acme +1 more");
    expect(lastLine(c)).toBe("Bought ACME ($25.0K) on 2026-01-02");
    expect(lastLine(base)).toBeNull();
  });
  it("builds the app's address after the login link", () => {
    expect(appPath("http://127.0.0.1:8730/login?code=ab", { q: "Elon Musk" })).toBe(
      "http://127.0.0.1:8730/login?code=ab#/search?q=Elon+Musk",
    );
    expect(appPath("L", { name: "Musk", key: "cik:1" })).toBe("L#/lookup?name=Musk&key=cik%3A1");
    expect(appPath("L", { id: "inv:holder:ACME FUND", name: "Acme" })).toBe(
      "L#/lookup?id=inv%3Aholder%3AACME+FUND&name=Acme",
    );
    expect(appPath("L", { cik: 5 })).toBe("L#/company?cik=5");
  });
  it("summarises linked identities and relationships on a row", () => {
    expect(investorNote(base)).toBeNull();
    expect(
      investorNote({
        ...base,
        linked_total: 2,
        relationships: {
          total: 3,
          reports_for: 0,
          reported_by: 1,
          group_member: 1,
          joint_filer: 1,
          co_reporter: 0,
          parent_name: "BlackRock, Inc.",
        },
      }),
    ).toBe("2 linked identities · 13F reported by BlackRock, Inc. · 1 13D/G group partner");
  });
});

describe("members' trades", () => {
  it("are one short line each", () => {
    expect(
      officialTradeLine({
        owner: "SP",
        asset: "NVIDIA Corporation - Common Stock",
        ticker: "NVDA",
        tx_type: "P",
        tx_date: "2026-01-14",
        amount: "$1,000,001 - $5,000,000",
        amount_min: 1000001,
        amount_max: 5000000,
        report_url: "",
      }),
    ).toBe("Spouse bought NVDA, $1.00M–$5.00M, 2026-01-14");
  });
});

describe("who has a stake", () => {
  const src = (kind: string, percent: number | null, as_of = "2026-09-30") => ({
    kind,
    as_of,
    filed_on: "2026-11-14",
    shares: 100,
    percent,
    detail: "",
    receipt: "https://www.sec.gov/x",
  });
  const row = (sources: ReturnType<typeof src>[], shares = 1_330_000_000, roles: string | null = null) => ({
    name: "Vanguard Group Inc",
    ciks: [102909],
    linked_by: "cik",
    roles,
    shares,
    sources,
  });

  it("uses the filing's own percent and says where it is from", () => {
    expect(stakeLine(row([src("13f", 8.94)]), null)).toBe("8.9% · 1.33B shares · fund (13F), 2026-09-30");
  });

  it("falls back to shares over shares outstanding", () => {
    const out = { shares: 10_000_000, as_of: "2026-09-30" };
    expect(stakeLine(row([src("form4", null, "2026-10-02")], 250_000), out)).toBe(
      "2.5% · 250,000 shares · insider (Form 4), 2026-10-02",
    );
  });

  it("leaves the percent out when there is nothing to compute it from", () => {
    expect(stakeLine(row([src("13g", null)], 2_500_000), null)).toBe("2.5M shares · 5%+ passive (13G), 2026-09-30");
  });

  it("names the roles, or the kinds of filings that show the stake", () => {
    expect(stakeWho(row([src("form4", null)], 1, "Director, CEO"))).toBe("Director, CEO");
    expect(stakeWho(row([src("13f", 1), src("13g", 5)]))).toBe("seen in fund (13F), 5%+ passive (13G)");
    expect(stakeWho(row([src("13f", 1)]))).toBeNull();
  });
});

describe("siteToPattern", () => {
  it("makes one https pattern for the site and its subdomains", () => {
    expect(siteToPattern("reuters.com")).toEqual({ host: "reuters.com", pattern: "https://*.reuters.com/*" });
    expect(siteToPattern("https://www.reuters.com/markets/x?y=1")).toEqual({
      host: "reuters.com",
      pattern: "https://*.reuters.com/*",
    });
    expect(siteToPattern("  WWW.Bloomberg.com ")).toEqual({ host: "bloomberg.com", pattern: "https://*.bloomberg.com/*" });
  });
  it("refuses http, this computer, bare words and empty input", () => {
    for (const bad of ["", "http://example.com", "localhost", "127.0.0.1", "news", "ftp://a.com", "a b.com"]) {
      expect("error" in siteToPattern(bad)).toBe(true);
    }
  });
});

describe("hitsFromMatch", () => {
  it("turns a match answer into what the page shows", () => {
    const hits = hitsFromMatch({
      people: [{ text: "Jane Doe", card: { ...base, investor_id: "inv:1", roles: [role({ director: true })] } }],
      companies: [{ ticker: "ACME", cik: 9, name: "Acme Corp" }],
    });
    expect(hits[0]).toMatchObject({ text: "Jane Doe", kind: "person", open: { id: "inv:1" } });
    expect(hits[0]!.line).toContain("director");
    expect(hits[1]).toMatchObject({ text: "ACME", kind: "company", open: { cik: 9 }, name: "Acme Corp" });
  });
});
