// Pure helpers for the Funds pages: what lives in the address, and the words
// for one change or one gap. Facts from 13F reports only; nothing here says why
// a manager traded, or that anyone should.

import type { CompareFilter, CompareRow, Comparison, MoveKind, MovesFilter, MoveQuarter } from "./api";
import { count, money } from "./format";
import { pct, quarterName } from "./holdingsText";

export const MOVE_KINDS: { id: MoveKind; label: string }[] = [
  { id: "new", label: "New" },
  { id: "added", label: "Added" },
  { id: "trimmed", label: "Trimmed" },
  { id: "closed", label: "Closed" },
  { id: "unchanged", label: "Unchanged" },
  { id: "not_comparable", label: "Cannot compare" },
];

const KIND_IDS: string[] = MOVE_KINDS.map((k) => k.id);
const DATE = /^\d{4}-\d{2}-\d{2}$/;
const COMPARE_SORTS = ["size", "traded", "value_from", "value_to", "value_change", "share_change", "company"];

export function kindLabelOf(kind: MoveKind): string {
  return MOVE_KINDS.find((k) => k.id === kind)?.label ?? kind;
}

/** `"new,closed"` -> `["new","closed"]`: known kinds only, once each, in display order. */
export function kindList(kind: string): MoveKind[] {
  const asked = kind.split(",").map((x) => x.trim());
  return MOVE_KINDS.filter((k) => asked.includes(k.id)).map((k) => k.id);
}

export function toggleKindParam(kind: string, id: MoveKind): string {
  const now = kindList(kind);
  const next = now.includes(id) ? now.filter((k) => k !== id) : [...now, id];
  return KIND_IDS.filter((k) => next.includes(k as MoveKind)).join(",");
}

export interface CompareParams {
  cik: string;
  from: string;
  to: string;
  kind: string;
  q: string;
  sort: string;
  order: string;
}

/** The checked part of an address: malformed values are dropped, so the server never gets them. */
export function cleanCompareParams(raw: Record<string, string | undefined>): CompareParams {
  const date = (v: string | undefined) => (v && DATE.test(v) ? v : "");
  const sort = raw.sort && COMPARE_SORTS.includes(raw.sort) && raw.sort !== "size" ? raw.sort : "";
  return {
    cik: /^[1-9]\d{0,9}$/.test(raw.cik ?? "") ? (raw.cik as string) : "",
    from: date(raw.from),
    to: date(raw.to),
    kind: kindList(raw.kind ?? "").join(","),
    q: (raw.q ?? "").slice(0, 100),
    sort,
    order: raw.order === "asc" || raw.order === "desc" ? raw.order : "",
  };
}

export function compareFilter(p: CompareParams, page: number, pageSize: number): CompareFilter {
  return {
    cik: Number(p.cik),
    from: p.from || undefined,
    to: p.to || undefined,
    kind: p.kind || undefined,
    q: p.q.trim() || undefined,
    sort: p.sort || undefined,
    order: p.order || undefined,
    limit: pageSize,
    offset: page * pageSize,
  };
}

/** The order a column is in when nothing says otherwise: names from A, figures from the largest. */
export const defaultOrder = (sort: string): "asc" | "desc" => (sort === "company" ? "asc" : "desc");

/** Clicking a heading: that column in its usual order, or the other way round if it is already sorted by it. */
export function nextSort(p: { sort: string; order: string }, column: string): { sort: string; order: string } {
  const current = p.sort || "size";
  const order = p.order || defaultOrder(current);
  const sort = column === "size" ? "" : column;
  if (current !== column) return { sort, order: "" };
  return { sort, order: order === "asc" ? "desc" : "asc" };
}

/** `4` -> `4-for-1 split`, `0.1` -> `1-for-10 reverse split`, `1.5` -> `3-for-2 split`. */
export function splitText(factor: number): string {
  if (factor === 1.5) return "3-for-2 split";
  return factor > 1 ? `${round(factor)}-for-1 split` : `1-for-${round(1 / factor)} reverse split`;
}

const round = (x: number) => (Math.abs(x - Math.round(x)) < 0.01 ? String(Math.round(x)) : x.toFixed(2));

/** `+25%`, `-3.4%`; nothing when there is no earlier share count to measure against. */
export function shareChangeText(p: number | null): string {
  if (p === null || !Number.isFinite(p)) return "";
  if (Math.abs(p) < 0.5) return "0%";
  const a = Math.abs(p);
  const text = a >= 1000 ? Math.round(a).toLocaleString("en-US") : a.toFixed(a < 10 ? 1 : 0);
  return `${p > 0 ? "+" : "-"}${text}%`;
}

