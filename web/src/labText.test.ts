import { describe, expect, it } from "vitest";
import type { LabResult } from "./api";
import { evidenceBadge, growthAt, thin, receiptAccession, flagOrder, intervalText, intervalVerdict, resultSentence, signedPercent, tierWords, whyPicked } from "./labText";

describe("signedPercent", () => {
  it("signs, rounds and hides what is missing", () => {
    expect(signedPercent(0.153)).toBe("+15.3%");
    expect(signedPercent(-0.2094)).toBe("-20.9%");
    expect(signedPercent(0.00001)).toBe("0.0%");
    expect(signedPercent(null)).toBe("–");
    expect(signedPercent(Number.NaN)).toBe("–");
  });
});

describe("interval", () => {
  it("is an edge only when the range leaves out zero", () => {
    expect(intervalVerdict({ mean: 0.05, lo: 0.01, hi: 0.09 })).toBe("above");
    expect(intervalVerdict({ mean: -0.05, lo: -0.09, hi: -0.01 })).toBe("below");
    expect(intervalVerdict({ mean: 0.02, lo: -0.03, hi: 0.07 })).toBe("spans");
    expect(intervalVerdict({ mean: null, lo: null, hi: null })).toBe("none");
    expect(intervalText({ mean: 0.02, lo: -0.03, hi: 0.07 })).toBe("+2.0% a year (range -3.0% to +7.0%)");
  });
});

describe("resultSentence", () => {
  it("says luck can explain a range that spans zero", () => {
    const r = {
      window: { start: "2016-01-01", end: "2024-12-13" },
      headline: { ann_return: 0.08 },
      spy: { ann_return: 0.15 },
      excess_placebo: { mean: 0.01, lo: -0.04, hi: 0.06 },
    } as unknown as LabResult;
    const t = resultSentence(r);
    expect(t).toContain("+8.0% a year against +15.0%");
    expect(t).toContain("includes zero");
  });
});

describe("tiers and flags", () => {
  it("uses plain words and lists serious flags first", () => {
    expect(tierWords("T1")).toBe("Tested on the past only");
    expect(tierWords("odd")).toBe("odd");
    expect(["info", "serious", "warn"].sort((a, b) => flagOrder(a) - flagOrder(b))).toEqual(["serious", "warn", "info"]);
  });
});

describe("receiptAccession", () => {
  it("links only accession numbers", () => {
    expect(receiptAccession("0001567619-23-001723")).toBe("0001567619-23-001723");
    expect(receiptAccession("insider.cluster_buy@2|1|2024-01-02")).toBeNull();
  });
});

describe("chart helpers", () => {
  it("thins long series but keeps both ends", () => {
    expect(thin(5, 10)).toEqual([0, 1, 2, 3, 4]);
    const t = thin(2253, 420);
    expect(t[0]).toBe(0);
    expect(t[t.length - 1]).toBe(2252);
    expect(t.length).toBeLessThanOrEqual(420);
  });
  it("reads the last finite value", () => {
    expect(growthAt([1, 1.1, null], 2)).toBe(1.1);
    expect(growthAt([null], 0)).toBeNull();
  });
  it("says plainly when testing showed no edge", () => {
    expect(evidenceBadge(0.01, 0.1).tone).toBe("good");
    expect(evidenceBadge(-0.05, 0.14)).toEqual({ text: "No edge shown in testing", tone: "weak" });
    expect(evidenceBadge(-0.1, -0.01).text).toBe("Did worse than random companies");
    expect(evidenceBadge(null, null).tone).toBe("none");
  });
});

describe("whyPicked", () => {
  it("names the filing kind and falls back for an unknown family", () => {
    expect(whyPicked("insider.cluster_buy", "2026-12-01")).toContain("several insiders bought");
    expect(whyPicked("something.new", "2026-12-01")).toContain("2026-12-01");
  });
});
