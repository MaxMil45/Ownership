// Pure layout, filtering and plain-language helpers for the Network page
// (`#/network`) and Board Interlocks card. Zero DOM dependencies so everything
// is deterministic and unit-tested.
import type { InterlocksData, NetworkEdge, NetworkGraph, NetworkNode, NetworkNodeKind } from "./api";
import { count } from "./format";
import { displayName } from "./names";
import { hashFor } from "./router";

export type EdgeGroup = "roles" | "funds" | "stakes" | "relationships" | "form_d" | "congress";

export interface EdgeGroupMeta {
  id: EdgeGroup;
  label: string;
  short: string;
  colour: string;
  dash?: string;
}

export const EDGE_GROUPS: readonly EdgeGroupMeta[] = [
  { id: "roles", label: "Insider roles (Forms 3/4/5)", short: "Roles", colour: "var(--s2)" },
  { id: "funds", label: "13F fund holdings", short: "13F funds", colour: "var(--s3)" },
  { id: "stakes", label: "5%+ stakes (13D/G)", short: "13D/G stakes", colour: "var(--s1)" },
  { id: "relationships", label: "Filing relationships", short: "Relationships", colour: "var(--s5)", dash: "6 3" },
  { id: "form_d", label: "Form D private raises", short: "Form D", colour: "var(--s6)", dash: "4 3" },
  { id: "congress", label: "Congress trades", short: "Congress", colour: "var(--s4)", dash: "2 3" },
];

export const ALL_EDGE_GROUPS: readonly EdgeGroup[] = EDGE_GROUPS.map((g) => g.id);

const GROUP_BY_ID: Record<EdgeGroup, EdgeGroupMeta> = Object.fromEntries(
  EDGE_GROUPS.map((g) => [g.id, g]),
) as Record<EdgeGroup, EdgeGroupMeta>;

export function edgeGroup(kind: string): EdgeGroup {
  if (kind === "director" || kind === "officer" || kind === "ten_percent" || kind === "other_insider") {
    return "roles";
  }
  if (kind === "holds_13f") return "funds";
  if (kind === "holds_13dg") return "stakes";
  if (kind === "form_d_related") return "form_d";
  if (kind === "congress_trade") return "congress";
  return "relationships";
}

export function edgeGroupMeta(kind: string): EdgeGroupMeta {
  return GROUP_BY_ID[edgeGroup(kind)];
}

export function edgeKindLabel(kind: string): string {
  switch (kind) {
    case "officer":
      return "Officer";
    case "director":
      return "Director";
    case "ten_percent":
      return "10% owner";
    case "other_insider":
      return "Other insider";
    case "holds_13f":
      return "13F holding";
    case "holds_13dg":
      return "Schedule 13D/G";
    case "form_d_related":
      return "Form D related person";
    case "congress_trade":
      return "House trade report";
    case "relationship:joint_filer":
      return "Joint filer";
    case "relationship:group_member":
      return "13D/G group";
    case "relationship:co_reporter":
      return "Co-reporter";
    case "relationship:reports_for":
      return "13F family";
    default:
      return kind.startsWith("relationship:") ? "Relationship" : kind;
  }
}

export function edgeIsDirected(e: NetworkEdge): boolean {
  return e.kind === "relationship:reports_for" && e.label === "13F parent of";
}

export const NODE_KIND_META: Record<NetworkNodeKind, { label: string; colour: string; textClass: string }> = {
  company: { label: "Company", colour: "var(--s1)", textClass: "net-kind-company" },
  person: { label: "Person", colour: "var(--s2)", textClass: "net-kind-person" },
  fund: { label: "Fund / organisation", colour: "var(--s3)", textClass: "net-kind-fund" },
  official: { label: "Member of Congress", colour: "var(--s4)", textClass: "net-kind-official" },
};

export function nodeKindLabel(kind: NetworkNodeKind): string {
  return NODE_KIND_META[kind]?.label ?? kind;
}