/** `+$1.20M`, `-$56.8K`. */
export function signedMoney(v: number): string {
  return v > 0 ? `+${money(v)}` : money(v);
}

/** Green for bought, red for sold; nothing for unchanged or not comparable. */
export function changeClass(kind: MoveKind): string {
  return kind === "new" || kind === "added" ? "chg buy" : kind === "trimmed" || kind === "closed" ? "chg sell" : "chg";
}

/** What a row needs said beside its class. */
export function rowNotes(r: Pick<CompareRow, "class_before" | "split_factor" | "matched_by_name">): string[] {
  const out: string[] = [];
  if (r.split_factor !== null) out.push(`${splitText(r.split_factor)}: change measured after it`);
  if (r.class_before !== null) out.push(`class written "${r.class_before}" before`);
  if (r.matched_by_name) out.push("company matched by name: one report's line carried no link");
  return out;
}

/** Why nothing is compared, in a sentence. */
export function problemText(c: Pick<Comparison, "problem" | "from" | "to" | "missing">): string {
  const q = (d: string | null) => (d ? quarterName(d) : "the earlier quarter");
  switch (c.problem) {
    case "one_quarter":
      return "Only one quarter of this manager's holdings is loaded, so there is no earlier report to compare with.";
    case "no_earlier_report":
      return `No earlier report: nothing is loaded from this manager for ${q(c.from)}. That does not mean they held nothing then, so nothing is counted as new.`;
    case "no_later_report":
      return `Nothing is loaded from this manager for ${q(c.to)}. That does not mean they sold everything.`;
    case "wrong_order":
      return "The first quarter must be earlier than the second. Pick an earlier quarter under From, or a later one under To.";
    case "gap":
      return `There is a gap: no holdings report for ${c.missing.map(quarterName).join(", ")}. Quarters are not compared across a gap; pick two with a report for every quarter between them.`;
    default:
      return "";
  }
}

export interface MovesParams {
  view: "companies" | "positions";
  period: string;
  kind: string;
  by: string;
  min_managers: string;
  min_value: string;
}

export function cleanMovesParams(raw: Record<string, string | undefined>): MovesParams {
  const view = raw.view === "positions" ? "positions" : "companies";
  const kinds = view === "positions" ? ["new", "added"] : ["new", "added", "trimmed", "closed"];
  const num = (v: string | undefined, re: RegExp) => ((v ?? "").trim().match(re) ? (v as string).trim() : "");
  return {
    view,
    period: raw.period && DATE.test(raw.period) ? raw.period : "",
    kind: raw.kind && kinds.includes(raw.kind) && raw.kind !== "new" ? raw.kind : "",
    by: raw.by === "value" && view === "companies" ? "value" : "",
    min_managers: view === "companies" ? num(raw.min_managers, /^\d{1,5}$/) : "",
    min_value: num(raw.min_value, /^\d+(\.\d+)?(e\d+)?$/i),
  };
}

export function movesFilter(p: MovesParams, page: number, pageSize: number): MovesFilter {
  return {
    period: p.period || undefined,
    kind: p.kind || undefined,
    by: p.by || undefined,
    min_managers: p.min_managers || undefined,
    min_value: p.min_value || undefined,
    limit: pageSize,
    offset: page * pageSize,
  };
}

/** What the lists of a quarter count and leave out. */
export function countedText(q: MoveQuarter): string {
  const total = q.linked_value_usd + q.unlinked_value_usd;
  const unlinked = total > 0 ? (q.unlinked_value_usd / total) * 100 : 0;
  return (
    `Counted: the ${count(q.managers_both)} managers that filed holdings for both ${q.prev_period} and ${q.period}. ` +
    `Left out: ${count(q.managers_only_now)} that reported only the later quarter and ` +
    `${count(q.managers_only_prev)} only the earlier one; securities linked to no company ` +
    `(${count(q.unlinked_positions)} positions, ${money(q.unlinked_value_usd)}, ${pct(unlinked)} of the value); ` +
    `and ${count(q.suspect_left_out)} manager-company pairs with a share count that cannot be right.` +
    (q.matched_by_name > 0
      ? ` ${count(q.matched_by_name)} positions whose company link was missing in one quarter were matched to it by name.`
      : "")
  );
}
