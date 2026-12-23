import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { CountsResponse, FlowResponse } from "./api";
import { GROUPS } from "./digestText";
import { count, money, monthOf, ruleFamily } from "./format";

/** A round number at or above `v`, for the top of an axis. */
export function niceMax(v: number): number {
  if (!(v > 0)) return 1;
  const p = Math.pow(10, Math.floor(Math.log10(v)));
  for (const m of [1, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10]) if (m * p >= v) return m * p;
  return 10 * p;
}

/** Every month from `from` to `to` (`YYYY-MM`), both included. */
export function monthsBetween(from: string, to: string): string[] {
  let [y, m] = from.split("-").map(Number) as [number, number];
  const out: string[] = [];
  for (;;) {
    const month = `${y}-${String(m).padStart(2, "0")}`;
    if (month > to) return out;
    out.push(month);
    m += 1;
    if (m > 12) {
      m = 1;
      y += 1;
    }
  }
}

/**
 * Buying and selling per month, summed from the daily flow. Months without a
 * trade are zero rows, not left out: bars side by side must be months apart by one.
 */
export function monthlyFlow(flow: FlowResponse) {
  const by = new Map<string, { buy: number; sell: number }>();
  for (const d of flow.days) {
    const m = monthOf(d.day);
    const e = by.get(m) ?? { buy: 0, sell: 0 };
    e.buy += d.buy_value;
    e.sell += d.sell_value;
    by.set(m, e);
  }
  const seen = [...by.keys()].sort();
  if (seen.length === 0) return [];
  return monthsBetween(seen[0]!, seen[seen.length - 1]!).map((month) => ({
    month,
    ...(by.get(month) ?? { buy: 0, sell: 0 }),
  }));
}

/** Events per month by rule family. */
export function monthlyEvents(c: CountsResponse) {
  const by = new Map<string, Map<string, number>>();
  for (const r of c.counts) {
    const m = monthOf(r.day);
    const fam = ruleFamily(r.rule_id);
    const row = by.get(m) ?? new Map<string, number>();
    row.set(fam, (row.get(fam) ?? 0) + r.events);
    by.set(m, row);
  }
  return [...by.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([month, row]) => ({ month, row }));
}

/** The months to show for a range: everything, or the last `years` years. */
export function inRange<T extends { month: string }>(rows: T[], years: number | null): T[] {
  if (years === null || rows.length === 0) return rows;
  const last = rows[rows.length - 1]!.month;
  const [y, m] = last.split("-").map(Number) as [number, number];
  const from = `${y - years}-${String(m).padStart(2, "0")}`;
  return rows.filter((r) => r.month > from);
}

/** `$40B`, `$2.5B`, `$750M`, `$12K`: axis labels, one decimal at most. */
export function shortMoney(v: number): string {
  const a = Math.abs(v);
  const one = (x: number) => (Number.isInteger(x) ? String(x) : x.toFixed(1).replace(/\.0$/, ""));
  if (a >= 1e12) return `$${one(v / 1e12)}T`;
  if (a >= 1e9) return `$${one(v / 1e9)}B`;
  if (a >= 1e6) return `$${one(v / 1e6)}M`;
  if (a >= 1e3) return `$${one(v / 1e3)}K`;
  return `$${Math.round(v)}`;
}

