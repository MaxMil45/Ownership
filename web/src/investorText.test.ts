import { describe, expect, it } from "vitest";
import { groupRelations, kindByLabel, linkRuleLabel, relationSummaryLine, tierLabel } from "./investorText";
import type { InvestorRelation } from "./api";

const rel = (o: Partial<InvestorRelation>): InvestorRelation => ({
  id: "inv:cik:1",
  name: "Other",
  kind: "joint_filer",
  rule: "registry.joint_filer@1",
  evidence_accession: "0000000001-25-000001",
  evidence_url: "https://www.sec.gov/Archives/edgar/data/1/000000000125000001/",
  filings: 2,
  first_on: "2024-01-01",
  last_on: "2025-01-01",
  other_is_parent: null,
  ...o,
});

describe("investor labels", () => {
  it("explains tiers, rules and kinds in plain English", () => {
    expect(tierLabel("A")).toMatch(/SEC/i);
    expect(tierLabel("R")).toBe("Reviewed");
    expect(linkRuleLabel("registry.holder_name@1")).toMatch(/13D\/G/);
    expect(linkRuleLabel("registry.f144_filer_cik@2")).toMatch(/Form 144/);
    expect(kindByLabel("organisation", "13f_manager")).toBe("Organisation (13F fund manager)");
  });
});

describe("groupRelations", () => {
  it("separates 13F parents from subsidiaries and keeps other kinds in order", () => {
    const g = groupRelations([
      rel({ kind: "co_reporter", id: "inv:cik:4" }),
      rel({ kind: "reports_for", other_is_parent: false, id: "inv:cik:3" }),
      rel({ kind: "reports_for", other_is_parent: true, id: "inv:cik:2" }),
      rel({ kind: "group_member", id: "inv:cik:5" }),
    ]);
    expect(g.map((x) => x.key)).toEqual(["reported_by", "reports_for", "group_member", "co_reporter"]);
  });
});

describe("relationSummaryLine", () => {
  it("summarises linked identities, fund family parent, and groups", () => {
    expect(relationSummaryLine(null, 1)).toBeNull();
    expect(
      relationSummaryLine(
        { total: 4, reports_for: 0, reported_by: 1, group_member: 2, joint_filer: 1, co_reporter: 0, parent_name: "BlackRock, Inc." },
        2,
      ),
    ).toBe("2 linked identities · 13F reported by BlackRock, Inc. · 2 13D/G group partners");
    expect(
      relationSummaryLine(
        { total: 3, reports_for: 0, reported_by: 0, group_member: 0, joint_filer: 3, co_reporter: 0, parent_name: null },
        1,
      ),
    ).toBe("3 related investors");
  });
});
