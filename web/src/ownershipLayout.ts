// Pure logic behind the ownership map: who owns how much of a company (from
// every filing kind at once), a squarified treemap, and the radial web layout.
// No DOM here, so it is unit-tested in ownershipLayout.test.ts.
import type { HolderLine } from "./api";

/** How a holder line is drawn: the strongest filing kind it has. */
export type HolderKind = "activist" | "insider" | "stake" | "fund";
export type SliceKind = HolderKind | "other_funds" | "unnamed";

export const KIND_ORDER: SliceKind[] = ["fund", "other_funds", "insider", "activist", "stake", "unnamed"];

export const KIND_LABEL: Record<SliceKind, string> = {
  fund: "Investment managers (13F)",
  other_funds: "All other 13F managers",
  insider: "Insiders (Forms 3/4/5)",
  activist: "Active stakes (13D)",
  stake: "Passive stakes over 5% (13G)",
  unnamed: "Not named in any filing",
};

/** CSS colour per kind: chart mark colours only (never text). */
export const KIND_COLOUR: Record<SliceKind, string> = {
  fund: "var(--s1)",
  other_funds: "var(--s1)",
  insider: "var(--s3)",
  activist: "var(--s2)",
  stake: "var(--s4)",
  unnamed: "var(--axis)",
};

/** 13D (wants a say) beats an insider role, which beats a 13G, which beats a 13F. */
export function holderKind(l: Pick<HolderLine, "sources">): HolderKind {
  const kinds = new Set(l.sources.map((s) => s.kind));
  if (kinds.has("13d")) return "activist";
  if (kinds.has("form4")) return "insider";
  if (kinds.has("13g")) return "stake";
  return "fund";
}

export interface Slice {
  key: string;
  kind: SliceKind;
  name: string;
  shares: number;
  /** Percent of the base (shares outstanding, or the filings' sum when that is larger). */
  pct: number;
  /** For links: the holder's SEC number, when known. */
  cik: number | null;
  /** Holder lines folded into this slice (other_funds: managers). */
  members: number;
  line: HolderLine | null;
}

export interface Breakdown {
  slices: Slice[];
  /** Shares outstanding, or the filings' sum when no count is known or the sum is larger. */
  base: number;
  outstanding: number | null;
  /** The filings add up to more than the shares outstanding (lent shares are reported twice). */
  over: boolean;
  /** Filings' sum as a percent of shares outstanding, when known. */
  namedPct: number | null;
  byKind: { kind: SliceKind; shares: number; pct: number; count: number }[];
}

/**
 * One slice per named holder line, then every 13F manager not listed folded into
 * one slice, then what no filing names (retail, small funds, foreign holders).
 * `funds13f` is the 13F total of every manager (CompanyHolders), `managers` their count.
 */
