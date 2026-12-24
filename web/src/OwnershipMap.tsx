import { useMemo, useState } from "react";
import { getCompanyHolders, getFundHoldings, getHolderView, getTrades, type CompanyHoldersResponse } from "./api";
import { useWidth } from "./charts";
import { compact, count, money } from "./format";
import { pct, quarterName, sourceLabel } from "./holdingsText";
import {
  arcPoints,
  fitName,
  KIND_COLOUR,
  KIND_LABEL,
  nestedTreemap,
  ownershipBreakdown,
  radialWeb,
  squarify,
  type Breakdown,
  type Slice,
  type SliceKind,
} from "./ownershipLayout";
import { displayName } from "./names";
import { hashFor, navigate } from "./router";
import { Term } from "./ui";
import { useAsync } from "./useAsync";

type View = "map" | "web";
type Holders = NonNullable<CompanyHoldersResponse["holders"]>;

const holderHref = (s: Slice) =>
  s.cik !== null ? hashFor("/lookup", { name: s.name, key: `cik:${s.cik}` }) : hashFor("/lookup", { name: s.name });

function changeOf(s: Slice, prev: Map<number, number | null>, hadPrev: boolean): string | null {
  if (!hadPrev || s.cik === null || !prev.has(s.cik)) return null;
  const p = prev.get(s.cik);
  const f = s.line?.sources.find((x) => x.kind === "13f");
  if (!f || f.shares === null) return null;
  if (p === null || p === undefined) return "new this quarter";
  if (p <= 0) return null;
  const d = ((f.shares - p) / p) * 100;
  if (Math.abs(d) < 0.5) return "no change";
  return `${d > 0 ? "+" : ""}${Math.abs(d) >= 10 ? Math.round(d) : d.toFixed(1)}% shares`;
}

