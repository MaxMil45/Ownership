import { describe, expect, it } from "vitest";
import type { InterlocksData, NetworkEdge, NetworkGraph, NetworkNode } from "./api";
import {
  ALL_EDGE_GROUPS,
  edgeGroup,
  edgeGroupCounts,
  edgeIsDirected,
  edgeKindLabel,
  filterNetwork,
  fitLabel,
  interlocksSummary,
  layoutNetwork,
  networkSummary,
  nodeNetworkHref,
  nodePageHref,
  relaxAngles,
  type EdgeGroup,
} from "./networkLayout";

function node(id: string, kind: NetworkNode["kind"], label: string, depth: number, cik: number | null = null): NetworkNode {
  return { id, kind, label, ticker: cik ? label.slice(0, 4).toUpperCase() : null, cik, summary: "", depth, more: null };
}

function edge(from: string, to: string, kind: string, label = kind, weight = 0.5): NetworkEdge {
  return { from, to, kind, label, why: `${label} evidence.`, on: "2026-06-01", since: null, accession: null, url: null, weight };
}

describe("networkLayout edge classification and filtering", () => {
  it("maps every backend edge kind to a filter group and plain label", () => {
    expect(edgeGroup("officer")).toBe("roles");
    expect(edgeGroup("director")).toBe("roles");
    expect(edgeGroup("ten_percent")).toBe("roles");
    expect(edgeGroup("other_insider")).toBe("roles");
    expect(edgeGroup("holds_13f")).toBe("funds");
    expect(edgeGroup("holds_13dg")).toBe("stakes");
    expect(edgeGroup("form_d_related")).toBe("form_d");
    expect(edgeGroup("congress_trade")).toBe("congress");
    expect(edgeGroup("relationship:reports_for")).toBe("relationships");
    expect(edgeGroup("relationship:joint_filer")).toBe("relationships");
    expect(edgeKindLabel("relationship:group_member")).toBe("13D/G group");
    expect(edgeIsDirected(edge("a", "b", "relationship:reports_for", "13F parent of"))).toBe(true);
    expect(edgeIsDirected(edge("a", "b", "relationship:reports_for", "13F family"))).toBe(false);
  });

  it("filters edges by group and drops non-centre nodes left disconnected", () => {
    const net: NetworkGraph = {
      center: "co:1",
      depth: 1,
      all_time: false,
      as_of: "2026-12-20",
      period_13f: "2026-09-30",
      truncated: 0,
      node_limit_hit: false,
      nodes: [
        node("co:1", "company", "Alpha", 0, 1),
        node("inv:a", "person", "Ann", 1),
        node("inv:f", "fund", "Big Fund", 1),
      ],
      edges: [
        edge("inv:a", "co:1", "director", "Director", 0.85),
        edge("inv:f", "co:1", "holds_13f", "$10M", 0.4),
      ],
    };
    expect(edgeGroupCounts(net.edges)).toEqual({
      roles: 1,
      funds: 1,
      stakes: 0,
      relationships: 0,
      form_d: 0,
      congress: 0,
    });
    const rolesOnly = filterNetwork(net, new Set<EdgeGroup>(["roles"]));
    expect(rolesOnly.edges).toHaveLength(1);
    expect(rolesOnly.nodes.map((n) => n.id)).toEqual(["co:1", "inv:a"]);
    const none = filterNetwork(net, new Set<EdgeGroup>());
    expect(none.edges).toHaveLength(0);
    expect(none.nodes.map((n) => n.id)).toEqual(["co:1"]);
    expect(filterNetwork(net, new Set(ALL_EDGE_GROUPS)).nodes).toHaveLength(3);
  });
});