/** `5,000` -> `5K`, `12,500` -> `12.5K`, `300` -> `300`: axis labels for counts. */
export function shortCount(v: number): string {
  if (Math.abs(v) >= 1e3) return `${(v / 1e3).toFixed(1).replace(/\.0$/, "")}K`;
  return String(Math.round(v));
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** `2026-11` -> `Nov 2026`. */
export function monthName(month: string): string {
  const [y, m] = month.split("-");
  return `${MONTHS[Number(m) - 1] ?? m} ${y}`;
}

/** Whether `day` (`YYYY-MM-DD`) is before the last day of its month. */
export function monthUnfinished(day: string): boolean {
  const [y, m, d] = day.split("-").map(Number) as [number, number, number];
  const last = new Date(Date.UTC(y, m, 0)).getUTCDate();
  return d < last;
}

export interface FlowSummary {
  month: string;
  buy: number;
  sell: number;
  /** Means over the 12 months before `month` (fewer if the data is shorter). */
  avgBuy: number;
  avgSell: number;
}

/**
 * The last complete month against the 12 before it. `through` is the last day
 * of data: when its month is unfinished, the month before is the one summed.
 */
export function flowSummary(
  months: { month: string; buy: number; sell: number }[],
  through: string | null,
): FlowSummary | null {
  let i = months.length - 1;
  if (i >= 0 && through && months[i]!.month === monthOf(through) && monthUnfinished(through)) i--;
  if (i < 1) return null;
  const last = months[i]!;
  const before = months.slice(Math.max(0, i - 12), i);
  const mean = (xs: number[]) => xs.reduce((a, b) => a + b, 0) / xs.length;
  return {
    month: last.month,
    buy: last.buy,
    sell: last.sell,
    avgBuy: mean(before.map((m) => m.buy)),
    avgSell: mean(before.map((m) => m.sell)),
  };
}

/** Which month labels fit on an axis of this width: years on long ranges, every few months on short ones. */
export function axisMonths(months: string[], width: number): Set<number> {
  const out = new Set<number>();
  if (months.length === 0) return out;
  const step = width / months.length;
  const longRange = months.length > 24;
  const minGap = longRange ? 40 : 56;
  let lastX = -Infinity;
  months.forEach((m, i) => {
    const candidate = longRange ? m.endsWith("-01") : (Number(m.slice(5)) - 1) % 3 === 0;
    const x = step * (i + 0.5);
    if (candidate && x - lastX >= minGap) {
      out.add(i);
      lastX = x;
    }
  });
  return out;
}

/**
 * The month a key moves to in a chart: arrows step, Home and End jump, Escape
 * leaves. `undefined` means the key is not the chart's.
 */
export function stepMonth(current: number | null, key: string, n: number): number | null | undefined {
  if (n === 0) return undefined;
  switch (key) {
    case "ArrowRight":
      return current === null ? n - 1 : Math.min(n - 1, current + 1);
    case "ArrowLeft":
      return current === null ? n - 1 : Math.max(0, current - 1);
    case "Home":
      return 0;
    case "End":
      return n - 1;
    case "Escape":
      return null;
    default:
      return undefined;
  }
}

/** The width of an element, kept up to date, so text in a chart stays its real size. */
export function useWidth<T extends HTMLElement>(fallback = 640) {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(fallback);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => setWidth(Math.max(240, Math.round(el.getBoundingClientRect().width)));
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, width] as const;
}

export interface Panel {
  label: string;
  color: string;
  values: number[];
  /** Axis labels. */
  axis: (v: number) => string;
  /** Tooltip and table values. */
  value: (v: number) => string;
}

const LEFT = 52;
const RIGHT = 8;
const PANEL_TITLE = 30;
const AXIS_H = 20;

/** A bar with rounded top corners, sitting on the baseline. */
function barPath(x: number, base: number, w: number, h: number): string {
  if (h <= 0) return "";
  const r = Math.min(3, w / 2, h);
  const y = base - h;
  return `M${x},${base}V${y + r}Q${x},${y} ${x + r},${y}H${x + w - r}Q${x + w},${y} ${x + w},${y + r}V${base}Z`;
}

/**
 * Bars per month in one or more panels that share the time axis, each panel
 * on its own scale (two charts, not two axes on one). One hover shows every
 * panel's value for that month; a table view lists them all.
 */