export function ownershipBreakdown(
  lines: HolderLine[],
  funds13f: { shares: number; managers: number } | null,
  outstanding: number | null,
): Breakdown {
  const slices: Slice[] = [];
  let listed13f = 0;
  let listedManagers = 0;
  lines.forEach((l, i) => {
    if (!(l.shares > 0)) return;
    const f = l.sources.find((s) => s.kind === "13f");
    if (f) {
      listed13f += f.shares ?? 0;
      listedManagers += 1;
    }
    slices.push({
      key: `h${i}`,
      kind: holderKind(l),
      name: l.name,
      shares: l.shares,
      pct: 0,
      cik: l.ciks[0] ?? null,
      members: 1,
      line: l,
    });
  });
  if (funds13f) {
    const rest = funds13f.shares - listed13f;
    const restManagers = Math.max(0, funds13f.managers - listedManagers);
    if (rest > 0 && restManagers > 0) {
      slices.push({
        key: "other_funds",
        kind: "other_funds",
        name: `${restManagers.toLocaleString("en-US")} other managers`,
        shares: rest,
        pct: 0,
        cik: null,
        members: restManagers,
        line: null,
      });
    }
  }
  const named = slices.reduce((a, s) => a + s.shares, 0);
  const out = outstanding && outstanding > 0 ? outstanding : null;
  const over = out !== null && named > out;
  const base = out !== null && !over ? out : named;
  if (out !== null && !over && out - named > 0) {
    slices.push({
      key: "unnamed",
      kind: "unnamed",
      name: "Not named in any filing",
      shares: out - named,
      pct: 0,
      cik: null,
      members: 0,
      line: null,
    });
  }
  for (const s of slices) s.pct = base > 0 ? (s.shares / base) * 100 : 0;
  const byKind = KIND_ORDER.map((kind) => {
    const of = slices.filter((s) => s.kind === kind);
    const shares = of.reduce((a, s) => a + s.shares, 0);
    return { kind, shares, pct: base > 0 ? (shares / base) * 100 : 0, count: of.reduce((a, s) => a + s.members, 0) };
  }).filter((k) => k.shares > 0);
  return { slices, base, outstanding: out, over, namedPct: out ? (named / out) * 100 : null, byKind };
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

function worst(areas: number[], side: number): number {
  const s = areas.reduce((a, b) => a + b, 0);
  const max = Math.max(...areas);
  const min = Math.min(...areas);
  const s2 = s * s;
  const side2 = side * side;
  return Math.max((side2 * max) / s2, s2 / (side2 * min));
}

/**
 * Squarified treemap (Bruls, Huizing, van Wijk): areas proportional to `value`,
 * tiles as close to square as the order allows. Largest first unless `keepOrder`.
 */
export function squarify<T extends { value: number }>(items: T[], r: Rect, keepOrder = false): (T & { rect: Rect })[] {
  const list = items.filter((i) => i.value > 0);
  if (!keepOrder) list.sort((a, b) => b.value - a.value);
  const total = list.reduce((a, i) => a + i.value, 0);
  if (!(total > 0) || r.w <= 0 || r.h <= 0) return [];
  const scale = (r.w * r.h) / total;
  const out: (T & { rect: Rect })[] = [];
  let rect = { ...r };
  let i = 0;
  while (i < list.length) {
    const side = Math.min(rect.w, rect.h);
    const row = [list[i]!];
    const areas = [list[i]!.value * scale];
    let best = worst(areas, side);
    let j = i + 1;
    while (j < list.length) {
      const next = [...areas, list[j]!.value * scale];
      const w = worst(next, side);
      if (w > best) break;
      row.push(list[j]!);
      areas.push(list[j]!.value * scale);
      best = w;
      j += 1;
    }
    const rowArea = areas.reduce((a, b) => a + b, 0);
    const last = j >= list.length;
    if (rect.w >= rect.h) {
      const cw = last ? rect.w : rowArea / rect.h;
      let y = rect.y;
      row.forEach((it, k) => {
        const h = k === row.length - 1 ? rect.y + rect.h - y : areas[k]! / cw;
        out.push({ ...it, rect: { x: rect.x, y, w: cw, h } });
        y += h;
      });
      rect = { x: rect.x + cw, y: rect.y, w: rect.w - cw, h: rect.h };
    } else {
      const rh = last ? rect.h : rowArea / rect.w;
      let x = rect.x;
      row.forEach((it, k) => {
        const w = k === row.length - 1 ? rect.x + rect.w - x : areas[k]! / rh;
        out.push({ ...it, rect: { x, y: rect.y, w, h: rh } });
        x += w;
      });
      rect = { x: rect.x, y: rect.y + rh, w: rect.w, h: rect.h - rh };
    }
    i = j;
  }
  return out;
}

export interface Tile {
  slice: Slice;
  rect: Rect;
}
export interface GroupTile {
  kind: SliceKind;
  pct: number;
  rect: Rect;
}

/** Kinds first (as blocks), then holders inside each block. */
export function nestedTreemap(b: Breakdown, r: Rect, pad = 3): { groups: GroupTile[]; tiles: Tile[] } {
  const groups = squarify(
    KIND_GROUPS.map((g) => {
      const of = b.slices.filter((s) => g.kinds.includes(s.kind));
      return { kind: g.kinds[0]!, of, value: of.reduce((a, s) => a + s.shares, 0) };
    }),
    r,
  );
  const tiles: Tile[] = [];
  const out: GroupTile[] = [];
  for (const g of groups) {
    out.push({ kind: g.kind, pct: b.base > 0 ? (g.value / b.base) * 100 : 0, rect: g.rect });
    const inner = {
      x: g.rect.x + pad,
      y: g.rect.y + pad,
      w: Math.max(0, g.rect.w - 2 * pad),
      h: Math.max(0, g.rect.h - 2 * pad),
    };
    // Named holders largest first; the folded "other managers" last so it sits at the edge.
    const named = g.of.filter((s) => s.kind !== "other_funds").sort((a, c) => c.shares - a.shares);
    const rest = g.of.filter((s) => s.kind === "other_funds");
    for (const t of squarify([...named, ...rest].map((s) => ({ s, value: s.shares })), inner, true)) {
      tiles.push({ slice: t.s, rect: t.rect });
    }
  }
  return { groups: out, tiles };
}

const KIND_GROUPS: { kinds: SliceKind[] }[] = [
  { kinds: ["fund", "other_funds"] },
  { kinds: ["insider"] },
  { kinds: ["activist"] },
  { kinds: ["stake"] },
  { kinds: ["unnamed"] },
];

export interface WebNode {
  slice: Slice;
  x: number;
  y: number;
  r: number;
  angle: number;
}

/**
 * Holders on an ellipse around the company, grouped by kind with a gap between
 * kinds; circle area proportional to the stake.
 */
export function radialWeb(
  slices: Slice[],
  centre: { x: number; y: number },
  radius: { x: number; y: number },
  maxR: number,
  minR = 5,
): WebNode[] {
  const named = slices.filter((s) => s.line !== null);
  const order: HolderKind[] = ["fund", "insider", "activist", "stake"];
  const groups = order.map((k) => named.filter((s) => s.kind === k).sort((a, b) => b.shares - a.shares)).filter((g) => g.length > 0);
  const n = named.length;
  if (n === 0) return [];
  const gap = groups.length > 1 ? 0.6 : 0;
  const step = (2 * Math.PI) / (n + gap * groups.length);
  const top = Math.max(...named.map((s) => s.shares));
  const nodes: WebNode[] = [];
  let a = -Math.PI / 2;
  for (const g of groups) {
    for (const s of g) {
      const r = Math.max(minR, maxR * Math.sqrt(s.shares / top));
      nodes.push({ slice: s, angle: a, r, x: centre.x + radius.x * Math.cos(a), y: centre.y + radius.y * Math.sin(a) });
      a += step;
    }
    a += step * gap;
  }
  return nodes;
}

/** Points spread on an arc centred on `angle`, for a holder's other holdings. */
export function arcPoints(
  centre: { x: number; y: number },
  radius: { x: number; y: number },
  angle: number,
  count: number,
  spread = 0.9,
): { x: number; y: number; angle: number }[] {
  if (count <= 0) return [];
  const pts: { x: number; y: number; angle: number }[] = [];
  for (let i = 0; i < count; i++) {
    const a = count === 1 ? angle : angle - spread / 2 + (spread * i) / (count - 1);
    pts.push({ x: centre.x + radius.x * Math.cos(a), y: centre.y + radius.y * Math.sin(a), angle: a });
  }
  return pts;
}

/** Shortens a name to fit about `chars` characters. */
export function fitName(name: string, chars: number): string {
  if (chars < 3) return "";
  if (name.length <= chars) return name;
  return `${name.slice(0, Math.max(1, chars - 1)).trimEnd()}…`;
}