function TipBody({ s, b, change }: { s: Slice; b: Breakdown; change: string | null }) {
  return (
    <>
      <strong>{displayName(s.name)}</strong>
      <div className="muted">{KIND_LABEL[s.kind]}</div>
      <div>
        {compact(s.shares)} shares · <strong>{pct(s.pct)}</strong> of {b.over ? "the shares in filings" : "the company"}
      </div>
      {s.line?.roles && <div className="muted">{s.line.roles}</div>}
      {s.line &&
        s.line.sources.slice(0, 3).map((src, i) => (
          <div key={i} className="muted">
            {sourceLabel(src.kind)} {src.as_of}
            {src.shares !== null ? `: ${compact(src.shares)}` : ""}
          </div>
        ))}
      {change && <div>vs last quarter: {change}</div>}
      {s.kind === "other_funds" && <div className="muted">each under the listed holders' size</div>}
      {s.kind === "unnamed" && (
        <div className="muted">retail investors, managers under $100M, foreign funds, shares on loan</div>
      )}
      {s.line && <div className="muted">click to open their profile</div>}
    </>
  );
}

/** The share map: the company as one rectangle, one tile per holder. */
function ShareMap({ b, prev, hadPrev }: { b: Breakdown; prev: Map<number, number | null>; hadPrev: boolean }) {
  const [ref, width] = useWidth<HTMLDivElement>(900);
  const H = Math.round(Math.min(560, Math.max(320, width * 0.52)));
  const { groups, tiles } = useMemo(() => nestedTreemap(b, { x: 0, y: 0, w: width, h: H }), [b, width, H]);
  const [tip, setTip] = useState<{ s: Slice; x: number; y: number } | null>(null);
  return (
    <div className="omap" ref={ref} onMouseLeave={() => setTip(null)}>
      <svg width={width} height={H} role="img" aria-label={b.byKind.map((k) => `${KIND_LABEL[k.kind]} ${pct(k.pct)}`).join(", ")}>
        <defs>
          <pattern id="omap-hatch" width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
            <rect width="8" height="8" className="omap-unnamed-bg" />
            <line x1="0" y1="0" x2="0" y2="8" className="omap-hatch-line" />
          </pattern>
        </defs>
        {tiles.map(({ slice: s, rect: r }) => {
          const big = r.w > 70 && r.h > 34;
          const huge = r.w > 150 && r.h > 70;
          const chars = Math.floor((r.w - 14) / (huge ? 8.4 : 7));
          const fill = s.kind === "unnamed" ? "url(#omap-hatch)" : KIND_COLOUR[s.kind];
          const op = s.kind === "unnamed" ? 1 : s.kind === "other_funds" ? 0.12 : 0.26;
          const body = (
            <g
              onMouseMove={(e) => {
                const box = (e.currentTarget.ownerSVGElement as SVGSVGElement).getBoundingClientRect();
                setTip({ s, x: e.clientX - box.left, y: e.clientY - box.top });
              }}
            >
              <rect x={r.x + 1} y={r.y + 1} width={Math.max(0, r.w - 2)} height={Math.max(0, r.h - 2)} fill={fill} fillOpacity={op} className="omap-tile" />
              {s.kind !== "unnamed" && r.h > 6 && (
                <rect x={r.x + 1} y={r.y + 1} width={Math.max(0, r.w - 2)} height={Math.min(4, r.h - 2)} fill={KIND_COLOUR[s.kind]} />
              )}
              {big && (
                <>
                  <text x={r.x + 8} y={r.y + (huge ? 26 : 20)} className={huge ? "omap-name omap-name-lg" : "omap-name"}>
                    {fitName(displayName(s.name), chars)}
                  </text>
                  <text x={r.x + 8} y={r.y + (huge ? 52 : 34)} className={huge ? "omap-pct omap-pct-lg" : "omap-pct"}>
                    {pct(s.pct)}
                  </text>
                  {huge && r.h > 90 && (
                    <text x={r.x + 8} y={r.y + 72} className="omap-sub">
                      {fitName(`${compact(s.shares)} shares`, chars)}
                    </text>
                  )}
                </>
              )}
            </g>
          );
          return s.line ? (
            <a key={s.key} href={holderHref(s)} aria-label={`${s.name}: ${pct(s.pct)}`}>
              {body}
            </a>
          ) : (
            <g key={s.key}>{body}</g>
          );
        })}
        {groups.map((g) => (
          <rect key={g.kind} x={g.rect.x + 0.5} y={g.rect.y + 0.5} width={Math.max(0, g.rect.w - 1)} height={Math.max(0, g.rect.h - 1)} className="omap-group" />
        ))}
      </svg>
      {tip && (
        <div className="tip" style={{ left: tip.x, top: tip.y }} aria-hidden="true">
          <TipBody s={tip.s} b={b} change={changeOf(tip.s, prev, hadPrev)} />
        </div>
      )}
    </div>
  );
}

interface Satellite {
  key: string;
  name: string;
  href: string;
  weight: number;
  label: string;
}

/** What else the chosen holder owns (13F) or trades in (Form 4). */
function useSatellites(s: Slice | null, companyCik: number) {
  return useAsync<{ title: string; items: Satellite[]; note: string } | null>(
    async (signal) => {
      if (!s || s.cik === null || !s.line) return null;
      if (s.line.sources.some((x) => x.kind === "13f")) {
        const f = (await getFundHoldings(s.cik, signal)).fund;
        if (!f) return null;
        const by = new Map<string, { name: string; cik: number | null; value: number }>();
        let here = 0;
        for (const r of f.rows) {
          if (!(r.shares > 0) || r.put_call) continue;
          if (r.issuer_cik === companyCik) {
            here += r.value_usd;
            continue;
          }
          const k = r.issuer_cik !== null ? `c${r.issuer_cik}` : `n${r.issuer_name}`;
          const e = by.get(k) ?? { name: r.issuer_name, cik: r.issuer_cik, value: 0 };
          e.value += r.value_usd;
          by.set(k, e);
        }
        const top = [...by.entries()].sort((a, b) => b[1].value - a[1].value).slice(0, 9);
        const total = f.value_usd || 1;
        return {
          title: `${s.name}: ${money(f.value_usd)} in ${count(f.positions)} holdings (${quarterName(f.period)})`,
          note: here > 0 ? `This company is ${pct((here / total) * 100)} of their reported portfolio.` : "",
          items: top.map(([k, e]) => ({
            key: k,
            name: e.name,
            href: e.cik !== null ? hashFor("/company", { cik: String(e.cik) }) : hashFor("/search", { q: e.name }),
            weight: e.value,
            label: `${money(e.value)} · ${pct((e.value / total) * 100)} of portfolio`,
          })),
        };
      }
      const marks = (await getTrades({ owner: s.cik }, signal)).marks;
      const by = new Map<number, { name: string; ticker: string | null; value: number; trades: number }>();
      for (const m of marks) {
        if (m.issuer_cik === companyCik) continue;
        const e = by.get(m.issuer_cik) ?? { name: m.issuer_name, ticker: m.ticker, value: 0, trades: 0 };
        e.value += m.value;
        e.trades += m.trades;
        by.set(m.issuer_cik, e);
      }
      const top = [...by.entries()].sort((a, b) => b[1].value - a[1].value).slice(0, 9);
      return {
        title: `${s.name}: open-market trades in ${count(by.size)} other compan${by.size === 1 ? "y" : "ies"}`,
        note: by.size === 0 ? "No open-market trades in other companies on file." : "Sized by the dollars they bought and sold there.",
        items: top.map(([cik, e]) => ({
          key: `c${cik}`,
          name: e.ticker ? `${e.ticker} · ${e.name}` : e.name,
          href: hashFor("/company", { cik: String(cik) }),
          weight: Math.max(1, e.value),
          label: `${count(e.trades)} trade${e.trades === 1 ? "" : "s"} · ${money(e.value)}`,
        })),
      };
    },
    [s?.key, companyCik],
  );
}

/** The ownership web: the company in the middle, holders around it, one holder opened to what else it owns. */
function OwnershipWeb({ b, companyCik, centre }: { b: Breakdown; companyCik: number; centre: string }) {
  const [ref, width] = useWidth<HTMLDivElement>(900);
  const W = width;
  const H = Math.round(Math.min(680, Math.max(440, W * 0.62)));
  const narrow = W < 640;
  const c = { x: W / 2, y: H / 2 };
  const ring = { x: W * (narrow ? 0.3 : 0.27), y: H * 0.3 };
  const outer = { x: W * (narrow ? 0.4 : 0.4), y: H * 0.46 };
  const nodes = useMemo(() => {
    const named = b.slices.filter((s) => s.line).sort((a, z) => z.shares - a.shares).slice(0, narrow ? 14 : 24);
    return radialWeb(named, c, ring, narrow ? 24 : 34);
    // c and ring follow W and H
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [b, W, H, narrow]);
  const [open, setOpen] = useState<string | null>(null);
  const [hover, setHover] = useState<string | null>(null);
  const opened = nodes.find((n) => n.slice.key === open) ?? null;
  const sat = useSatellites(opened?.slice ?? null, companyCik);
  const maxPct = Math.max(...nodes.map((n) => n.slice.pct), 0.0001);
  const labelled = new Set(nodes.slice().sort((a, z) => z.slice.shares - a.slice.shares).slice(0, narrow ? 8 : 16).map((n) => n.slice.key));
  const satItems = sat.data?.items ?? [];
  const maxW = Math.max(1, ...satItems.map((i) => i.weight));
  const pts = opened ? arcPoints(c, outer, opened.angle, satItems.length, Math.min(2.4, 0.3 * satItems.length)) : [];

  return (
    <div className="omap" ref={ref}>
      <svg width={W} height={H} role="img" aria-label={`${centre} and its ${nodes.length} largest holders`}>
        {/* spokes */}
        {nodes.map((n) => {
          const w = 1 + 13 * Math.sqrt(n.slice.pct / maxPct);
          const dim = open !== null && open !== n.slice.key;
          return (
            <line
              key={`e-${n.slice.key}`}
              x1={c.x}
              y1={c.y}
              x2={n.x}
              y2={n.y}
              stroke={KIND_COLOUR[n.slice.kind]}
              strokeWidth={w}
              strokeOpacity={dim ? 0.12 : hover === n.slice.key || open === n.slice.key ? 0.75 : 0.35}
              strokeLinecap="round"
            />
          );
        })}
        {/* the opened holder's other holdings */}
        {opened &&
          pts.map((p, i) => {
            const it = satItems[i]!;
            const r = 5 + 17 * Math.sqrt(it.weight / maxW);
            const name = fitName(displayName(it.name), narrow ? 16 : 26);
            const textW = Math.max(name.length, it.label.length) * 6.4;
            let right = Math.cos(p.angle) >= 0;
            if (right && p.x + r + 6 + textW > W) right = false;
            else if (!right && p.x - r - 6 - textW < 0) right = true;
            const lx = p.x + (right ? r + 6 : -r - 6);
            return (
              <a key={it.key} href={it.href} aria-label={`${it.name}: ${it.label}`}>
                <line x1={opened.x} y1={opened.y} x2={p.x} y2={p.y} stroke={KIND_COLOUR[opened.slice.kind]} strokeOpacity={0.4} strokeWidth={1 + 5 * Math.sqrt(it.weight / maxW)} strokeDasharray="4 3" />
                <circle cx={p.x} cy={p.y} r={r} className="omap-sat" />
                <text x={lx} y={p.y - 1} textAnchor={right ? "start" : "end"} className="omap-node-label">
                  {name}
                </text>
                <text x={lx} y={p.y + 12} textAnchor={right ? "start" : "end"} className="omap-node-sub">
                  {it.label}
                </text>
              </a>
            );
          })}
        {/* holders */}
        {nodes.map((n) => {
          const right = Math.cos(n.angle) >= -0.01;
          const below = Math.sin(n.angle) > 0.75;
          const above = Math.sin(n.angle) < -0.75;
          const lx = above || below ? n.x : n.x + (right ? n.r + 6 : -n.r - 6);
          const ly = above ? n.y - n.r - 18 : below ? n.y + n.r + 14 : n.y - 1;
          const show = (open === null && labelled.has(n.slice.key)) || hover === n.slice.key || open === n.slice.key;
          const dim = open !== null && open !== n.slice.key;
          return (
            <g
              key={n.slice.key}
              className="omap-node"
              tabIndex={0}
              role="button"
              aria-pressed={open === n.slice.key}
              aria-label={`${n.slice.name}, ${pct(n.slice.pct)}. Show what else they own.`}
              onMouseEnter={() => setHover(n.slice.key)}
              onMouseLeave={() => setHover(null)}
              onFocus={() => setHover(n.slice.key)}
              onBlur={() => setHover(null)}
              onClick={() => setOpen(open === n.slice.key ? null : n.slice.key)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  setOpen(open === n.slice.key ? null : n.slice.key);
                }
              }}
              opacity={dim ? 0.45 : 1}
            >
              <circle cx={n.x} cy={n.y} r={n.r} fill={KIND_COLOUR[n.slice.kind]} className="omap-dot" />
              {open === n.slice.key && <circle cx={n.x} cy={n.y} r={n.r + 5} className="omap-ring" />}
              {n.r > 17 && (
                <text x={n.x} y={n.y + 4} textAnchor="middle" className="omap-dot-pct">
                  {pct(n.slice.pct)}
                </text>
              )}
              {show && (
                <>
                  <text x={lx} y={ly} textAnchor={above || below ? "middle" : right ? "start" : "end"} className="omap-node-label">
                    {fitName(displayName(n.slice.name), narrow ? 16 : 24)}
                  </text>
                  <text x={lx} y={ly + 13} textAnchor={above || below ? "middle" : right ? "start" : "end"} className="omap-node-sub">
                    {pct(n.slice.pct)} · {compact(n.slice.shares)}
                  </text>
                </>
              )}
            </g>
          );
        })}
        {/* the company */}
        <circle cx={c.x} cy={c.y} r={narrow ? 36 : 48} className="omap-centre" />
        <text x={c.x} y={c.y + 2} textAnchor="middle" className="omap-centre-text">
          {fitName(centre, narrow ? 6 : 9)}
        </text>
        <text x={c.x} y={c.y + 18} textAnchor="middle" className="omap-node-sub">
          {b.outstanding ? `${compact(b.outstanding)} sh` : ""}
        </text>
      </svg>
      <div className="omap-web-foot">
        {opened ? (
          sat.error ? (
            <span className="error">{sat.error}</span>
          ) : !sat.data ? (
            <span className="muted">Reading what {opened.slice.name} owns…</span>
          ) : (
            <>
              <strong>{sat.data.title}.</strong> {sat.data.note}{" "}
              <a href={holderHref(opened.slice)}>Open their profile</a> ·{" "}
              <button type="button" className="link-btn" onClick={() => setOpen(null)}>
                close
              </button>
            </>
          )
        ) : (
          <span className="muted">
            Click any holder to fan out what else they own (13F managers) or trade in (insiders). Line thickness and
            circle size follow the stake.
          </span>
        )}
      </div>
    </div>
  );
}

