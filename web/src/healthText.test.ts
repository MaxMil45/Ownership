import { describe, expect, it } from "vitest";
import type { BuildHealth, SourceHealth, SourcesResponse } from "./api";
import { ageText, behindReason, stateLabel, summarize, utcText } from "./healthText";

const src = (o: Partial<SourceHealth>): SourceHealth => ({
  key: "form345",
  label: "Insider trades",
  rows: 10,
  earliest: "2015-01-02",
  latest: "2026-12-10",
  loaded_at: "2026-12-10T22:00:00Z",
  expect_days: 4,
  state: "current",
  days_behind: 1,
  detail: null,
  lag: "",
  coverage: "",
  ...o,
});

const build = (o: Partial<BuildHealth>): BuildHealth => ({
  key: "events",
  label: "Events list",
  built_at: "2026-12-11T10:00:00Z",
  newest_input: "2026-12-10T22:00:00Z",
  outdated: false,
  command: "oe events-build",
  ...o,
});

const health = (sources: SourceHealth[], builds: BuildHealth[]): SourcesResponse => ({
  today: "2026-12-11",
  checked_at: "2026-12-11T15:00:00Z",
  sources,
  builds,
});

describe("data health words", () => {
  it("says ages plainly", () => {
    expect(ageText(null)).toBe("–");
    expect(ageText(0)).toBe("today");
    expect(ageText(1)).toBe("1 day old");
    expect(ageText(7)).toBe("7 days old");
  });

  it("labels each state and writes UTC times short", () => {
    expect(stateLabel(src({ state: "empty" }))).toBe("Nothing loaded");
    expect(stateLabel(src({ state: "behind" }))).toBe("Behind");
    expect(stateLabel(src({}))).toBe("Up to date");
    expect(utcText("2026-12-05T14:34:50Z")).toBe("2026-12-05 14:34 UTC");
    expect(utcText(null)).toBe("never");
  });

  it("explains a source behind, prices apart", () => {
    expect(behindReason(src({}))).toBeNull();
    expect(behindReason(src({ state: "behind", days_behind: 7 }))).toContain("7 days old");
    expect(behindReason(src({ key: "prices", state: "behind", days_behind: 17, latest: "2026-11-24" }))).toContain(
      "oe prices-import",
    );
  });

  it("is quiet when all is well", () => {
    expect(summarize(health([src({})], [build({})])).note).toBe("");
  });

  it("counts filing sources behind and views to rebuild, not the user's prices", () => {
    const s = summarize(
      health(
        [src({ state: "behind" }), src({ key: "form144", state: "behind" }), src({ key: "prices", state: "behind" })],
        [build({ outdated: true })],
      ),
    );
    expect(s.note).toBe("2 sources behind, 1 view to rebuild");
    expect(s.behind).toHaveLength(3);
    expect(summarize(health([src({ key: "prices", state: "behind" })], [])).note).toBe("");
  });
});