export function nodeDisplayName(node: Pick<NetworkNode, "label" | "ticker">): string {
  return node.ticker ? `${node.ticker} · ${node.label}` : node.label;
}

export function nodeShortName(node: Pick<NetworkNode, "label" | "ticker">, maxChars: number): string {
  const raw = node.ticker ?? node.label;
  return fitLabel(raw, maxChars);
}

export function fitLabel(text: string, maxChars: number): string {
  if (maxChars <= 1) return text.slice(0, 1);
  if (text.length <= maxChars) return text;
  return `${text.slice(0, maxChars - 1).trimEnd()}…`;
}

/** Link to the node's own Company or Profile page. */
export function nodePageHref(node: Pick<NetworkNode, "id" | "cik">): string {
  if (node.cik !== null) return hashFor("/company", { cik: String(node.cik) });
  return hashFor("/lookup", { id: node.id });
}

/** Link to re-centre the Network page on this node. */
export function nodeNetworkHref(
  node: Pick<NetworkNode, "id" | "cik">,
  opts: { depth?: number; all_time?: boolean } = {},
): string {
  return hashFor("/network", {
    cik: node.cik !== null ? String(node.cik) : undefined,
    id: node.cik === null ? node.id : undefined,
    depth: opts.depth === 2 ? "2" : undefined,
    all_time: opts.all_time ? "1" : undefined,
  });
}

/** Counts of edges per filter group in the full graph. */
export function edgeGroupCounts(edges: readonly NetworkEdge[]): Record<EdgeGroup, number> {
  const counts: Record<EdgeGroup, number> = {
    roles: 0,
    funds: 0,
    stakes: 0,
    relationships: 0,
    form_d: 0,
    congress: 0,
  };
  for (const e of edges) {
    counts[edgeGroup(e.kind)] += 1;
  }
  return counts;
}

/** Filters edges by enabled groups and drops non-centre nodes left with no visible edge. */
export function filterNetwork(
  net: NetworkGraph,
  enabled: ReadonlySet<EdgeGroup>,
): { nodes: NetworkNode[]; edges: NetworkEdge[] } {
  const edges = net.edges.filter((e) => enabled.has(edgeGroup(e.kind)));
  const active = new Set<string>([net.center]);
  for (const e of edges) {
    active.add(e.from);
    active.add(e.to);
  }
  const nodes = net.nodes.filter((n) => active.has(n.id));
  return { nodes, edges };
}

// ---- Deterministic concentric graph layout --------------------------------

export interface PositionedNode {
  node: NetworkNode;
  x: number;
  y: number;
  r: number;
  angle: number;
  degree: number;
}

export interface PositionedEdge {
  edge: NetworkEdge;
  index: number;
  key: string;
  d: string;
  midX: number;
  midY: number;
  group: EdgeGroup;
  directed: boolean;
}

export interface NetworkLayout {
  width: number;
  height: number;
  nodes: PositionedNode[];
  edges: PositionedEdge[];
  byId: Map<string, PositionedNode>;
}

const TAU = Math.PI * 2;

function normAngle(a: number): number {
  let x = a % TAU;
  if (x < 0) x += TAU;
  return x;
}

/**
 * Circularly spaces angles so every consecutive pair on the ring is at least
 * `minGap` apart while keeping each item close to its desired angle.
 * Input `targets` must already be sorted ascending in `[0, 2π)`.
 */
export function relaxAngles(targets: readonly number[], minGap: number): number[] {
  const n = targets.length;
  if (n === 0) return [];
  if (n === 1) return [targets[0]!];
  const gap = Math.min(minGap, TAU / n);
  const angles = targets.slice();
  // A few Gauss-Seidel passes on the circle separate crowded sectors cleanly.
  for (let pass = 0; pass < 18; pass++) {
    for (let i = 0; i < n; i++) {
      const next = (i + 1) % n;
      let diff = angles[next]! - angles[i]!;
      if (next === 0) diff += TAU;
      if (diff < gap) {
        const push = (gap - diff) * 0.5;
        angles[i] = angles[i]! - push;
        angles[next] = angles[next]! + push;
      }
    }
    // Re-normalise while keeping order intact.
    const shift = Math.floor(angles[0]! / TAU) * TAU;
    if (shift !== 0) {
      for (let i = 0; i < n; i++) angles[i] = angles[i]! - shift;
    }
  }
  return angles.map(normAngle);
}

