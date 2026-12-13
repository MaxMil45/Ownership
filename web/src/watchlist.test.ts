import { describe, expect, it } from "vitest";
import { parseWatchlist, toggleWatchItem, watchHref, watchKey, type WatchItem } from "./watchlist";

describe("watchlist", () => {
  const aapl: WatchItem = { kind: "company", cik: 320193, name: "Apple Inc.", ticker: "AAPL" };
  const berk: WatchItem = { kind: "investor", id: "inv:cik:1067983", name: "Berkshire Hathaway", sub: "13F manager" };

  it("adds, deduplicates, and removes items cleanly", () => {
    const one = toggleWatchItem([], aapl);
    expect(one).toEqual([aapl]);
    const two = toggleWatchItem(one, berk);
    expect(two.map(watchKey)).toEqual(["investor:inv:cik:1067983", "company:320193"]);
    const removed = toggleWatchItem(two, aapl);
    expect(removed).toEqual([berk]);
  });

  it("ignores corrupt or duplicate entries when parsing", () => {
    const raw = JSON.stringify([
      aapl,
      { kind: "company", cik: 320193, name: "Duplicate", ticker: "AAPL" },
      { kind: "company", cik: -5, name: "Bad" },
      { kind: "unknown" },
      berk,
    ]);
    expect(parseWatchlist(raw)).toEqual([aapl, berk]);
    expect(parseWatchlist("{not json")).toEqual([]);
    expect(parseWatchlist(null)).toEqual([]);
  });

  it("builds stable navigation links", () => {
    expect(watchHref(aapl)).toBe("#/company?cik=320193");
    expect(watchHref(berk)).toContain("#/lookup?id=inv%3Acik%3A1067983");
  });
});
