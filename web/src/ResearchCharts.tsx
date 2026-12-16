// Large charts for the Research page: interval (forest) chart, grouped year bars,
// calibration plot, ranked bars, and the forward-window timeline and month bars.
// Plain SVG, the app's palette (styles.css), one hover layer per chart and a table
// view under each, as the other charts do (charts.tsx).

import { useState, type ReactNode } from "react";
import { monthName, niceMax, useWidth } from "./charts";
import { count } from "./format";
import { dayName, daysBetween, signedPct } from "./researchText";

/** Round tick values covering `[lo, hi]`, about `n` of them. */
export function niceTicks(lo: number, hi: number, n = 5): number[] {
  if (!(hi > lo)) return [lo];
  const raw = (hi - lo) / Math.max(1, n);
  const p = Math.pow(10, Math.floor(Math.log10(raw)));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * p).find((s) => s >= raw) ?? 10 * p;
  const out: number[] = [];
  const first = Math.ceil(lo / step - 1e-9);
  const last = Math.floor(hi / step + 1e-9);
  for (let i = first; i <= last; i++) out.push(i === 0 ? 0 : Number((i * step).toPrecision(12)));
  return out.length > 0 ? out : [lo, hi];
}

/** Decimals a percent tick needs so every tick reads exactly (2.5% needs one). */
export function tickDigits(ticks: number[]): number {
  return ticks.some((t) => Math.abs(t * 100 - Math.round(t * 100)) > 1e-6) ? 1 : 0;
}

function Tip({ left, top, children }: { left: number; top: number; children: ReactNode }) {
  return (
    <div className="chart-tip rtip" style={{ left, top }} aria-hidden="true">
      {children}
    </div>
  );
}

// ---- interval (forest) chart ---------------------------------------------

export interface IntervalRow {
  key: string;
  label: string;
  sub?: string;
  value: number | null;
  low: number | null;
  high: number | null;
  /** `pick` = highlighted (passed), `plain` = other rows, `ref` = the yardstick row (no interval). */
  tone: "pick" | "plain" | "ref";
  note?: string;
}

const TONE: Record<IntervalRow["tone"], string> = {
  pick: "var(--s1)",
  plain: "var(--text-muted)",
  ref: "var(--text-muted)",
};