describe("networkLayout geometry", () => {
  it("separates crowded angles on a circle without NaN", () => {
    const crowded = [0.5, 0.5, 0.5, 0.5, 0.5, 0.5];
    const spread = relaxAngles(crowded, 0.5);
    expect(spread).toHaveLength(6);
    for (const a of spread) {
      expect(Number.isFinite(a)).toBe(true);
      expect(a).toBeGreaterThanOrEqual(0);
      expect(a).toBeLessThan(Math.PI * 2);
    }
    const sorted = [...spread].sort((a, b) => a - b);
    for (let i = 0; i < sorted.length; i++) {
      const next = (i + 1) % sorted.length;
      const diff = next === 0 ? sorted[0]! + Math.PI * 2 - sorted[i]! : sorted[next]! - sorted[i]!;
      expect(diff).toBeGreaterThan(0.45);
    }
  });

  it("places centre at middle, ring 1 inside ring 2, and separates parallel edges", () => {
    const nodes = [
      node("co:1", "company", "Alpha", 0, 1),
      node("inv:a", "person", "Ann", 1),
      node("inv:b", "person", "Bob", 1),
      node("co:2", "company", "Beta", 2, 2),
      node("co:3", "company", "Gamma", 2, 3),
    ];
    const edges = [
      edge("inv:a", "co:1", "officer", "CEO", 0.95),
      edge("inv:a", "co:1", "form_d_related", "Form D: Executive Officer", 0.35),
      edge("inv:b", "co:1", "director", "Director", 0.85),
      edge("inv:a", "co:2", "director", "Director", 0.85),
      edge("inv:b", "co:3", "director", "Director", 0.85),
    ];
    const layout = layoutNetwork(nodes, edges, "co:1", 800, 600);
    const c = layout.byId.get("co:1")!;
    const a = layout.byId.get("inv:a")!;
    const b2 = layout.byId.get("co:2")!;
    expect(c.x).toBe(400);
    expect(c.y).toBe(300);
    expect(Math.hypot(a.x - c.x, a.y - c.y)).toBeLessThan(Math.hypot(b2.x - c.x, b2.y - c.y));
    // Parallel edges between inv:a and co:1 get distinct quadratic curves.
    const pair = layout.edges.filter((e) => e.edge.from === "inv:a" && e.edge.to === "co:1");
    expect(pair).toHaveLength(2);
    expect(pair[0]!.d).toContain(" Q ");
    expect(pair[1]!.d).toContain(" Q ");
    expect(pair[0]!.d).not.toBe(pair[1]!.d);
    expect(Math.hypot(pair[0]!.midX - pair[1]!.midX, pair[0]!.midY - pair[1]!.midY)).toBeGreaterThan(8);
  });
});

describe("networkLayout links and copy", () => {
  it("builds company, profile and re-centre links and plain summaries", () => {
    const co = node("co:320193", "company", "Apple Inc.", 0, 320193);
    const per = node("inv:cik:10", "person", "Ann Person", 1);
    expect(nodePageHref(co)).toBe("#/company?cik=320193");
    expect(nodePageHref(per)).toBe("#/lookup?id=inv%3Acik%3A10");
    expect(nodeNetworkHref(co, { depth: 2, all_time: true })).toBe("#/network?cik=320193&depth=2&all_time=1");
    expect(nodeNetworkHref(per, { depth: 1 })).toBe("#/network?id=inv%3Acik%3A10");
    expect(fitLabel("Very Long Company Name", 10)).toBe("Very Long…");

    const sum = networkSummary({
      center: "co:320193",
      depth: 2,
      all_time: false,
      as_of: "2026-12-20",
      period_13f: "2026-09-30",
      truncated: 12,
      node_limit_hit: true,
      nodes: [co, per],
      edges: [edge("inv:cik:10", "co:320193", "director")],
    });
    expect(sum).toContain("2 nodes and 1 connection within 2 hops");
    expect(sum).toContain("2026-09-30");
    expect(sum).toContain("120-node limit");

    const il: InterlocksData = {
      cik: 320193,
      name: "Apple Inc.",
      ticker: "AAPL",
      as_of: "2026-12-20",
      board_people: 16,
      companies: [
        {
          cik: 1,
          name: "Nike",
          ticker: "NKE",
          people: [
            {
              investor_id: "inv:cik:1",
              name: "Cook",
              role_here: "CEO",
              role_there: "Director",
              here_on: "2026-10-01",
              there_on: "2026-09-01",
              here_accession: "a",
              here_url: "https://www.sec.gov/",
              there_accession: "b",
              there_url: "https://www.sec.gov/",
            },
          ],
        },
      ],
    };
    expect(interlocksSummary(il)).toContain("1 of Apple Inc.'s 16 current directors and officers");
    expect(interlocksSummary({ ...il, companies: [] })).toContain("none is reported");
  });
});
