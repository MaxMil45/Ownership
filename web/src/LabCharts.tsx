// Charts for the personal Strategy Lab (ADR 0018): the growth of $1 of a
// strategy against the S&P 500 and the band of random same-size portfolios, and
// a small price line on each of today's picks. Plain SVG in the app's palette
// (styles.css), a hover layer and a table view, like the other charts.

import { useMemo, useState } from "react";
import { getPrices, type LabCurves, type LabResult } from "./api";
import { useWidth } from "./charts";
import { niceTicks } from "./ResearchCharts";
import { growthAt, signedPercent, thin } from "./labText";
import { useAsync } from "./useAsync";

const STRATEGY = "var(--s1)";
const INDEX = "var(--s2)";
const BAND = "var(--text-muted)";

function dollars(v: number | null): string {
  return v === null || !Number.isFinite(v) ? "–" : `$${v.toFixed(2)}`;
}

/** Growth of $1: strategy and S&P 500 lines over the band of random portfolios. */
export function GrowthChart({ result, label }: { result: LabResult; label: string }) {
  const curves = result.curves;
  const [ref, width] = useWidth<HTMLDivElement>(720);
  const [hover, setHover] = useState<number | null>(null);
  const pts = useMemo(() => (curves ? thin(curves.dates.length, 420) : []), [curves]);
  if (!curves || curves.dates.length < 2) return null;

  const height = 300;
  const left = 54;
  const right = 92;
  const top = 14;
  const bottom = 28;
  const plotW = Math.max(120, width - left - right);
  const plotH = height - top - bottom;
  const series: (keyof LabCurves)[] = ["strategy", "spy", "placebo_p05", "placebo_p95", "placebo_median"];
  const vals = series.flatMap((k) => (curves[k] as (number | null)[]).filter((v): v is number => v !== null && Number.isFinite(v)));
  let lo = Math.min(1, ...vals);
  let hi = Math.max(1, ...vals);
  const ticks = niceTicks(lo, hi, 5);
  lo = Math.min(lo, ticks[0] ?? lo);
  hi = Math.max(hi, ticks[ticks.length - 1] ?? hi);
  const span = hi > lo ? hi - lo : 1;
  const n = curves.dates.length;
  const x = (i: number) => left + (i / (n - 1)) * plotW;
  const y = (v: number) => top + (1 - (v - lo) / span) * plotH;
  const path = (arr: (number | null)[]) => {
    let d = "";
    let pen = false;
    for (const i of pts) {
      const v = arr[i];
      if (v === null || v === undefined || !Number.isFinite(v)) {
        pen = false;
        continue;
      }
      d += `${pen ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
      pen = true;
    }
    return d;
  };
  const band = (() => {
    const upper: string[] = [];
    const lower: string[] = [];
    for (const i of pts) {
      const a = curves.placebo_p95[i];
      const b = curves.placebo_p05[i];
      if (a === null || b === null || a === undefined || b === undefined) continue;
      upper.push(`${x(i).toFixed(1)},${y(a).toFixed(1)}`);
      lower.unshift(`${x(i).toFixed(1)},${y(b).toFixed(1)}`);
    }
    return upper.length ? `M${upper.join("L")}L${lower.join("L")}Z` : "";
  })();
  const years: number[] = [];
  let lastYear = "";
  curves.dates.forEach((d, i) => {
    const yr = d.slice(0, 4);
    if (yr !== lastYear) {
      years.push(i);
      lastYear = yr;
    }
  });
  const step = Math.max(1, Math.ceil(years.length / Math.max(2, Math.floor(plotW / 70))));
  const last = n - 1;
  const endLabels = [
    { key: "strategy", text: "Strategy", v: growthAt(curves.strategy, last), color: "var(--s1-text)" },
    { key: "spy", text: "S&P 500", v: growthAt(curves.spy, last), color: "var(--s2-text)" },
    { key: "placebo", text: "Random", v: growthAt(curves.placebo_median, last), color: "var(--text-muted)" },
  ]
    .filter((l) => l.v !== null)
    .sort((a, b) => b.v! - a.v!);
  // Keep end labels at least 14px apart.
  let prevY = -Infinity;
  const placed = endLabels.map((l) => {
    const yy = Math.max(y(l.v!), prevY + 14);
    prevY = yy;
    return { ...l, y: yy };
  });

  const onMove = (e: React.PointerEvent<SVGRectElement>) => {
    const box = (e.currentTarget as SVGRectElement).getBoundingClientRect();
    const frac = Math.min(1, Math.max(0, (e.clientX - box.left) / box.width));
    setHover(Math.round(frac * (n - 1)));
  };
  const h = hover !== null && hover < n ? hover : null;

  return (
    <div className="chart rchart" ref={ref}>
      <div className="legend" aria-hidden="true">
        <span>
          <i className="sw" style={{ background: STRATEGY }} /> Strategy
        </span>
        <span>
          <i className="sw" style={{ background: INDEX }} /> S&amp;P 500
        </span>
        <span>
          <i className="sw" style={{ background: BAND, opacity: 0.35 }} /> 90% of random same-size portfolios
        </span>
      </div>
      <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label}>
        {ticks.map((t) => (
          <g key={t}>
            <line className="r-grid" x1={left} x2={left + plotW} y1={y(t)} y2={y(t)} />
            <text x={left - 6} y={y(t) + 4} textAnchor="end">
              {dollars(t)}
            </text>
          </g>
        ))}
        <line className="r-zero" x1={left} x2={left + plotW} y1={y(1)} y2={y(1)} />
        {years
          .filter((_, k) => k % step === 0)
          .map((i) => (
            <text key={i} x={x(i)} y={height - 8} textAnchor="middle">
              {curves.dates[i]!.slice(0, 4)}
            </text>
          ))}
        <path d={band} fill={BAND} opacity={0.16} stroke="none" />
        <path d={path(curves.placebo_median)} fill="none" stroke={BAND} strokeWidth={1.5} strokeDasharray="4 4" />
        <path d={path(curves.spy)} fill="none" stroke={INDEX} strokeWidth={2} strokeLinejoin="round" />
        <path d={path(curves.strategy)} fill="none" stroke={STRATEGY} strokeWidth={2.5} strokeLinejoin="round" />
        {placed.map((l) => (
          <text key={l.key} x={left + plotW + 8} y={l.y + 4} style={{ fill: l.color, fontWeight: 600 }}>
            {l.text} {dollars(l.v)}
          </text>
        ))}
        {h !== null && (
          <g pointerEvents="none">
            <line className="r-grid" x1={x(h)} x2={x(h)} y1={top} y2={top + plotH} style={{ stroke: "var(--text-muted)" }} />
            {[
              [curves.strategy[h], STRATEGY],
              [curves.spy[h], INDEX],
            ].map(([v, c], k) =>
              typeof v === "number" ? (
                <circle key={k} cx={x(h)} cy={y(v)} r={5} fill={c as string} stroke="var(--surface-1)" strokeWidth={2} />
              ) : null,
            )}
          </g>
        )}
        <rect
          x={left}
          y={top}
          width={plotW}
          height={plotH}
          fill="transparent"
          onPointerMove={onMove}
          onPointerLeave={() => setHover(null)}
        />
      </svg>
      {h !== null && (
        <div className="chart-tip rtip" style={{ left: Math.min(Math.max(x(h), 110), width - 110), top: 8 }} aria-hidden="true">
          <div className="chart-tip-title">{curves.dates[h]}</div>
          <div className="chart-tip-row">
            <i className="sw" style={{ background: STRATEGY }} /> Strategy <b>{dollars(curves.strategy[h] ?? null)}</b>
          </div>
          <div className="chart-tip-row">
            <i className="sw" style={{ background: INDEX }} /> S&amp;P 500 <b>{dollars(curves.spy[h] ?? null)}</b>
          </div>
          <div className="chart-tip-row">
            Random (middle 90%){" "}
            <b>
              {dollars(curves.placebo_p05[h] ?? null)}–{dollars(curves.placebo_p95[h] ?? null)}
            </b>
          </div>
        </div>
      )}
      <details className="table-view">
        <summary>Table by year</summary>
        <table>
          <thead>
            <tr>
              <th>Year</th>
              <th className="num">Strategy</th>
              <th className="num">S&amp;P 500</th>
              <th className="num">Random (middle)</th>
            </tr>
          </thead>
          <tbody>
            {result.per_year.map((r) => (
              <tr key={r.year}>
                <td>{r.year}</td>
                <td className="num">{signedPercent(r.strategy)}</td>
                <td className="num">{signedPercent(r.spy)}</td>
                <td className="num">{signedPercent(r.placebo)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}

/** The last ~6 months of a pick's closes, with the day its filing became public. */
export function PickSpark({ cik, knownOn }: { cik: number; knownOn: string }) {
  const state = useAsync((s) => getPrices(cik, s), [cik]);
  const [ref, width] = useWidth<HTMLDivElement>(260);
  const [hover, setHover] = useState<number | null>(null);
  const days = (state.data?.days ?? []).slice(-126);
  if (state.error) return null;
  if (days.length < 5) {
    return (
      <div className="spark muted" ref={ref}>
        {state.loading ? "Loading prices…" : "No price line"}
      </div>
    );
  }
  const height = 64;
  const pad = 4;
  const closes = days.map((d) => d[1]);
  const lo = Math.min(...closes);
  const hi = Math.max(...closes);
  const x = (i: number) => pad + (i / (days.length - 1)) * (width - 2 * pad);
  const y = (v: number) => pad + (1 - (v - lo) / (hi - lo || 1)) * (height - 2 * pad);
  const d = days.map((p, i) => `${i ? "L" : "M"}${x(i).toFixed(1)},${y(p[1]).toFixed(1)}`).join("");
  const filed = days.findIndex((p) => p[0] > knownOn);
  const lastI = days.length - 1;
  const first = closes[0]!;
  const lastC = closes[lastI]!;
  const h = hover !== null && hover < days.length ? hover : null;
  return (
    <div className="spark" ref={ref}>
      <svg
        width={width}
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        role="img"
        aria-label={`Closing price over the last ${days.length} trading days, from ${first.toFixed(2)} to ${lastC.toFixed(2)}`}
        onPointerMove={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          const frac = Math.min(1, Math.max(0, (e.clientX - box.left) / box.width));
          setHover(Math.round(frac * lastI));
        }}
        onPointerLeave={() => setHover(null)}
      >
        {filed > 0 && (
          <g>
            <rect x={x(filed)} y={0} width={Math.max(0, x(lastI) - x(filed))} height={height} fill="var(--s1)" opacity={0.08} />
            <line x1={x(filed)} x2={x(filed)} y1={0} y2={height} stroke="var(--s1)" strokeWidth={1.5} strokeDasharray="3 3" />
          </g>
        )}
        <path d={d} fill="none" stroke="var(--text-secondary)" strokeWidth={1.75} strokeLinejoin="round" />
        <circle cx={x(lastI)} cy={y(lastC)} r={3.5} fill="var(--text-primary)" />
        {h !== null && <circle cx={x(h)} cy={y(closes[h]!)} r={4} fill="var(--s1)" stroke="var(--surface-1)" strokeWidth={2} />}
      </svg>
      <div className="spark-caption">
        {h !== null ? (
          <>
            {days[h]![0]}: <b>${closes[h]!.toFixed(2)}</b>
          </>
        ) : (
          <>
            6 months: <b>{signedPercent(lastC / first - 1)}</b>
            {filed > 0 && <span className="muted"> · shaded: after the filing</span>}
          </>
        )}
      </div>
    </div>
  );
}
