// Plain-words helpers for the Studies page: how to read one figure, and a
// small renderer for the spec text (paragraphs, bullet lists, tables).

import type { StudyFigure } from "./api";

export type Reading = "finding" | "concentrated" | "too_few" | "within_chance" | "none";

/** The one word the page puts next to a figure; the server already applied the study's rule. */
export function reading(f: StudyFigure): Reading {
  if (f.measured === 0 || f.median_m === null) return "none";
  if (f.m === null) return "too_few";
  if (f.finding) return "finding";
  if (f.concentrated) return "concentrated";
  return "within_chance";
}

/** Cases a scenario added to a group: its measured count minus the base figure's. */
export function addedCases(base: StudyFigure[], f: StudyFigure): number | null {
  if (f.kind !== "group") return null;
  const b = base.find((x) => x.kind === f.kind && x.grp === f.grp && x.horizon === f.horizon);
  return b ? Math.max(0, f.measured - b.measured) : null;
}

const leavesOutZero = (f: StudyFigure) => f.m !== null && (f.m[2] > 0 || f.m[3] < 0);

/** Method 4: the scenario's adjusted range and the base figure's disagree about leaving out zero. */
export function sensitiveToDelistings(base: StudyFigure[], f: StudyFigure): boolean {
  const b = base.find((x) => x.kind === f.kind && x.grp === f.grp && x.horizon === f.horizon);
  return b !== undefined && leavesOutZero(b) !== leavesOutZero(f);
}

export const READING_TEXT: Record<Reading, string> = {
  finding: "Differs by more than chance allows",
  concentrated: "Differs, but one cluster leads it: not a finding",
  too_few: "Too few to read",
  within_chance: "Within chance",
  none: "Nothing measured",
};

/** `0.123` -> `+12.3%` (never `-0.0%`); null -> `–`. */
export function signed(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return "–";
  const t = (v * 100).toFixed(1);
  if (Number(t) === 0) return "0.0%";
  return `${v > 0 ? "+" : ""}${t}%`;
}

export const sharePct = (v: number | null | undefined) =>
  v === null || v === undefined || !Number.isFinite(v) ? "–" : `${(v * 100).toFixed(1)}%`;

/** A readable name for a group key (`ten_percent_owner` -> `ten percent owner`). */
export const groupLabel = (g: string) => g.replace(/_/g, " ");

export type Block =
  | { kind: "p"; text: string }
  | { kind: "list"; items: string[] }
  | { kind: "table"; head: string[]; rows: string[][] };

const cells = (line: string) =>
  line
    .trim()
    .replace(/^\|/, "")
    .replace(/\|$/, "")
    .split(/(?<!\\)\|/)
    .map((c) => c.replace(/\\\|/g, "|").trim());

/** Splits a spec section into paragraphs, bullet or numbered lists, and tables. */
export function blocks(text: string): Block[] {
  const out: Block[] = [];
  const lines = text.replace(/\r/g, "").split("\n");
  let para: string[] = [];
  const flush = () => {
    if (para.length) out.push({ kind: "p", text: para.join(" ") });
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    if (!line.trim()) {
      flush();
    } else if (line.trim().startsWith("|")) {
      flush();
      const tbl: string[] = [];
      while (i < lines.length && lines[i]!.trim().startsWith("|")) tbl.push(lines[i++]!);
      i--;
      const rows = tbl.filter((l) => !/^\s*\|[\s:|-]+\|\s*$/.test(l)).map(cells);
      if (rows.length) out.push({ kind: "table", head: rows[0]!, rows: rows.slice(1) });
    } else if (/^\s*([*-]|\d+\.)\s+/.test(line)) {
      flush();
      const items: string[] = [];
      while (i < lines.length && lines[i]!.trim()) {
        const l = lines[i]!;
        if (/^\s*([*-]|\d+\.)\s+/.test(l)) items.push(l.replace(/^\s*([*-]|\d+\.)\s+/, ""));
        else if (items.length) items[items.length - 1] += " " + l.trim();
        else break;
        i++;
      }
      i--;
      out.push({ kind: "list", items });
    } else {
      para.push(line.trim());
    }
  }
  flush();
  return out;
}

export type Span = { kind: "text" | "code" | "strong"; text: string };

/** Splits inline markup: `code` and **bold**. Everything else is plain text. */
export function spans(text: string): Span[] {
  const out: Span[] = [];
  const re = /`([^`]+)`|\*\*([^*]+)\*\*/g;
  let last = 0;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    if (m.index > last) out.push({ kind: "text", text: text.slice(last, m.index) });
    out.push(m[1] !== undefined ? { kind: "code", text: m[1] } : { kind: "strong", text: m[2]! });
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push({ kind: "text", text: text.slice(last) });
  return out;
}
