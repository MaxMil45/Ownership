import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { WatchFiling, WatchItemNews, WatchNewest } from "./api";
import { WatchNewView } from "./WatchNew";
import { factText, look, markSeen, parseMarks, pinsFor, type Look } from "./watchNewText";
import { parseWatchlist, type WatchItem } from "./watchlist";

const NEWEST: WatchNewest = {
  ownership: "2026-12-15",
  form144: "2026-12-15",
  schedule13: "2026-12-14",
  contest: "2026-12-10",
  house: "2026-12-01",
};
const T1 = "2026-12-20T10:00:00.000001Z";
const T2 = "2026-12-21T10:00:00.000001Z";

const company: WatchItem = { kind: "company", cik: 99, name: "Example Harbor Co", ticker: "EXHB" };
const fund: WatchItem = { kind: "investor", id: "inv:cik:10", name: "Invented Fund LP" };

function filing(over: Partial<WatchFiling> = {}): WatchFiling {
  return {
    id: "0000000010-26-000001",
    kind: "ownership",
    form: "4",
    amendment: false,
    public_on: "2026-12-15",
    filing_date_only: false,
    url: "https://www.sec.gov/Archives/edgar/data/10/000000001026000001/",
    issuer_cik: 99,
    issuer_name: "Example Harbor Co",
    ticker: "EXHB",
    who: ["Doe Jane"],
    trades: [],
    notices: [],
    percent: null,
    shares: null,
    house: [],
    read: true,
    ...over,
  };
}

function news(key: string, over: Partial<WatchItemNews> = {}): WatchItemNews {
  return {
    key,
    checked: ["ownership", "form144", "schedule13", "contest"],
    problem: null,
    files_13f: false,
    any_loaded: true,
    first_look: false,
    total: 0,
    rows: [],
    recent: [],
    markable: true,
    ...over,
  };
}

const answer = (n: WatchItemNews, readAt = T2) => ({ news: n, readAt });
const html = (items: WatchItem[], data: Look) =>
  renderToStaticMarkup(createElement(WatchNewView, { items, data, onMark: () => {} }));

describe("the seen marker", () => {
  it("uses the server's read time and filings, not the click, and never moves back", () => {
    const shown: Look = { newest: NEWEST, results: { "company:99": answer(news("company:99", { recent: ["a-1"] })) } };
    const once = markSeen({}, shown, ["company:99"]);
    expect(once).toEqual({ "company:99": { since: T2, seen: ["a-1"] } });
    const older: Look = { newest: NEWEST, results: { "company:99": answer(news("company:99"), T1) } };
    expect(markSeen(once, older, ["company:99"])).toEqual(once);
  });

  it("leaves pins that failed or were cut short where they were, and forgets removed pins", () => {
    const old = { a: { since: T1, seen: ["x"] }, b: { since: T1, seen: [] }, gone: { since: T1, seen: [] } };
    const shown: Look = {
      newest: NEWEST,
      results: { a: { error: "database error" }, b: answer(news("b", { markable: false })), c: { error: "x" } },
    };
    expect(markSeen(old, shown, ["a", "b", "c"])).toEqual({ a: old.a, b: old.b });
  });

  it("drops a marker it cannot read, so the pin shows more, not less", () => {
    expect(parseMarks("{broken")).toEqual({});
    const good = { since: T1, seen: ["0000000010-26-000001"] };
    expect(parseMarks(JSON.stringify({ a: good, b: { since: "today", seen: [] }, c: { since: T1 }, d: null }))).toEqual({
      a: good,
    });
  });

  it("asks for pins made before markers existed", () => {
    const pinned = parseWatchlist(JSON.stringify([company, fund]));
    expect(pinsFor(pinned, { "company:99": { since: T1, seen: ["s"] } })).toEqual([
      { key: "company:99", kind: "company", cik: 99, since: T1, seen: ["s"] },
      { key: "investor:inv:cik:10", kind: "investor", id: "inv:cik:10" },
    ]);
  });
});

describe("what the card claims", () => {
  it("keeps a failed request's pins apart from the others", async () => {
    const pins = Array.from({ length: 10 }, (_, i) => ({ key: `company:${i + 1}`, kind: "company" as const, cik: i + 1 }));
    const data = await look(pins, async (group) => {
      if (group.length < 8) throw new Error("database error");
      return { read_at: T2, newest: NEWEST, items: group.slice(1).map((p) => news(p.key)) };
    });
    expect(data.results["company:2"]).toEqual(answer(news("company:2")));
    expect(data.results["company:1"]).toEqual({ error: "the answer left this pin out" });
    expect(data.results["company:9"]).toEqual({ error: "database error" });
  });

  it("never says nothing new for a pin that failed or is not covered", () => {
    const failed = html([company], { newest: null, results: { "company:99": { error: "database error" } } });
    expect(failed).toContain("Could not check 1 pin");
    expect(failed).not.toContain("Nothing new");
    expect(failed).not.toContain("Mark as seen</button>");

    for (const over of [
      { checked: [], problem: "no_number" as const, any_loaded: false, markable: false },
      { any_loaded: false },
    ]) {
      const out = html([company], { newest: NEWEST, results: { "company:99": answer(news("company:99", over)) } });
      expect(out).toContain("Not covered, so nothing can be said");
      expect(out).not.toContain("Nothing new");
    }
    const none = { ownership: null, form144: null, schedule13: null, contest: null, house: null };
    expect(html([company], { newest: none, results: { "company:99": answer(news("company:99")) } })).not.toContain(
      "Nothing new",
    );
  });

  it("names what was not checked beside nothing new", () => {
    const out = html([fund], {
      newest: { ...NEWEST, ownership: null },
      results: {
        "investor:inv:cik:10": answer(
          news("investor:inv:cik:10", { checked: ["ownership", "schedule13d"], files_13f: true }),
        ),
      },
    });
    expect(out).toContain("Nothing new in the filings loaded and checked");
    expect(out).toContain("no Forms 3/4/5 loaded at all; 13G not checked; 13F reports not checked");
  });

  it("lists each filing with its link, labels amendments and says when a list is cut", () => {
    const rows = [
      filing({
        trades: [
          {
            code: "P", derivative: false, acquired_disposed: "A", rows: 2, shares: 1500, price_min: 2.5, price_max: 3,
            price_missing: false, first_trade: "2026-12-11", last_trade: "2026-12-12",
          },
        ],
      }),
      filing({ id: "0000000010-26-000002", form: "SCHEDULE 13D/A", kind: "schedule13", amendment: true, percent: 6.5 }),
    ];
    const out = html([company], {
      newest: NEWEST,
      results: { "company:99": answer(news("company:99", { rows, total: 400, markable: false })) },
    });
    expect(out).toContain("P (bought on the market): 1,500 shares at $2.5 to $3 in 2 rows");
    expect(out.match(/>Amendment</g)).toHaveLength(1);
    expect(out).toContain("accession=0000000010-26-000001");
    expect(out).toContain("accession=0000000010-26-000002");
    expect(out).toContain("Only the newest 2 of 400 are listed");
    expect(out).toContain("More than 2 new filings");
  });

  it("does not guess at a House report it could not read", () => {
    expect(factText(filing({ kind: "house", read: false }))).toContain("were not read");
  });
});
