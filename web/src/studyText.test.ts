import { describe, expect, it } from "vitest";
import type { StudyFigure } from "./api";
import { addedCases, blocks, groupLabel, reading, sensitiveToDelistings, sharePct, signed, spans } from "./studyText";

const fig = (o: Partial<StudyFigure>): StudyFigure => ({
  kind: "group",
  grp: "g",
  horizon: 252,
  population: 100,
  no_series: 0,
  no_entry: 0,
  too_recent: 0,
  ended: 0,
  measured: 100,
  no_cell: 0,
  median_m: 0.02,
  m: [-0.1, 0.1, -0.2, 0.2],
  share_beat: 0.5,
  share: null,
  median_x: null,
  median_r: null,
  median_sector_m: null,
  sector_n: 0,
  ended_median_r63: null,
  ended_r63_n: 0,
  clusters: null,
  top_cluster_share: null,
  finding: false,
  concentrated: false,
  ...o,
});

describe("study figures", () => {
  it("reads one word per figure from the server's rule", () => {
    expect(reading(fig({}))).toBe("within_chance");
    expect(reading(fig({ finding: true }))).toBe("finding");
    expect(reading(fig({ concentrated: true }))).toBe("concentrated");
    expect(reading(fig({ m: null }))).toBe("too_few");
    expect(reading(fig({ measured: 0, median_m: null, m: null }))).toBe("none");
  });

  it("writes percentages plainly", () => {
    expect(signed(0.1234)).toBe("+12.3%");
    expect(signed(-0.05)).toBe("-5.0%");
    expect(signed(-0.00001)).toBe("0.0%");
    expect(signed(null)).toBe("–");
    expect(sharePct(0.6)).toBe("60.0%");
    expect(groupLabel("ten_percent_owner")).toBe("ten percent owner");
  });
});

describe("spec text", () => {
  it("splits paragraphs, lists and tables", () => {
    const b = blocks(
      "First line\nsecond line.\n\n| Group | Rule |\n| --- | --- |\n| `a` | x \\| y |\n\n* one\n  more\n* two\n\n1. numbered",
    );
    expect(b[0]).toEqual({ kind: "p", text: "First line second line." });
    expect(b[1]).toEqual({ kind: "table", head: ["Group", "Rule"], rows: [["`a`", "x | y"]] });
    expect(b[2]).toEqual({ kind: "list", items: ["one more", "two"] });
    expect(b[3]).toEqual({ kind: "list", items: ["numbered"] });
  });

  it("marks code and bold and leaves the rest as text", () => {
    expect(spans("a `b` and **c** d")).toEqual([
      { kind: "text", text: "a " },
      { kind: "code", text: "b" },
      { kind: "text", text: " and " },
      { kind: "strong", text: "c" },
      { kind: "text", text: " d" },
    ]);
  });
});

describe("survivorship sensitivity", () => {
  const base = [fig({ grp: "a", measured: 100 }), fig({ kind: "contrast", grp: "a - b", measured: 100 })];
  it("counts the cases a scenario added to a group", () => {
    expect(addedCases(base, fig({ grp: "a", measured: 112 }))).toBe(12);
    expect(addedCases(base, fig({ grp: "zzz", measured: 5 }))).toBeNull();
    expect(addedCases(base, fig({ kind: "contrast", grp: "a - b", measured: 100 }))).toBeNull();
  });
  it("flags a scenario that changes whether the adjusted range leaves out zero", () => {
    expect(sensitiveToDelistings(base, fig({ grp: "a" }))).toBe(false);
    expect(sensitiveToDelistings(base, fig({ grp: "a", m: [-0.3, -0.1, -0.4, -0.05] }))).toBe(true);
    expect(sensitiveToDelistings(base, fig({ grp: "unknown" }))).toBe(false);
  });
});