export function IntervalChart({
  rows,
  refs = [],
  label,
  valueTitle,
}: {
  rows: IntervalRow[];
  refs?: { x: number; label: string }[];
  label: string;
  valueTitle: string;
}) {
  const [ref, width] = useWidth<HTMLDivElement>(720);
  const [hover, setHover] = useState<number | null>(null);
  const narrow = width < 620;
  const labelW = narrow ? 0 : Math.min(270, Math.round(width * 0.34));
  const rowH = narrow ? 58 : 48;
  const top = 26;
  const bottom = 30;
  const right = 64;
  const plotL = labelW + 12;
  const plotW = Math.max(120, width - plotL - right);
  const vals = rows.flatMap((r) => [r.value, r.low, r.high]).filter((v): v is number => v !== null);
  const all = [0, ...vals, ...refs.map((r) => r.x)];
  let lo = Math.min(...all);
  let hi = Math.max(...all);
  const pad = (hi - lo || 0.01) * 0.08;
  lo -= lo < 0 ? pad : 0;
  hi += pad;
  const ticks = niceTicks(lo, hi, narrow ? 4 : 6);
  lo = Math.min(lo, ticks[0]!);
  hi = Math.max(hi, ticks[ticks.length - 1]!);
  const x = (v: number) => plotL + ((v - lo) / (hi - lo)) * plotW;
  const height = top + rows.length * rowH + bottom;
  const cy = (i: number) => top + i * rowH + (narrow ? rowH * 0.66 : rowH / 2);

  return (
    <div className="chart rchart" ref={ref}>
      <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label}>
        {ticks.map((t) => (
          <g key={t}>
            <line className="r-grid" x1={x(t)} x2={x(t)} y1={top - 6} y2={height - bottom} />
            <text x={x(t)} y={height - bottom + 16} textAnchor="middle">
              {signedPct(t, tickDigits(ticks))}
            </text>
          </g>
        ))}
        <line className="r-zero" x1={x(0)} x2={x(0)} y1={top - 6} y2={height - bottom} />
        {refs.map((r) => (
          <g key={r.label}>
            <line className="r-ref" x1={x(r.x)} x2={x(r.x)} y1={top - 6} y2={height - bottom} />
            <text className="r-ref-label" x={x(r.x) + 4} y={top - 10}>
              {r.label}
            </text>
          </g>
        ))}
        {rows.map((r, i) => {
          const y = cy(i);
          const c = TONE[r.tone];
          const has = r.low !== null && r.high !== null;
          return (
            <g
              key={r.key}
              onPointerEnter={() => setHover(i)}
              onPointerLeave={() => setHover(null)}
              className="r-row"
            >
              <rect
                x={0}
                y={top + i * rowH}
                width={width}
                height={rowH}
                className={hover === i ? "r-hover on" : "r-hover"}
              />
              {narrow ? (
                <text className="r-label" x={4} y={top + i * rowH + 15}>
                  {r.label}
                  {r.sub ? <tspan className="r-sub"> · {r.sub}</tspan> : null}
                </text>
              ) : (
                <>
                  <text className="r-label" x={labelW} y={y - (r.sub ? 3 : -4)} textAnchor="end">
                    {r.label}
                  </text>
                  {r.sub && (
                    <text className="r-sub" x={labelW} y={y + 13} textAnchor="end">
                      {r.sub}
                    </text>
                  )}
                </>
              )}
              {has && (
                <g stroke={c} strokeWidth={2} strokeLinecap="round">
                  <line x1={x(r.low!)} x2={x(r.high!)} y1={y} y2={y} />
                  <line x1={x(r.low!)} x2={x(r.low!)} y1={y - 6} y2={y + 6} />
                  <line x1={x(r.high!)} x2={x(r.high!)} y1={y - 6} y2={y + 6} />
                </g>
              )}
              {r.value !== null &&
                (r.tone === "ref" ? (
                  <circle cx={x(r.value)} cy={y} r={6} fill="var(--surface-1)" stroke={c} strokeWidth={2} />
                ) : (
                  <circle cx={x(r.value)} cy={y} r={7} fill={c} stroke="var(--surface-1)" strokeWidth={2} />
                ))}
              {r.tone === "pick" && r.value !== null && (
                <text className="r-value" x={x(has ? r.high! : r.value) + 10} y={y + 4}>
                  {signedPct(r.value)}
                </text>
              )}
            </g>
          );
        })}
      </svg>
      {hover !== null && rows[hover] && (
        <Tip left={Math.min(Math.max(x(rows[hover]!.value ?? 0), 120), width - 120)} top={cy(hover) - 74}>
          <div className="chart-tip-title">{rows[hover]!.label}</div>
          <div className="chart-tip-row">
            <span>{valueTitle}</span>
            <b>{signedPct(rows[hover]!.value, 2)}</b>
          </div>
          {rows[hover]!.low !== null && (
            <div className="chart-tip-row">
              <span>Range</span>
              <b>
                {signedPct(rows[hover]!.low, 2)} to {signedPct(rows[hover]!.high, 2)}
              </b>
            </div>
          )}
          {rows[hover]!.note && <div className="chart-tip-row">{rows[hover]!.note}</div>}
        </Tip>
      )}
      <details className="table-view">
        <summary>Table</summary>
        <table>
          <thead>
            <tr>
              <th>Row</th>
              <th className="num">{valueTitle}</th>
              <th className="num">Range</th>
              <th>Note</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.key}>
                <td>
                  {r.label}
                  {r.sub ? <span className="muted"> · {r.sub}</span> : null}
                </td>
                <td className="num">{signedPct(r.value, 2)}</td>
                <td className="num">{r.low !== null ? `${signedPct(r.low, 2)} to ${signedPct(r.high, 2)}` : "–"}</td>
                <td>{r.note ?? ""}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}