export function MonthPanels({
  months,
  panels,
  panelHeight = 110,
  unfinished = false,
  label,
  tableTitle = "Month",
}: {
  months: string[];
  panels: Panel[];
  panelHeight?: number;
  /** The last month is not over yet: drawn lighter and said in the hover. */
  unfinished?: boolean;
  label: string;
  tableTitle?: string;
}) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  // Keyboard moves are read out; pointer moves are not (they would talk over everything).
  const [byKey, setByKey] = useState(false);
  const plotW = width - LEFT - RIGHT;
  const step = plotW / Math.max(1, months.length);
  const bw = Math.max(1, Math.min(step - 2, step * 0.72));
  const blockH = PANEL_TITLE + panelHeight;
  const height = panels.length * blockH + AXIS_H;
  const labels = axisMonths(months, plotW);
  const maxes = panels.map((p) => niceMax(Math.max(0, ...p.values)));
  const lastIndex = months.length - 1;

  const pick = (clientX: number, el: SVGSVGElement) => {
    const x = clientX - el.getBoundingClientRect().left - LEFT;
    const i = Math.floor(x / step);
    setByKey(false);
    setHover(i >= 0 && i < months.length ? i : null);
  };

  const monthText = (i: number) =>
    `${monthName(months[i]!)}${unfinished && i === lastIndex ? " (so far)" : ""}: ${panels
      .map((p) => `${p.label} ${p.value(p.values[i] ?? 0)}`)
      .join(", ")}`;

  let tooltip: ReactNode = null;
  if (hover !== null && hover < months.length) {
    const left = Math.min(Math.max(LEFT + step * (hover + 0.5), 90), width - 90);
    tooltip = (
      <div className="chart-tip" style={{ left }} aria-hidden="true">
        <div className="chart-tip-title">
          {monthName(months[hover]!)}
          {unfinished && hover === lastIndex ? " (so far)" : ""}
        </div>
        {panels.map((p) => (
          <div key={p.label} className="chart-tip-row">
            <i className="sw" style={{ background: p.color }} aria-hidden="true" />
            <span>{p.label}</span>
            <b>{p.value(p.values[hover] ?? 0)}</b>
          </div>
        ))}
      </div>
    );
  }

  return (
    <div className="chart month-panels" ref={ref}>
      <svg
        width={width}
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        role="img"
        aria-label={`${label}. Use the left and right arrow keys to read each month, or open the table below.`}
        tabIndex={0}
        onPointerMove={(e) => pick(e.clientX, e.currentTarget)}
        onPointerLeave={() => setHover(null)}
        onKeyDown={(e) => {
          const next = stepMonth(hover, e.key, months.length);
          if (next === undefined) return;
          e.preventDefault();
          setByKey(true);
          setHover(next);
        }}
        onBlur={() => setHover(null)}
      >
        {hover !== null && (
          <rect
            className="chart-hover"
            x={LEFT + step * hover}
            y={0}
            width={step}
            height={height - AXIS_H}
          />
        )}
        {panels.map((p, pi) => {
          const top = pi * blockH;
          const base = top + blockH;
          const max = maxes[pi]!;
          return (
            <g key={p.label}>
              <rect x={0} y={top + 3} width={10} height={10} rx={2} fill={p.color} />
              <text className="panel-title" x={16} y={top + 12}>
                {p.label}
              </text>
              {[0, 0.5, 1].map((t) => {
                const y = base - panelHeight * t;
                return (
                  <g key={t}>
                    <line x1={LEFT} x2={width - RIGHT} y1={y} y2={y} className={t === 0 ? "baseline" : "gridline"} />
                    {t > 0 && (
                      <text x={LEFT - 6} y={y + 4} textAnchor="end">
                        {p.axis(max * t)}
                      </text>
                    )}
                  </g>
                );
              })}
              {p.values.map((v, i) => {
                const h = (v / max) * panelHeight;
                const faded = unfinished && i === lastIndex;
                return (
                  <path
                    key={months[i]}
                    d={barPath(LEFT + step * i + (step - bw) / 2, base, bw, h)}
                    fill={p.color}
                    opacity={faded ? 0.45 : 1}
                  />
                );
              })}
            </g>
          );
        })}
        {months.map((m, i) =>
          labels.has(i) ? (
            <text key={m} x={LEFT + step * (i + 0.5)} y={height - 5} textAnchor="middle">
              {months.length > 24 ? m.slice(0, 4) : monthName(m).replace(/ 20(\d\d)$/, " '$1")}
            </text>
          ) : null,
        )}
      </svg>
      {tooltip}
      <div className="sr-only" aria-live="polite">
        {byKey && hover !== null ? monthText(hover) : ""}
      </div>
      <details className="table-view">
        <summary>Table</summary>
        <table>
          <thead>
            <tr>
              <th>{tableTitle}</th>
              {panels.map((p) => (
                <th key={p.label} className="num">
                  {p.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {months
              .map((m, i) => ({ m, i }))
              .reverse()
              .slice(0, 36)
              .map(({ m, i }) => (
                <tr key={m}>
                  <td>
                    {monthName(m)}
                    {unfinished && i === lastIndex ? " (so far)" : ""}
                  </td>
                  {panels.map((p) => (
                    <td key={p.label} className="num">
                      {p.value(p.values[i] ?? 0)}
                    </td>
                  ))}
                </tr>
              ))}
          </tbody>
        </table>
        <div className="muted">Latest 36 months.</div>
      </details>
    </div>
  );
}

/** Open-market buying and selling per month, in two panels so buying stays visible beside selling. */
export function BuySellChart({
  flow,
  years = null,
  through = null,
}: {
  flow: FlowResponse;
  years?: number | null;
  /** The last day of data, when the newest month may be unfinished (whole-market chart). */
  through?: string | null;
}) {
  const months = useMemo(() => inRange(monthlyFlow(flow), years), [flow, years]);
  if (months.length === 0) return <div className="empty">No open-market trades yet.</div>;
  const last = months[months.length - 1]!.month;
  const unfinished = through !== null && last === monthOf(through) && monthUnfinished(through);
  return (
    <MonthPanels
      months={months.map((m) => m.month)}
      unfinished={unfinished}
      label="Insider open-market buying and selling per month, each on its own scale"
      panels={[
        { label: "Bought", color: "var(--buy)", values: months.map((m) => m.buy), axis: shortMoney, value: money },
        { label: "Sold", color: "var(--sell)", values: months.map((m) => m.sell), axis: shortMoney, value: money },
      ]}
    />
  );
}

/** "Last full month (Nov 2026): $1.2B bought, 30% above its 12-month average of $900M". */
export function FlowSummaryLine({ summary }: { summary: FlowSummary }) {
  const vs = (v: number, avg: number) => {
    if (!(avg > 0)) return null;
    const pct = Math.round((v / avg - 1) * 100);
    if (Math.abs(pct) < 5) return "about its 12-month average";
    return `${Math.abs(pct)}% ${pct > 0 ? "above" : "below"} its 12-month average of ${money(avg)}`;
  };
  return (
    <p className="flow-summary">
      <span className="muted">{monthName(summary.month)}, the last full month:</span>{" "}
      <span>
        <i className="sw" style={{ background: "var(--buy)" }} aria-hidden="true" /> <b>{money(summary.buy)}</b> bought
        {vs(summary.buy, summary.avgBuy) ? `, ${vs(summary.buy, summary.avgBuy)}` : ""}
      </span>
      {" · "}
      <span>
        <i className="sw" style={{ background: "var(--sell)" }} aria-hidden="true" /> <b>{money(summary.sell)}</b> sold
        {vs(summary.sell, summary.avgSell) ? `, ${vs(summary.sell, summary.avgSell)}` : ""}
      </span>
    </p>
  );
}

/** Events per month, one panel per kind (the home page's groups and colors), each on its own scale. */
export function EventsChart({ counts, years = null }: { counts: CountsResponse; years?: number | null }) {
  const months = useMemo(() => inRange(monthlyEvents(counts), years), [counts, years]);
  if (months.length === 0) return <div className="empty">No events yet. Run `oe events-build`.</div>;
  const last = counts.counts.reduce((a, r) => (r.day > a ? r.day : a), "");
  return (
    <MonthPanels
      months={months.map((m) => m.month)}
      unfinished={last !== "" && monthUnfinished(last)}
      panelHeight={56}
      label="Events per month by kind, each kind on its own scale"
      panels={GROUPS.map((g) => ({
        label: g.title,
        color: g.color,
        values: months.map((m) => g.families.reduce((s, f) => s + (m.row.get(f) ?? 0), 0)),
        axis: shortCount,
        value: count,
      }))}
    />
  );
}
