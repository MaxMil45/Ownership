import { describe, expect, it } from "vitest";
import { afterSaving, correctionLine, isLookupKey, lineProblem, ruleLabel, validProof, type LineInput } from "./reviewText";

const input = (o: Partial<LineInput> = {}): LineInput => ({
  action: "link",
  identity: "holder:ACME FUND",
  anchor: "cik:1234",
  proof: "0001234567-26-000001",
  reviewer: "MM",
  date: "2026-12-03",
  note: "same fund",
  ...o,
});

describe("proof", () => {
  it("takes an accession number or an SEC, House Clerk, or Bioguide address only", () => {
    expect(validProof("0001234567-26-000001")).toBe(true);
    expect(validProof(" https://www.sec.gov/Archives/edgar/data/1/2/ ")).toBe(true);
    expect(validProof("https://disclosures-clerk.house.gov/public_disc/ptr-pdfs/2025/20001234.pdf")).toBe(true);
    expect(validProof("https://bioguide.congress.gov/search/bio/P000197")).toBe(true);
    expect(validProof("https://example.com/x")).toBe(false);
    expect(validProof("")).toBe(false);
    expect(validProof("1234567-26-1")).toBe(false);
  });
});

describe("correction line", () => {
  it("is seven tab-separated fields in the file's order", () => {
    expect(correctionLine(input())).toBe(
      "link\tholder:ACME FUND\tcik:1234\t0001234567-26-000001\tMM\t2026-12-03\tsame fund",
    );
  });
  it("cannot be broken by tabs or line breaks in the note", () => {
    const line = correctionLine(input({ note: "a\tb\nc" }));
    expect(line.split("\t")).toHaveLength(7);
    expect(line.endsWith("a b c")).toBe(true);
  });
  it("asks for a proof and a reviewer", () => {
    expect(lineProblem(input({ proof: "" }))).toMatch(/proof/i);
    expect(lineProblem(input({ reviewer: "  " }))).toMatch(/reviewed/i);
    expect(lineProblem(input())).toBeNull();
  });
});

describe("what to run next", () => {
  it("a split of a 13D/G name acts in the name index first", () => {
    expect(afterSaving("registry.holder_name@1", "split")).toContain("people-index");
    expect(afterSaving("registry.holder_name@1", "link")).toBe("oe registry-build");
    expect(afterSaving("registry.i408_insider@1", "split")).toBe("oe registry-build");
    expect(afterSaving("registry.holder_name@2", "split")).toContain("people-index");
    expect(afterSaving("registry.official_insider@1", "split")).toBe("oe registry-build");
  });
});

describe("labels and lookup keys", () => {
  it("names the tier-C rules in plain English", () => {
    expect(ruleLabel("registry.f144_near_name@1")).toMatch(/Form 144/i);
    expect(ruleLabel("registry.i408_near_name@1")).toMatch(/Trading-plan/i);
    expect(ruleLabel("registry.official_insider@1")).toMatch(/Congress/i);
  });
  it("marks searchable identity keys", () => {
    expect(isLookupKey("cik:1234")).toBe(true);
    expect(isLookupKey("bioguide:P000197")).toBe(true);
    expect(isLookupKey("f144:1:JOHN SMITH")).toBe(false);
  });
});