function Legend({ b }: { b: Breakdown }) {
  return (
    <div className="omap-legend">
      {b.byKind.map((k) => (
        <div key={k.kind} className="omap-key">
          <span className={`omap-swatch omap-swatch-${k.kind}`} style={{ background: k.kind === "unnamed" ? undefined : KIND_COLOUR[k.kind as SliceKind] }} />
          <div>
            <div className="omap-key-pct">{pct(k.pct)}</div>
            <div className="omap-key-label">
              {KIND_LABEL[k.kind]}
              {k.kind !== "unnamed" && k.kind !== "other_funds" && <span className="muted"> · {count(k.count)}</span>}
            </div>
          </div>
        </div>
      ))}
    </div>
  );
}

/** The headline picture of a company: who owns how much, from every filing at once. */
export function OwnershipMap({ cik, name, ticker }: { cik: number; name: string; ticker: string | null }) {
  const hv = useAsync((s) => getHolderView(cik, s, 60), [cik]);
  const ch = useAsync((s) => getCompanyHolders(cik, s), [cik]);
  const [view, setView] = useState<View>("map");
  const holders: Holders | null = ch.data?.holders ?? null;
  const ready = hv.data !== null && (ch.data !== null || ch.error !== null);
  const b = useMemo(() => {
    const d = hv.data?.holders;
    if (!d) return null;
    const out = holders?.outstanding?.shares ?? d.outstanding?.shares ?? null;
    return ownershipBreakdown(d.rows, holders ? { shares: holders.shares, managers: holders.count } : null, out);
  }, [hv.data, holders]);
  const prev = useMemo(() => new Map((holders?.rows ?? []).map((r) => [r.cik, r.prev_shares])), [holders]);

  if (hv.error) return <div className="card"><div className="error">{hv.error}</div></div>;
  if (!ready) {
    return (
      <div className="card omap-card">
        <h2>Who owns {displayName(name)}</h2>
        <div className="omap-skeleton" aria-busy="true">Reading every ownership filing…</div>
      </div>
    );
  }
  if (!b || b.slices.length === 0) return null;
  const largest = b.slices.find((s) => s.line);
  const funds = b.byKind.filter((k) => k.kind === "fund" || k.kind === "other_funds").reduce((a, k) => a + k.pct, 0);
  return (
    <div className="card omap-card">
      <div className="card-head">
        <div>
          <h2>Who owns {displayName(name)}</h2>
          <div className="sub">
            Every filing that names a holder in one picture: <Term id="13f">13F</Term> managers,{" "}
            <Term id="13d">13D</Term>/<Term id="13g">13G</Term> stakes and insiders' own reports
            {holders ? ` (13F as of ${holders.period})` : ""}. Area is share of the company.
          </div>
        </div>
        <div className="seg" role="group" aria-label="Picture">
          <button type="button" aria-pressed={view === "map"} onClick={() => setView("map")}>
            Share map
          </button>
          <button type="button" aria-pressed={view === "web"} onClick={() => setView("web")}>
            Ownership web
          </button>
        </div>
      </div>
      <p className="omap-headline">
        {b.namedPct !== null ? (
          <>
            Filings name owners of <strong>{pct(Math.min(b.namedPct, 999))}</strong> of {ticker ?? name}'s{" "}
            {compact(b.outstanding!)} shares
            {b.over ? " (more than 100%: lent shares are reported by lender and buyer)" : ""}.{" "}
          </>
        ) : (
          <>Shares outstanding are not known, so stakes are shown as a share of what the filings name. </>
        )}
        {funds > 0 && (
          <>
            Funds hold <strong>{pct(funds)}</strong>
            {largest ? (
              <>
                ; the largest single holder is <strong>{displayName(largest.name)}</strong> with <strong>{pct(largest.pct)}</strong>
              </>
            ) : null}
            .
          </>
        )}
      </p>
      <Legend b={b} />
      {view === "map" ? (
        <ShareMap b={b} prev={prev} hadPrev={holders?.prev_period != null} />
      ) : (
        <OwnershipWeb b={b} companyCik={cik} centre={ticker ?? name} />
      )}
      <div className="muted omap-foot">
        Each holder counted once at the largest amount any of their filings reports; dates differ by source (13F
        quarter end, 13D/G event date, insiders' latest trade). "All other 13F managers" is every manager not listed
        by name. What no filing names is the rest of the shares outstanding.{" "}
        <button type="button" className="link-btn" onClick={() => navigate("/company", { cik: String(cik), tab: "holders" })}>
          Full holder tables →
        </button>
      </div>
    </div>
  );
}

type PortfolioRow = import("./api").FundPosition;

/** A manager's whole 13F portfolio as one rectangle: tile = holding, colour = what they did since last quarter. */
export function PortfolioMap({ rows, total, hadPrev, prevName }: { rows: PortfolioRow[]; total: number; hadPrev: boolean; prevName: string | null }) {
  const [ref, width] = useWidth<HTMLDivElement>(900);
  const H = Math.round(Math.min(520, Math.max(300, width * 0.48)));
  const items = useMemo(() => {
    const by = new Map<string, { name: string; cik: number | null; value: number; prev: number; was: boolean }>();
    for (const r of rows) {
      if (!(r.shares > 0) || r.put_call) continue;
      const k = r.issuer_cik !== null ? `c${r.issuer_cik}` : `n${r.issuer_name}`;
      const e = by.get(k) ?? { name: r.issuer_name, cik: r.issuer_cik, value: 0, prev: 0, was: false };
      e.value += r.value_usd;
      if (r.prev_shares !== null && r.prev_shares > 0) {
        e.prev += r.prev_shares * (r.value_usd / r.shares);
        e.was = true;
      }
      by.set(k, e);
    }
    const list = [...by.entries()].map(([key, e]) => ({ key, ...e })).sort((a, b) => b.value - a.value);
    const shown = list.slice(0, 60);
    const restValue = Math.max(0, total - shown.reduce((a, e) => a + e.value, 0));
    return { shown, restValue, restCount: Math.max(0, list.length - shown.length) };
  }, [rows, total]);
  const tiles = useMemo(() => {
    const all =
      items.restCount > 0 && items.restValue > 0
        ? [
            ...items.shown,
            {
              key: "rest",
              name: `${count(items.restCount)} other holdings`,
              cik: null,
              value: items.restValue,
              prev: 0,
              was: true,
            },
          ]
        : items.shown;
    return squarifyItems(all, width, H);
  }, [items, width, H]);
  const [tip, setTip] = useState<{ t: (typeof tiles)[number]; x: number; y: number } | null>(null);
  const move = (e: { value: number; prev: number; was: boolean; key: string }) => {
    if (!hadPrev || e.key === "rest") return { colour: "var(--s1)", text: null as string | null };
    if (!e.was) return { colour: "var(--buy)", text: "new this quarter" };
    const d = e.prev > 0 ? ((e.value - e.prev) / e.prev) * 100 : 0;
    if (d >= 5) return { colour: "var(--buy)", text: `added about ${Math.round(d)}%` };
    if (d <= -5) return { colour: "var(--sell)", text: `trimmed about ${Math.round(-d)}%` };
    return { colour: "var(--axis)", text: "about the same" };
  };
  return (
    <div className="omap-wide">
      <div className="omap-legend omap-legend-sm">
        <span className="muted">
          The {count(items.shown.length)} largest holdings, area = dollars held
          {items.restCount > 0 && total > 0
            ? `, together ${pct(((total - items.restValue) / total) * 100)} of the portfolio`
            : ""}
          .
        </span>
        {hadPrev && (
          <>
            <span className="omap-key-inline"><span className="omap-swatch" style={{ background: "var(--buy)" }} /> new or added since {prevName}</span>
            <span className="omap-key-inline"><span className="omap-swatch" style={{ background: "var(--sell)" }} /> trimmed</span>
            <span className="omap-key-inline"><span className="omap-swatch" style={{ background: "var(--axis)" }} /> about the same</span>
          </>
        )}
      </div>
      <div className="omap" ref={ref} onMouseLeave={() => setTip(null)}>
        <svg width={width} height={H} role="img" aria-label={`Portfolio: ${items.shown.slice(0, 5).map((e) => `${e.name} ${pct((e.value / (total || 1)) * 100)}`).join(", ")}`}>
          {tiles.map((t) => {
            const r = t.rect;
            const m = move(t);
            const big = r.w > 64 && r.h > 32;
            const huge = r.w > 150 && r.h > 70;
            const chars = Math.floor((r.w - 14) / (huge ? 8.4 : 7));
            const body = (
              <g
                onMouseMove={(e) => {
                  const box = (e.currentTarget.ownerSVGElement as SVGSVGElement).getBoundingClientRect();
                  setTip({ t, x: e.clientX - box.left, y: e.clientY - box.top });
                }}
              >
                <rect x={r.x + 1} y={r.y + 1} width={Math.max(0, r.w - 2)} height={Math.max(0, r.h - 2)} fill={m.colour} fillOpacity={t.key === "rest" ? 0.1 : 0.28} className="omap-tile" />
                {r.h > 6 && <rect x={r.x + 1} y={r.y + 1} width={Math.max(0, r.w - 2)} height={Math.min(4, r.h - 2)} fill={m.colour} />}
                {big && (
                  <>
                    <text x={r.x + 8} y={r.y + (huge ? 26 : 20)} className={huge ? "omap-name omap-name-lg" : "omap-name"}>
                      {fitName(displayName(t.name), chars)}
                    </text>
                    <text x={r.x + 8} y={r.y + (huge ? 52 : 34)} className={huge ? "omap-pct omap-pct-lg" : "omap-pct"}>
                      {pct((t.value / (total || 1)) * 100)}
                    </text>
                    {huge && r.h > 90 && (
                      <text x={r.x + 8} y={r.y + 72} className="omap-sub">
                        {money(t.value)}
                      </text>
                    )}
                  </>
                )}
              </g>
            );
            return t.cik !== null ? (
              <a key={t.key} href={hashFor("/company", { cik: String(t.cik) })} aria-label={`${t.name}: ${money(t.value)}`}>
                {body}
              </a>
            ) : (
              <g key={t.key}>{body}</g>
            );
          })}
        </svg>
        {tip && (
          <div className="tip" style={{ left: tip.x, top: tip.y }} aria-hidden="true">
            <strong>{tip.t.key === "rest" ? `${count(items.restCount)} smaller holdings` : displayName(tip.t.name)}</strong>
            <div>
              {money(tip.t.value)} · <strong>{pct((tip.t.value / (total || 1)) * 100)}</strong> of the portfolio
            </div>
            {move(tip.t).text && <div>{move(tip.t).text}</div>}
            {tip.t.cik !== null && <div className="muted">click to open the company</div>}
          </div>
        )}
      </div>
    </div>
  );
}

function squarifyItems<T extends { value: number }>(items: T[], w: number, h: number) {
  return squarify(items, { x: 0, y: 0, w, h }).map((t) => t);
}