// ---- grouped bars by year -------------------------------------------------

export interface BarSeries {
  label: string;
  color: string;
  values: (number | null)[];
}

function vbar(x: number, zero: number, w: number, y: number): string {
  // Rounded at the data end, square on the zero line.
  const h = Math.abs(zero - y);
  if (h < 0.5) return "";
  const r = Math.min(4, w / 2, h);
  if (y < zero) {
    return `M${x},${zero}V${y + r}Q${x},${y} ${x + r},${y}H${x + w - r}Q${x + w},${y} ${x + w},${y + r}V${zero}Z`;
  }
  return `M${x},${zero}V${y - r}Q${x},${y} ${x + r},${y}H${x + w - r}Q${x + w},${y} ${x + w},${y - r}V${zero}Z`;
}

export function YearBars({
  years,
  series,
  label,
  height = 300,
  format = (v: number) => signedPct(v),
  axisFormat,
  extra,
}: {
  years: string[];
  series: BarSeries[];
  label: string;
  height?: number;
  format?: (v: number) => string;
  /** Axis tick text; by default a signed percent with as many decimals as the ticks need. */
  axisFormat?: (v: number) => string;
  /** One more line per category in the hover and table (for example the case count). */
  extra?: { title: string; values: string[] };
}) {
  const [ref, width] = useWidth<HTMLDivElement>(560);
  const [hover, setHover] = useState<number | null>(null);
  const left = 48;
  const right = 8;
  const top = 12;
  const bottom = 26;
  const plotW = width - left - right;
  const plotH = height - top - bottom;
  const vals = series.flatMap((s) => s.values).filter((v): v is number => v !== null);
  let lo = Math.min(0, ...vals);
  let hi = Math.max(0, ...vals);
  const ticks = niceTicks(lo, hi === lo ? lo + 0.01 : hi, 4);
  lo = Math.min(lo, ticks[0]!);
  hi = Math.max(hi, ticks[ticks.length - 1]!);
  const y = (v: number) => top + plotH - ((v - lo) / (hi - lo || 1)) * plotH;
  const tickText = axisFormat ?? ((v: number) => signedPct(v, tickDigits(ticks)));
  const step = plotW / Math.max(1, years.length);
  const groupW = Math.min(step * 0.74, 34 * series.length + 2 * (series.length - 1));
  const bw = (groupW - 2 * (series.length - 1)) / series.length;

  return (
    <div className="chart rchart" ref={ref}>
      <div className="legend">
        {series.map((s) => (
          <span key={s.label}>
            <i className="sw" style={{ background: s.color }} aria-hidden="true" />
            {s.label}
          </span>
        ))}
      </div>
      <svg
        width={width}
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        role="img"
        aria-label={label}
        onPointerMove={(e) => {
          const px = e.clientX - e.currentTarget.getBoundingClientRect().left - left;
          const i = Math.floor(px / step);
          setHover(i >= 0 && i < years.length ? i : null);
        }}
        onPointerLeave={() => setHover(null)}
      >
        {hover !== null && <rect className="r-hover on" x={left + step * hover} y={top} width={step} height={plotH} />}
        {ticks.map((t) => (
          <g key={t}>
            <line className={t === 0 ? "r-zero" : "r-grid"} x1={left} x2={width - right} y1={y(t)} y2={y(t)} />
            <text x={left - 6} y={y(t) + 4} textAnchor="end">
              {tickText(t)}
            </text>
          </g>
        ))}
        {years.map((yr, i) => {
          const gx = left + step * i + (step - groupW) / 2;
          return (
            <g key={yr}>
              {series.map((s, si) => {
                const v = s.values[i];
                if (v === null || v === undefined) return null;
                return <path key={s.label} d={vbar(gx + si * (bw + 2), y(0), bw, y(v))} fill={s.color} />;
              })}
              <text x={left + step * (i + 0.5)} y={height - 8} textAnchor="middle">
                {yr}
              </text>
            </g>
          );
        })}
      </svg>
      {hover !== null && hover < years.length && (
        <Tip left={Math.min(Math.max(left + step * (hover + 0.5), 100), width - 100)} top={-6}>
          <div className="chart-tip-title">{years[hover]}</div>
          {series.map((s) => (
            <div key={s.label} className="chart-tip-row">
              <i className="sw" style={{ background: s.color }} aria-hidden="true" />
              <span>{s.label}</span>
              <b>{s.values[hover] === null || s.values[hover] === undefined ? "–" : format(s.values[hover]!)}</b>
            </div>
          ))}
          {extra && (
            <div className="chart-tip-row">
              <span>{extra.title}</span>
              <b>{extra.values[hover]}</b>
            </div>
          )}
        </Tip>
      )}
      <details className="table-view">
        <summary>Table</summary>
        <table>
          <thead>
            <tr>
              <th>Year</th>
              {series.map((s) => (
                <th key={s.label} className="num">
                  {s.label}
                </th>
              ))}
              {extra && <th className="num">{extra.title}</th>}
            </tr>
          </thead>
          <tbody>
            {years.map((yr, i) => (
              <tr key={yr}>
                <td>{yr}</td>
                {series.map((s) => (
                  <td key={s.label} className="num">
                    {s.values[i] === null || s.values[i] === undefined ? "–" : format(s.values[i]!)}
                  </td>
                ))}
                {extra && <td className="num">{extra.values[i]}</td>}
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}

// ---- calibration plot -----------------------------------------------------

export function CalibrationPlot({
  bins,
  label,
}: {
  bins: { bin: number; cases: number; predicted: number; observed: number }[];
  label: string;
}) {
  const [ref, width] = useWidth<HTMLDivElement>(420);
  const [hover, setHover] = useState<number | null>(null);
  const left = 48;
  const right = 12;
  const top = 12;
  const bottom = 40;
  const side = Math.max(160, Math.min(width - left - right, 380));
  const height = top + side + bottom;
  const max = Math.min(1, niceMax(Math.max(0.05, ...bins.map((b) => Math.max(b.predicted, b.observed)))));
  const ticks = niceTicks(0, max, 4);
  const x = (v: number) => left + (v / max) * side;
  const y = (v: number) => top + side - (v / max) * side;
  const pts = bins.map((b) => `${x(b.predicted).toFixed(1)},${y(b.observed).toFixed(1)}`).join(" ");
  const pctTick = (v: number) => `${Math.round(v * 100)}%`;

  return (
    <div className="chart rchart" ref={ref}>
      <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label}>
        {ticks.map((t) => (
          <g key={t}>
            <line className={t === 0 ? "r-zero" : "r-grid"} x1={left} x2={left + side} y1={y(t)} y2={y(t)} />
            <line className={t === 0 ? "r-zero" : "r-grid"} x1={x(t)} x2={x(t)} y1={top} y2={top + side} />
            <text x={left - 6} y={y(t) + 4} textAnchor="end">
              {pctTick(t)}
            </text>
            <text x={x(t)} y={top + side + 16} textAnchor="middle">
              {pctTick(t)}
            </text>
          </g>
        ))}
        <line className="r-ref" x1={x(0)} y1={y(0)} x2={x(max)} y2={y(max)} />
        <text className="r-ref-label" x={x(max * 0.62)} y={y(max * 0.62) - 8} textAnchor="end">
          perfectly calibrated
        </text>
        <polyline points={pts} fill="none" stroke="var(--s1)" strokeWidth={2} strokeLinejoin="round" />
        {bins.map((b, i) => (
          <g key={b.bin} onPointerEnter={() => setHover(i)} onPointerLeave={() => setHover(null)}>
            <circle cx={x(b.predicted)} cy={y(b.observed)} r={14} fill="transparent" />
            <circle
              cx={x(b.predicted)}
              cy={y(b.observed)}
              r={hover === i ? 7 : 5.5}
              fill="var(--s1)"
              stroke="var(--surface-1)"
              strokeWidth={2}
            />
          </g>
        ))}
        <text className="r-axis-title" x={left + side / 2} y={height - 4} textAnchor="middle">
          Chance the model gave
        </text>
        <text
          className="r-axis-title"
          transform={`translate(12 ${top + side / 2}) rotate(-90)`}
          textAnchor="middle"
        >
          How often it happened
        </text>
      </svg>
      {hover !== null && bins[hover] && (
        <Tip left={Math.min(Math.max(x(bins[hover]!.predicted), 110), width - 110)} top={y(bins[hover]!.observed) - 84}>
          <div className="chart-tip-title">Group {bins[hover]!.bin} of {bins.length}</div>
          <div className="chart-tip-row">
            <span>Model said</span>
            <b>{(bins[hover]!.predicted * 100).toFixed(1)}%</b>
          </div>
          <div className="chart-tip-row">
            <span>Happened</span>
            <b>{(bins[hover]!.observed * 100).toFixed(1)}%</b>
          </div>
          <div className="chart-tip-row">
            <span>Cases</span>
            <b>{count(bins[hover]!.cases)}</b>
          </div>
        </Tip>
      )}
      <details className="table-view">
        <summary>Table</summary>
        <table>
          <thead>
            <tr>
              <th className="num">Group</th>
              <th className="num">Cases</th>
              <th className="num">Model said</th>
              <th className="num">Happened</th>
            </tr>
          </thead>
          <tbody>
            {bins.map((b) => (
              <tr key={b.bin}>
                <td className="num">{b.bin}</td>
                <td className="num">{count(b.cases)}</td>
                <td className="num">{(b.predicted * 100).toFixed(1)}%</td>
                <td className="num">{(b.observed * 100).toFixed(1)}%</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}

// ---- ranked horizontal bars -----------------------------------------------

export function RankedBars({
  rows,
  label,
  format,
  labelTop = 3,
}: {
  rows: { label: string; value: number }[];
  label: string;
  format: (v: number) => string;
  /** How many of the largest bars carry their value as a label. */
  labelTop?: number;
}) {
  const [ref, width] = useWidth<HTMLDivElement>(480);
  const [hover, setHover] = useState<number | null>(null);
  const narrow = width < 460;
  const labelW = narrow ? 0 : Math.min(240, Math.round(width * 0.46));
  const rowH = narrow ? 40 : 28;
  const right = 52;
  const plotL = narrow ? 4 : labelW + 10;
  const plotW = Math.max(80, width - plotL - right);
  const max = niceMax(Math.max(...rows.map((r) => r.value), 1e-9));
  const height = rows.length * rowH + 6;
  return (
    <div className="chart rchart" ref={ref}>
      <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label}>
        {rows.map((r, i) => {
          const y0 = i * rowH;
          const barY = narrow ? y0 + 20 : y0 + 7;
          const bh = narrow ? 12 : 14;
          const w = Math.max(2, (r.value / max) * plotW);
          return (
            <g key={r.label} onPointerEnter={() => setHover(i)} onPointerLeave={() => setHover(null)}>
              <rect className={hover === i ? "r-hover on" : "r-hover"} x={0} y={y0} width={width} height={rowH} />
              <text className="r-label small" x={narrow ? 4 : labelW} y={narrow ? y0 + 14 : y0 + 18} textAnchor={narrow ? "start" : "end"}>
                {r.label}
              </text>
              <path
                d={`M${plotL},${barY}H${plotL + w - Math.min(4, w / 2)}Q${plotL + w},${barY} ${plotL + w},${barY + Math.min(4, bh / 2)}V${barY + bh - Math.min(4, bh / 2)}Q${plotL + w},${barY + bh} ${plotL + w - Math.min(4, w / 2)},${barY + bh}H${plotL}Z`}
                fill="var(--s1)"
              />
              {i < labelTop && (
                <text className="r-value" x={plotL + w + 6} y={barY + bh - 2}>
                  {format(r.value)}
                </text>
              )}
            </g>
          );
        })}
      </svg>
      {hover !== null && rows[hover] && (
        <Tip left={Math.min(Math.max(plotL + 90, 110), width - 110)} top={hover * rowH - 50}>
          <div className="chart-tip-title">{rows[hover]!.label}</div>
          <div className="chart-tip-row">
            <span>Share</span>
            <b>{format(rows[hover]!.value)}</b>
          </div>
        </Tip>
      )}
      <details className="table-view">
        <summary>Table</summary>
        <table>
          <tbody>
            {rows.map((r) => (
              <tr key={r.label}>
                <td>{r.label}</td>
                <td className="num">{format(r.value)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}

// ---- forward window -------------------------------------------------------

/** The forward window as a track: cases arrive until `end`, outcomes close at `ready`. */
export function ForwardTimeline({
  start,
  end,
  ready,
  today,
}: {
  start: string;
  end: string;
  ready: string;
  today: string;
}) {
  const [ref, width] = useWidth<HTMLDivElement>(640);
  const left = 10;
  const right = 10;
  const w = width - left - right;
  const total = Math.max(1, daysBetween(start, ready));
  const x = (d: string) => left + (Math.min(Math.max(daysBetween(start, d), 0), total) / total) * w;
  const trackY = 40;
  const narrow = width < 520;
  return (
    <div className="chart rchart" ref={ref}>
      <svg
        width={width}
        height={96}
        viewBox={`0 0 ${width} 96`}
        role="img"
        aria-label={`Forward window from ${dayName(start)}; new cases until ${dayName(end)}; results after ${dayName(ready)}; data to ${dayName(today)}.`}
      >
        <rect x={left} y={trackY - 7} width={w} height={14} rx={7} fill="var(--wash)" stroke="var(--border)" />
        <rect x={x(end)} y={trackY - 7} width={Math.max(0, x(ready) - x(end))} height={14} className="r-closing" />
        {x(today) > left && (
          <rect x={left} y={trackY - 7} width={Math.max(4, x(today) - left)} height={14} rx={7} fill="var(--s1)" />
        )}
        <line x1={x(today)} x2={x(today)} y1={trackY - 14} y2={trackY + 14} stroke="var(--text-primary)" strokeWidth={2} />
        <text className="r-label small" x={Math.min(Math.max(x(today), 60), width - 140)} y={trackY - 18} textAnchor="middle">
          Data to {dayName(today)}
        </text>
        {/* Where new cases stop: label above the track, right-aligned to its tick. */}
        <line x1={x(end)} x2={x(end)} y1={trackY - 14} y2={trackY - 7} stroke="var(--axis)" strokeWidth={1.5} />
        <text x={x(end) - 4} y={trackY - 18} textAnchor="end">
          {narrow ? "Cases stop" : `New cases stop ${dayName(end)}`}
        </text>
        {/* Start and results: below the track. */}
        <line x1={x(start)} x2={x(start)} y1={trackY + 7} y2={trackY + 18} stroke="var(--axis)" strokeWidth={1.5} />
        <text x={x(start)} y={trackY + 32} textAnchor="start">
          Started {dayName(start)}
        </text>
        <line x1={x(ready)} x2={x(ready)} y1={trackY + 7} y2={trackY + 18} stroke="var(--axis)" strokeWidth={1.5} />
        <text x={x(ready)} y={trackY + 32} textAnchor="end">
          {narrow ? "Results" : `Results after ${dayName(ready)}`}
        </text>
        <text x={(x(end) + x(ready)) / 2} y={trackY + 52} textAnchor="middle" className="r-sub">
          {narrow ? "" : "last outcome windows close"}
        </text>
      </svg>
    </div>
  );
}

/** Forward cases per month: outcome window closed vs still open; months not reached yet stay empty. */
export function ForwardMonths({
  months,
  label,
}: {
  months: { month: string; cases: number; resolved: number }[];
  label: string;
}) {
  const [ref, width] = useWidth<HTMLDivElement>(640);
  const [hover, setHover] = useState<number | null>(null);
  const left = 44;
  const right = 8;
  const top = 10;
  const bottom = 24;
  const height = 220;
  const plotW = width - left - right;
  const plotH = height - top - bottom;
  const max = niceMax(Math.max(1, ...months.map((m) => m.cases)));
  const step = plotW / Math.max(1, months.length);
  const bw = Math.min(step * 0.7, 46);
  const y = (v: number) => top + plotH - (v / max) * plotH;
  const ticks = niceTicks(0, max, 3);
  return (
    <div className="chart rchart" ref={ref}>
      <div className="legend">
        <span>
          <i className="sw" style={{ background: "var(--s1)" }} aria-hidden="true" />
          Outcome window closed
        </span>
        <span>
          <i className="sw" style={{ background: "var(--s2)" }} aria-hidden="true" />
          Still waiting
        </span>
        <span>
          <i className="sw r-sw-empty" aria-hidden="true" />
          Month not reached
        </span>
      </div>
      <svg
        width={width}
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        role="img"
        aria-label={label}
        onPointerMove={(e) => {
          const px = e.clientX - e.currentTarget.getBoundingClientRect().left - left;
          const i = Math.floor(px / step);
          setHover(i >= 0 && i < months.length ? i : null);
        }}
        onPointerLeave={() => setHover(null)}
      >
        {hover !== null && <rect className="r-hover on" x={left + step * hover} y={top} width={step} height={plotH} />}
        {ticks.map((t) => (
          <g key={t}>
            <line className={t === 0 ? "r-zero" : "r-grid"} x1={left} x2={width - right} y1={y(t)} y2={y(t)} />
            <text x={left - 6} y={y(t) + 4} textAnchor="end">
              {count(t)}
            </text>
          </g>
        ))}
        {months.map((m, i) => {
          const bx = left + step * i + (step - bw) / 2;
          const waiting = m.cases - m.resolved;
          if (m.cases === 0) {
            return (
              <g key={m.month}>
                <rect className="r-empty" x={bx} y={top + plotH - 18} width={bw} height={18} rx={4} />
                <text x={left + step * (i + 0.5)} y={height - 6} textAnchor="middle">
                  {monthName(m.month).slice(0, 3)}
                </text>
              </g>
            );
          }
          const yr = y(m.resolved);
          const yt = y(m.cases);
          return (
            <g key={m.month}>
              {m.resolved > 0 && <path d={vbar(bx, y(0), bw, yr)} fill="var(--s1)" />}
              {waiting > 0 && (
                <path
                  d={vbar(bx, m.resolved > 0 ? Math.max(yt, yr - 2) : y(0), bw, yt)}
                  fill="var(--s2)"
                />
              )}
              <text x={left + step * (i + 0.5)} y={height - 6} textAnchor="middle">
                {monthName(m.month).slice(0, 3)}
              </text>
            </g>
          );
        })}
      </svg>
      {hover !== null && months[hover] && (
        <Tip left={Math.min(Math.max(left + step * (hover + 0.5), 100), width - 100)} top={-6}>
          <div className="chart-tip-title">{monthName(months[hover]!.month)}</div>
          <div className="chart-tip-row">
            <i className="sw" style={{ background: "var(--s1)" }} aria-hidden="true" />
            <span>Outcome window closed</span>
            <b>{count(months[hover]!.resolved)}</b>
          </div>
          <div className="chart-tip-row">
            <i className="sw" style={{ background: "var(--s2)" }} aria-hidden="true" />
            <span>Still waiting</span>
            <b>{count(months[hover]!.cases - months[hover]!.resolved)}</b>
          </div>
        </Tip>
      )}
      <details className="table-view">
        <summary>Table</summary>
        <table>
          <thead>
            <tr>
              <th>Month</th>
              <th className="num">Cases</th>
              <th className="num">Window closed</th>
              <th className="num">Waiting</th>
            </tr>
          </thead>
          <tbody>
            {months.map((m) => (
              <tr key={m.month}>
                <td>{monthName(m.month)}</td>
                <td className="num">{count(m.cases)}</td>
                <td className="num">{count(m.resolved)}</td>
                <td className="num">{count(m.cases - m.resolved)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}
