import { describe, expect, it } from "vitest";
import {
  addScreen,
  cleanParams,
  EMPTY_PARAMS,
  paramsQuery,
  parseSavedScreens,
  pctText,
  planWord,
  presetIsOn,
  priceText,
  queryParams,
  removeScreen,
  roleList,
  toFilter,
  toggleRole,
  tradePresets,
  suspectWhy,
  tradeRoleWords,
} from "./insiderTradesText";

describe("insider trade filters", () => {
  it("keeps only known, well-formed values", () => {
    const p = cleanParams({
      side: "buy",
      role: "cfo, boss ,ceo,ceo",
      min_value: "100000",
      max_value: "-5",
      ticker: " brk.b ",
      since: "2026-12-01",
      until: "yesterday",
      exclude_plan: "1",
      sort: "pct_change",
    });
    expect(p).toEqual({
      side: "buy",
      role: "cfo,ceo",
      min_value: "100000",
      max_value: "",
      ticker: "BRK.B",
      since: "2026-12-01",
      until: "",
      exclude_plan: "1",
      sort: "pct_change",
    });
    // defaults are not written to the address
    expect(cleanParams({ side: "both", sort: "value", exclude_plan: "0" })).toEqual(EMPTY_PARAMS);
  });

  it("toggles role groups in display order", () => {
    expect(toggleRole("", "cfo")).toBe("cfo");
    expect(toggleRole("cfo", "ceo")).toBe("ceo,cfo");
    expect(toggleRole("ceo,cfo", "ceo")).toBe("cfo");
    expect(roleList("ten_percent,director")).toEqual(["ten_percent", "director"]);
  });

  it("builds the request with paging", () => {
    const f = toFilter({ ...EMPTY_PARAMS, side: "sell", exclude_plan: "1" }, 2, 50);
    expect(f).toMatchObject({ side: "sell", exclude_plan: "1", limit: 50, offset: 100 });
    expect(f.since).toBeUndefined();
  });

  it("recognises the preset the address holds", () => {
    const presets = tradePresets("2026-12-20");
    const week = presets.find((p) => p.id === "week_buys")!;
    expect(week.params.since).toBe("2026-12-14");
    expect(presetIsOn(week, cleanParams({ side: "buy", since: "2026-12-14" }))).toBe(true);
    expect(presetIsOn(week, cleanParams({ side: "buy" }))).toBe(false);
    const ceo = presets.find((p) => p.id === "ceo_cfo")!;
    expect(presetIsOn(ceo, cleanParams({ side: "buy", role: "ceo,cfo" }))).toBe(true);
    expect(presetIsOn(ceo, cleanParams({ side: "buy", role: "ceo,cfo", min_value: "5" }))).toBe(false);
  });
});

describe("saved screens", () => {
  it("round-trips a query in fixed field order", () => {
    const p = cleanParams({ sort: "filed", side: "buy", role: "ceo" });
    expect(paramsQuery(p)).toBe("side=buy&role=ceo&sort=filed");
    expect(queryParams("sort=filed&side=buy&role=ceo&evil=1")).toEqual(p);
  });

  it("adds, replaces by name, removes and caps the list", () => {
    let list = addScreen([], " Big buys ", cleanParams({ side: "buy" }));
    expect(list).toEqual([{ name: "Big buys", query: "side=buy" }]);
    list = addScreen(list, "Big buys", cleanParams({ side: "sell" }));
    expect(list).toEqual([{ name: "Big buys", query: "side=sell" }]);
    expect(addScreen(list, "  ", EMPTY_PARAMS)).toBe(list);
    expect(removeScreen(list, "Big buys")).toEqual([]);
    let many = list;
    for (let i = 0; i < 30; i++) many = addScreen(many, `s${i}`, EMPTY_PARAMS);
    expect(many).toHaveLength(20);
    expect(many[0]!.name).toBe("s29");
  });

  it("ignores corrupt storage", () => {
    expect(parseSavedScreens(null)).toEqual([]);
    expect(parseSavedScreens("{not json")).toEqual([]);
    expect(parseSavedScreens('{"a":1}')).toEqual([]);
    expect(
      parseSavedScreens(
        JSON.stringify([{ name: "ok", query: "side=buy&x=1" }, { name: 5, query: "" }, null, { name: "ok", query: "" }]),
      ),
    ).toEqual([{ name: "ok", query: "side=buy" }]);
  });
});

describe("row words", () => {
  it("writes roles, plan tags, prices and percentages", () => {
    expect(
      tradeRoleWords({ officer: true, title: "Chief Executive Officer", director: true, ten_percent_owner: false, other: false }),
    ).toBe("Chief Executive Officer and director");
    expect(tradeRoleWords({ officer: false, title: null, director: false, ten_percent_owner: true, other: false })).toBe(
      "10% owner",
    );
    expect(planWord(true)).toBe("plan");
    expect(planWord(false)).toBe("no plan");
    expect(planWord(null)).toBe("");
    expect(priceText(12.5)).toBe("$12.50");
    expect(priceText(0.0431)).toBe("$0.0431");
    expect(priceText(1234.5)).toBe("$1,235");
    expect(priceText(null)).toBe("");
    expect(pctText(12.345)).toBe("12.3%");
    expect(pctText(0.5)).toBe("0.50%");
    expect(pctText(null)).toBe("–");
    expect(suspectWhy("price_far_from_company")).toMatch(/5 times/);
    expect(suspectWhy("price_far_from_market")).toMatch(/3 times/);
    expect(suspectWhy("implausible_rows")).toMatch(/impossible/);
    expect(suspectWhy("unverifiable_size")).toMatch(/\$1 billion/);
    expect(suspectWhy(null)).toMatch(/typo/);
  });
});