const GROUP_ORDER: Record<EdgeGroup, number> = {
  roles: 0,
  relationships: 1,
  stakes: 2,
  funds: 3,
  form_d: 4,
  congress: 5,
};

function nodeRadius(n: NetworkNode, degree: number, hasDepth2: boolean): number {
  if (n.depth === 0) return 24;
  const base = n.depth === 1 ? (hasDepth2 ? 12 : 14) : 8.5;
  const bonus = Math.min(6, Math.sqrt(Math.max(1, degree)) * 1.4);
  return Math.round((base + bonus) * 10) / 10;
}

export function layoutNetwork(
  nodes: readonly NetworkNode[],
  edges: readonly NetworkEdge[],
  centerId: string,
  width: number,
  height: number,
): NetworkLayout {
  const W = Math.max(360, width);
  const H = Math.max(360, height);
  const cx = W / 2;
  const cy = H / 2;

  const degree = new Map<string, number>();
  const incident = new Map<string, NetworkEdge[]>();
  for (const n of nodes) {
    degree.set(n.id, 0);
    incident.set(n.id, []);
  }
  for (const e of edges) {
    degree.set(e.from, (degree.get(e.from) ?? 0) + 1);
    degree.set(e.to, (degree.get(e.to) ?? 0) + 1);
    incident.get(e.from)?.push(e);
    incident.get(e.to)?.push(e);
  }

  const centerNode = nodes.find((n) => n.id === centerId || n.depth === 0) ?? null;
  const ring1 = nodes.filter((n) => n !== centerNode && n.depth === 1);
  const ring2 = nodes.filter((n) => n !== centerNode && n.depth >= 2);
  const hasDepth2 = ring2.length > 0;

  // Group depth-1 nodes by their strongest edge category to the centre so similar
  // connections form readable arcs.
  const rank1 = (n: NetworkNode): [number, number, string] => {
    const mine = incident.get(n.id) ?? [];
    const toCenter = mine.filter((e) => e.from === centerId || e.to === centerId);
    const pool = toCenter.length > 0 ? toCenter : mine;
    let bestGroup = 99;
    let bestWeight = 0;
    for (const e of pool) {
      const g = GROUP_ORDER[edgeGroup(e.kind)];
      if (g < bestGroup || (g === bestGroup && e.weight > bestWeight)) {
        bestGroup = g;
        bestWeight = e.weight;
      }
    }
    return [bestGroup, -bestWeight, n.label.toLowerCase()];
  };

  ring1.sort((a, b) => {
    const ra = rank1(a);
    const rb = rank1(b);
    return ra[0] - rb[0] || ra[1] - rb[1] || ra[2].localeCompare(rb[2]) || a.id.localeCompare(b.id);
  });

  const positioned: PositionedNode[] = [];
  const byId = new Map<string, PositionedNode>();
  const place = (node: NetworkNode, x: number, y: number, angle: number) => {
    const deg = degree.get(node.id) ?? 0;
    const p: PositionedNode = { node, x, y, r: nodeRadius(node, deg, hasDepth2), angle, degree: deg };
    positioned.push(p);
    byId.set(node.id, p);
  };

  if (centerNode) {
    place(centerNode, cx, cy, 0);
  }

  // Inner ring.
  const rx1 = hasDepth2 ? W * 0.23 : W * 0.36;
  const ry1 = hasDepth2 ? H * 0.23 : H * 0.36;
  const stagger1 = ring1.length > 26;
  ring1.forEach((n, i) => {
    const angle = normAngle(-Math.PI / 2 + (TAU * i) / Math.max(1, ring1.length));
    const radialScale = stagger1 ? (i % 2 === 0 ? 0.93 : 1.07) : 1;
    place(n, cx + Math.cos(angle) * rx1 * radialScale, cy + Math.sin(angle) * ry1 * radialScale, angle);
  });

  // Outer ring (depth 2): aim each node near the centroid of its depth-1 parents,
  // then circularly relax so nodes never stack.
  if (ring2.length > 0) {
    const wanted = ring2.map((n) => {
      const mine = incident.get(n.id) ?? [];
      let sx = 0;
      let sy = 0;
      let hits = 0;
      for (const e of mine) {
        const otherId = e.from === n.id ? e.to : e.from;
        const p = byId.get(otherId);
        if (p && p.node.depth === 1) {
          sx += Math.cos(p.angle);
          sy += Math.sin(p.angle);
          hits += 1;
        }
      }
      const target = hits > 0 ? normAngle(Math.atan2(sy, sx)) : 0;
      return { n, target };
    });
    wanted.sort((a, b) => a.target - b.target || a.n.label.localeCompare(b.n.label) || a.n.id.localeCompare(b.n.id));
    const minGap = (TAU / wanted.length) * 0.88;
    const finalAngles = relaxAngles(
      wanted.map((w) => w.target),
      minGap,
    );
    const rx2 = W * 0.42;
    const ry2 = H * 0.42;
    const stagger2 = wanted.length > 32;
    wanted.forEach((w, i) => {
      const angle = finalAngles[i]!;
      const scale = stagger2 ? (i % 2 === 0 ? 0.94 : 1.04) : 1;
      place(w.n, cx + Math.cos(angle) * rx2 * scale, cy + Math.sin(angle) * ry2 * scale, angle);
    });
  }

  // Group multi-edges between the same unordered pair so parallel edges bend apart.
  const pairGroups = new Map<string, number[]>();
  edges.forEach((e, idx) => {
    const pairKey = e.from < e.to ? `${e.from}|${e.to}` : `${e.to}|${e.from}`;
    const list = pairGroups.get(pairKey);
    if (list) list.push(idx);
    else pairGroups.set(pairKey, [idx]);
  });

  const positionedEdges: PositionedEdge[] = [];
  edges.forEach((edge, index) => {
    const a = byId.get(edge.from);
    const b = byId.get(edge.to);
    if (!a || !b) return;
    const pairKey = edge.from < edge.to ? `${edge.from}|${edge.to}` : `${edge.to}|${edge.from}`;
    const siblings = pairGroups.get(pairKey) ?? [index];
    const slot = siblings.indexOf(index);
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    const dist = Math.hypot(dx, dy) || 1;
    // Trim line ends slightly so arrowheads / strokes land cleanly on node borders.
    const startPad = a.r + 2;
    const endPad = b.r + (edgeIsDirected(edge) ? 6 : 2);
    const usable = Math.max(4, dist - startPad - endPad);
    const x1 = a.x + (dx / dist) * Math.min(startPad, dist * 0.4);
    const y1 = a.y + (dy / dist) * Math.min(startPad, dist * 0.4);
    const x2 = b.x - (dx / dist) * Math.min(endPad, dist * 0.4);
    const y2 = b.y - (dy / dist) * Math.min(endPad, dist * 0.4);
    const mx = (x1 + x2) / 2;
    const my = (y1 + y2) / 2;

    let d: string;
    let midX = mx;
    let midY = my;

    if (siblings.length > 1) {
      // Canonical normal based on unordered pair so opposite-direction edges still fan apart.
      const sign = edge.from < edge.to ? 1 : -1;
      const nx = (-dy / dist) * sign;
      const ny = (dx / dist) * sign;
      const offset = (slot - (siblings.length - 1) / 2) * Math.min(34, Math.max(18, usable * 0.18));
      const qx = mx + nx * offset;
      const qy = my + ny * offset;
      d = `M ${x1.toFixed(1)} ${y1.toFixed(1)} Q ${qx.toFixed(1)} ${qy.toFixed(1)} ${x2.toFixed(1)} ${y2.toFixed(1)}`;
      midX = 0.25 * x1 + 0.5 * qx + 0.25 * x2;
      midY = 0.25 * y1 + 0.5 * qy + 0.25 * y2;
    } else if (a.node.depth > 0 && b.node.depth > 0 && a.node.depth === b.node.depth) {
      // Slight gentle arc on same-ring chords so they don't pass dead-centre through the hub.
      const toCenterDist = Math.hypot(mx - cx, my - cy);
      if (toCenterDist < 42) {
        const nx = -dy / dist;
        const ny = dx / dist;
        const qx = mx + nx * 28;
        const qy = my + ny * 28;
        d = `M ${x1.toFixed(1)} ${y1.toFixed(1)} Q ${qx.toFixed(1)} ${qy.toFixed(1)} ${x2.toFixed(1)} ${y2.toFixed(1)}`;
        midX = 0.25 * x1 + 0.5 * qx + 0.25 * x2;
        midY = 0.25 * y1 + 0.5 * qy + 0.25 * y2;
      } else {
        d = `M ${x1.toFixed(1)} ${y1.toFixed(1)} L ${x2.toFixed(1)} ${y2.toFixed(1)}`;
      }
    } else {
      d = `M ${x1.toFixed(1)} ${y1.toFixed(1)} L ${x2.toFixed(1)} ${y2.toFixed(1)}`;
    }

    positionedEdges.push({
      edge,
      index,
      key: `${edge.from}|${edge.to}|${edge.kind}|${index}`,
      d,
      midX,
      midY,
      group: edgeGroup(edge.kind),
      directed: edgeIsDirected(edge),
    });
  });

  return { width: W, height: H, nodes: positioned, edges: positionedEdges, byId };
}

