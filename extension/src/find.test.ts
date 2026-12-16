import { describe, expect, it } from "vitest";
import { findCandidates, findNames, findTickers, markPattern, MAX_NAMES } from "./find.js";

describe("findNames", () => {
  it("finds a name in a sentence and ignores the sentence's first word", () => {
    const t = "Tesla chief executive Elon Musk said on Tuesday that shares of the company would rise.";
    expect(findNames(t)).toEqual(["Elon Musk"]);
  });

  it("handles initials, particles, suffixes and apostrophes", () => {
    expect(findNames("Rep. Nancy P. Pelosi spoke.")).toContain("Nancy P. Pelosi");
    expect(findNames("Meeting with Martin Luther King Jr. today")).toContain("Martin Luther King Jr.");
    expect(findNames("Said Beatrice O'Brien and Ludwig van Beethoven")).toEqual(
      expect.arrayContaining(["Beatrice O'Brien", "Ludwig van Beethoven"]),
    );
  });

  it("drops a possessive: Warren Buffett's is Warren Buffett", () => {
    expect(findNames("Warren Buffett's firm and Mary Barra’s plan")).toEqual(
      expect.arrayContaining(["Warren Buffett", "Mary Barra"]),
    );
  });

  it("splits a Title Case headline into windows so the name is still there", () => {
    const names = findNames("Elon Musk Says Tesla Will Build More Cars");
    expect(names).toContain("Elon Musk");
  });

  it("does not take places, dates or sentence openers for people", () => {
    const t = "In New York on Monday March 3 the United States and San Francisco agreed. The Federal Reserve met. Wall Street fell.";
    expect(findNames(t)).toEqual([]);
  });

  it("does not join words across punctuation or line breaks", () => {
    expect(findNames("Smith, John and Jane\nDoe")).toEqual([]);
    expect(findNames("Warren Buffett, Berkshire Hathaway")).toEqual(
      expect.arrayContaining(["Warren Buffett", "Berkshire Hathaway"]),
    );
  });

  it("needs two full words: one word or initials alone are not names", () => {
    expect(findNames("Musk spoke. J. R. wrote. Buffett said.")).toEqual([]);
  });

  it("lists each name once and caps the list", () => {
    expect(findNames("Elon Musk met Elon Musk")).toEqual(["Elon Musk"]);
    const many = Array.from({ length: 500 }, (_, i) => `Alpha${"x".repeat(i % 7)}a Beta${"y".repeat(i % 11)}b`).join(" . ");
    expect(findNames(many).length).toBeLessThanOrEqual(MAX_NAMES);
  });
});

describe("findTickers", () => {
  it("takes $TSLA and exchange-prefixed tickers only", () => {
    expect(findTickers("Buy $TSLA and $BRK.B; Apple (NASDAQ: AAPL) and NYSE: GM. THE END. USA NATO")).toEqual([
      "TSLA",
      "BRK.B",
      "AAPL",
      "GM",
    ]);
  });
  it("ignores a lower-case, too long, or unit-shorthand dollar word", () => {
    expect(findTickers("it cost $5 or $tsla or $ABCDEFG; Revenue ($M) EBITDA ($B) ($K) ($T)")).toEqual([]);
  });
  it("recognises mixed-case Nasdaq and Nyse prefixes and single-letter exchange tickers", () => {
    expect(findTickers("Nvidia (Nasdaq: NVDA) and AT&T (NYSE: T)")).toEqual(["NVDA", "T"]);
  });
});

describe("findCandidates and markPattern", () => {
  it("combines both", () => {
    const c = findCandidates("Warren Buffett bought $OXY (NYSE: OXY).");
    expect(c.names).toContain("Warren Buffett");
    expect(c.tickers).toEqual(["OXY"]);
  });

  it("marks the longest name and the ticker without its prefix", () => {
    const re = markPattern(["Elon Musk"], ["TSLA"])!;
    const text = "Elon Musk owns $TSLA and (NASDAQ: TSLA); not TSLAB or Elon Musky.";
    const hits = [...text.matchAll(re)].map((m) => m.groups?.name ?? m.groups?.ticker);
    expect(hits).toEqual(["Elon Musk", "TSLA", "TSLA"]);
  });

  it("marks a name before a possessive but not inside a longer word", () => {
    const re = markPattern(["Warren Buffett"], [])!;
    const hits = [..."Warren Buffett's firm; Warren Buffetts; Warren Buffett.".matchAll(re)].map((m) => m.groups?.name);
    expect(hits).toEqual(["Warren Buffett", "Warren Buffett"]);
  });

  it("is null when nothing matched", () => {
    expect(markPattern([], [])).toBeNull();
  });

  it("sorts dot-class tickers longest first so $BRK.B is not shadowed by BRK", () => {
    const re = markPattern([], ["BRK", "BRK.B"])!;
    const hits = [..."Bought $BRK.B and $BRK".matchAll(re)].map((m) => m.groups?.ticker);
    expect(hits).toEqual(["BRK.B", "BRK"]);
  });

  it("escapes regular-expression characters in names", () => {
    const re = markPattern(["Martin Luther King Jr."], [])!;
    expect([..."Martin Luther King Jr. spoke".matchAll(re)].length).toBe(1);
  });
});
