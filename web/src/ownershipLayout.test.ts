import { describe, expect, it } from "vitest";
import type { HolderLine, HolderSource } from "./api";
import { arcPoints, fitName, holderKind, nestedTreemap, ownershipBreakdown, radialWeb, squarify } from "./ownershipLayout";

const src = (kind: string, shares: number): HolderSource => ({
  kind,
  as_of: "2026-06-30",
  filed_on: "2026-08-01",
  shares,
  percent: null,
  detail: "",
  receipt: "https://www.sec.gov/x",
});
const line = (name: string, cik: number | null, shares: number, kinds: string[]): HolderLine => ({
  name,
  ciks: cik === null ? [] : [cik],
  linked_by: "cik",
  roles: null,
  shares,
  sources: kinds.map((k) => src(k, shares)),
});

describe("holderKind", () => {
  it("ranks 13D over insider over 13G over 13F", () => {
    expect(holderKind(line("a", 1, 1, ["13f", "13d", "form4"]))).toBe("activist");
    expect(holderKind(line("a", 1, 1, ["13f", "13g", "form4"]))).toBe("insider");
    expect(holderKind(line("a", 1, 1, ["13f", "13g"]))).toBe("stake");
    expect(holderKind(line("a", 1, 1, ["13f"]))).toBe("fund");
  });
});

describe("ownershipBreakdown", () => {
  const lines = [line("Big fund", 1, 100, ["13f"]), line("Founder", 2, 50, ["form4"]), line("Holder", null, 30, ["13g"])];

  it("folds unlisted managers and leaves the rest of the shares unnamed", () => {
    const b = ownershipBreakdown(lines, { shares: 400, managers: 10 }, 1000);
    expect(b.base).toBe(1000);
    expect(b.over).toBe(false);
    const other = b.slices.find((s) => s.kind === "other_funds")!;
    expect(other.shares).toBe(300);
    expect(other.members).toBe(9);
    const unnamed = b.slices.find((s) => s.kind === "unnamed")!;
    expect(unnamed.shares).toBe(1000 - 100 - 50 - 30 - 300);
    expect(b.slices.reduce((a, s) => a + s.pct, 0)).toBeCloseTo(100, 6);
    expect(b.namedPct).toBeCloseTo(48, 6);
  });

  it("uses the filings' sum as the base when they add up to more than outstanding", () => {
    const b = ownershipBreakdown(lines, { shares: 400, managers: 10 }, 300);
    expect(b.over).toBe(true);
    expect(b.base).toBe(480);
    expect(b.slices.some((s) => s.kind === "unnamed")).toBe(false);
  });

  it("works without a share count or 13F totals", () => {
    const b = ownershipBreakdown(lines, null, null);
    expect(b.base).toBe(180);
    expect(b.namedPct).toBeNull();
    expect(b.byKind.map((k) => k.kind)).toEqual(["fund", "insider", "stake"]);
  });
});

describe("squarify", () => {
  it("fills the rectangle exactly with areas proportional to value", () => {
    const items = [6, 6, 4, 3, 2, 2, 1].map((value, i) => ({ i, value }));
    const r = { x: 0, y: 0, w: 600, h: 400 };
    const out = squarify(items, r);
    expect(out).toHaveLength(7);
    const total = out.reduce((a, t) => a + t.rect.w * t.rect.h, 0);
    expect(total).toBeCloseTo(600 * 400, 3);
    for (const t of out) {
      expect((t.rect.w * t.rect.h) / (600 * 400)).toBeCloseTo(t.value / 24, 3);
      expect(t.rect.x).toBeGreaterThanOrEqual(-1e-9);
      expect(t.rect.y + t.rect.h).toBeLessThanOrEqual(400 + 1e-6);
      expect(t.rect.x + t.rect.w).toBeLessThanOrEqual(600 + 1e-6);
    }
  });

  it("drops zero values and handles an empty list", () => {
    expect(squarify([{ value: 0 }], { x: 0, y: 0, w: 10, h: 10 })).toEqual([]);
    expect(squarify([], { x: 0, y: 0, w: 10, h: 10 })).toEqual([]);
  });

  it("nests holders inside their kind's block", () => {
    const b = ownershipBreakdown([line("A", 1, 100, ["13f"]), line("B", 2, 50, ["form4"])], null, 300);
    const { groups, tiles } = nestedTreemap(b, { x: 0, y: 0, w: 300, h: 200 }, 0);
    expect(groups.map((g) => g.kind).sort()).toEqual(["fund", "insider", "unnamed"]);
    const fundBlock = groups.find((g) => g.kind === "fund")!.rect;
    const a = tiles.find((t) => t.slice.name === "A")!.rect;
    expect(a.w * a.h).toBeCloseTo(fundBlock.w * fundBlock.h, 3);
  });
});

describe("radialWeb", () => {
  it("places named holders on the ellipse, biggest circle for the biggest stake", () => {
    const b = ownershipBreakdown([line("A", 1, 100, ["13f"]), line("B", 2, 25, ["form4"])], { shares: 300, managers: 5 }, 1000);
    const nodes = radialWeb(b.slices, { x: 0, y: 0 }, { x: 100, y: 50 }, 40);
    expect(nodes).toHaveLength(2);
    for (const n of nodes) expect((n.x / 100) ** 2 + (n.y / 50) ** 2).toBeCloseTo(1, 6);
    expect(nodes[0]!.r).toBe(40);
    expect(nodes[1]!.r).toBeCloseTo(20, 6);
  });

  it("spreads arc points symmetrically around the angle", () => {
    const pts = arcPoints({ x: 0, y: 0 }, { x: 1, y: 1 }, 0, 3, 1);
    expect(pts.map((p) => p.angle)).toEqual([-0.5, 0, 0.5]);
  });
});

describe("fitName", () => {
  it("shortens long names with an ellipsis", () => {
    expect(fitName("VANGUARD GROUP INC", 8)).toBe("VANGUAR…");
    expect(fitName("Apple", 8)).toBe("Apple");
    expect(fitName("Apple", 2)).toBe("");
  });
});