/** Plain summary sentence for a network graph header. */
export function networkSummary(net: NetworkGraph): string {
  const n = net.nodes.length;
  const e = net.edges.length;
  const scope = net.all_time ? "all years on file" : "the last 3 years (Form D: 5 years)";
  const hops = net.depth === 2 ? "2 hops" : "1 hop";
  const parts = [
    `${count(n)} node${n === 1 ? "" : "s"} and ${count(e)} connection${e === 1 ? "" : "s"} within ${hops}, covering ${scope}.`,
  ];
  if (net.period_13f) {
    parts.push(`13F holdings from the quarter ended ${net.period_13f}.`);
  }
  if (net.truncated > 0) {
    parts.push(
      `${count(net.truncated)} additional connection${net.truncated === 1 ? "" : "s"} were left out by the per-node cap${
        net.node_limit_hit ? " and 120-node limit" : ""
      }.`,
    );
  }
  return parts.join(" ");
}

/** Plain summary sentence for a company's board interlocks card. */
export function interlocksSummary(data: InterlocksData): string {
  const people = data.board_people;
  const cos = data.companies.length;
  const shared = new Set(data.companies.flatMap((c) => c.people.map((p) => p.investor_id))).size;
  if (cos === 0) {
    return `${count(people)} current director${people === 1 ? "" : "s"} or officer${people === 1 ? "" : "s"} on Forms 3/4/5 in the last 18 months; none is reported as a director or officer at another company in the same window.`;
  }
  return `${count(shared)} of ${displayName(data.name)}'s ${count(people)} current director${people === 1 ? "" : "s"} and officer${
    people === 1 ? "" : "s"
  } also sit as director or officer at ${count(cos)} other compan${cos === 1 ? "y" : "ies"} (Forms 3/4/5 filed in the last 18 months up to ${data.as_of}).`;
}
