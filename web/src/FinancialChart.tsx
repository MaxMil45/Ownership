import type { CompanyContextResponse } from "./api";
import { niceMax, shortMoney } from "./charts";
import { money } from "./format";

type Year = CompanyContextResponse["financials"]["annual"][number];

const W = 560;
const H = 190;
const PAD = { l: 52, r: 8, t: 10, b: 24 };

/**
 * Up to five fiscal years of revenue and net income as filed, one pair of bars
 * per year on a shared zero line (a loss hangs below it). A figure the company
 * did not file under the tags read is simply missing, not drawn as zero.
 */
export function FinancialChart({ years }: { years: Year[] }) {
  if (years.length === 0) return <div className="empty">No annual figures loaded for this company.</div>;
  const values = years.flatMap((y) => [y.revenue, y.net_income]).filter((v): v is number => v !== null);
  const top = niceMax(Math.max(0, ...values));
  const bottom = Math.min(0, ...values) < 0 ? -niceMax(-Math.min(...values)) : 0;
  const plotH = H - PAD.t - PAD.b;
  const y = (v: number) => PAD.t + ((top - v) / (top - bottom)) * plotH;
  const band = (W - PAD.l - PAD.r) / years.length;
  const barW = Math.min(34, band / 2.6);
  const series = [
    { key: "revenue" as const, label: "Revenue", color: "var(--s1)" },
    { key: "net_income" as const, label: "Net income", color: "var(--s3)" },
  ];
  const hasRevenue = years.some((v) => v.revenue !== null);
  return (
    <div className="chart">
      <svg
        viewBox={`0 0 ${W} ${H}`}
        role="img"
        aria-label={`Revenue and net income for the last ${years.length} fiscal years, as filed`}
      >
        {/* A small loss sits right under zero: its label would print over the zero. */}
        {[top, 0, ...(bottom < 0 && y(bottom) - y(0) > 14 ? [bottom] : [])].map((t) => (
          <g key={t}>
            <line x1={PAD.l} x2={W - PAD.r} y1={y(t)} y2={y(t)} stroke="var(--grid)" />
            <text x={PAD.l - 6} y={y(t) + 4} textAnchor="end">
              {shortMoney(t)}
            </text>
          </g>
        ))}
        {years.map((yr, i) => {
          const cx = PAD.l + band * i + band / 2;
          return (
            <g key={yr.period_end}>
              {series.map((s, k) => {
                const v = yr[s.key];
                if (v === null) return null;
                const x = cx + (k === 0 ? -barW - 1 : 1);
                const y0 = y(0);
                const y1 = y(v);
                return (
                  <rect
                    key={s.key}
                    x={x}
                    y={Math.min(y0, y1)}
                    width={barW}
                    height={Math.max(1, Math.abs(y1 - y0))}
                    fill={s.color}
                  >
                    <title>{`${s.label}, fiscal year to ${yr.period_end}: ${money(v)}`}</title>
                  </rect>
                );
              })}
              <text x={cx} y={H - 6} textAnchor="middle">
                {yr.period_end.slice(0, 4)}
              </text>
            </g>
          );
        })}
      </svg>
      <div className="legend sub">
        {series
          .filter((s) => s.key !== "revenue" || hasRevenue)
          .map((s) => (
            <span key={s.key} style={{ marginRight: 12 }}>
              <i className="sw" style={{ background: s.color }} aria-hidden="true" /> {s.label}
            </span>
          ))}
        {!hasRevenue && <span className="muted">Revenue is not loaded for this company.</span>}
      </div>
    </div>
  );
}
