"""Self-contained HTML + SVG visual research scorecard for `research.model_capacity@2`.

Uses aggregate figures only (no per-case data, no external network calls), suitable
for direct rendering in T3 Code (`html_preview` / `html_render`) or local review.
"""

from __future__ import annotations

import html


COLORS = {
    "logit_iso": "#64748b",
    "lgbm_free": "#2563eb",
    "lgbm_mono": "#0891b2",
    "xgb": "#7c3aed",
    "catboost": "#d97706",
    "periodic_resnet": "#e11d48",
    "blend": "#059669",
}


def _esc(s) -> str:
    return html.escape(str(s))


def _fmt(v, signed=True, d=4) -> str:
    if v is None:
        return "—"
    return f"{v:+.{d}f}" if signed else f"{v:.{d}f}"


def _svg_matched_bars(target: str, learners: dict) -> str:
    names = list(learners.keys())
    w, h_row = 620, 34
    left, right, top, bot = 135, 95, 28, 30
    height = top + bot + len(names) * h_row
    vals = []
    for l in learners.values():
        m = l["matched_full_vs_base"]
        vals.append(m["ll_skill"])
        if m["skill_ci_low"] is not None:
            vals.extend([m["skill_ci_low"], m["skill_ci_high"]])
    lo = min(-0.02, min(vals) - 0.01)
    hi = max(0.08, max(vals) + 0.01)

    def sx(v: float) -> float:
        return left + (v - lo) / (hi - lo) * (w - left - right)

    zero_x = sx(0.0)
    parts = [
        f'<svg viewBox="0 0 {w} {height}" width="100%" style="max-width:{w}px;font-family:system-ui,sans-serif;font-size:12px">',
        f'<line x1="{zero_x:.1f}" y1="{top - 6}" x2="{zero_x:.1f}" y2="{height - bot + 4}" stroke="#94a3b8" stroke-dasharray="3,3" stroke-width="1.2"/>',
        f'<text x="{zero_x:.1f}" y="{top - 10}" text-anchor="middle" fill="#64748b" font-size="10">0.00 (no edge)</text>',
    ]
    for i, name in enumerate(names):
        l = learners[name]
        m = l["matched_full_vs_base"]
        y_mid = top + i * h_row + h_row / 2
        val = m["ll_skill"]
        x0, x1 = sorted([zero_x, sx(val)])
        col = COLORS.get(name, "#334155")
        parts.append(
            f'<text x="{left - 10}" y="{y_mid + 4:.1f}" text-anchor="end" fill="#1e293b" font-weight="600">{_esc(name)}</text>'
        )
        parts.append(
            f'<rect x="{x0:.1f}" y="{y_mid - 9:.1f}" width="{max(x1 - x0, 1.5):.1f}" height="18" rx="3" fill="{col}" opacity="0.82"/>'
        )
        if m["skill_ci_low"] is not None and m["skill_ci_high"] is not None:
            cx0, cx1 = sx(m["skill_ci_low"]), sx(m["skill_ci_high"])
            parts.append(
                f'<line x1="{cx0:.1f}" y1="{y_mid:.1f}" x2="{cx1:.1f}" y2="{y_mid:.1f}" stroke="#0f172a" stroke-width="1.8"/>'
                f'<line x1="{cx0:.1f}" y1="{y_mid - 4:.1f}" x2="{cx0:.1f}" y2="{y_mid + 4:.1f}" stroke="#0f172a" stroke-width="1.5"/>'
                f'<line x1="{cx1:.1f}" y1="{y_mid - 4:.1f}" x2="{cx1:.1f}" y2="{y_mid + 4:.1f}" stroke="#0f172a" stroke-width="1.5"/>'
            )
        badge = " ★" if l["candidate"] else ""
        parts.append(
            f'<text x="{w - right + 8}" y="{y_mid + 4:.1f}" fill="#0f172a" font-weight="600">{_fmt(val, True, 3)}{badge}</text>'
        )
    parts.append(
        f'<text x="{left}" y="{height - 6}" fill="#64748b" font-size="10">Matched-arm LL skill (Learner full vs same learner base; whiskers = Bonferroni k=19 CI)</text>'
    )
    parts.append("</svg>")
    return "\n".join(parts)


def _svg_reliability(learners: dict) -> str:
    w, h = 280, 260
    pad = 36
    parts = [
        f'<svg viewBox="0 0 {w} {h}" width="100%" style="max-width:{w}px;font-family:system-ui,sans-serif;font-size:11px">',
        f'<rect x="{pad}" y="{pad}" width="{w - 2 * pad}" height="{h - 2 * pad}" fill="#f8fafc" stroke="#e2e8f0"/>',
        f'<line x1="{pad}" y1="{h - pad}" x2="{w - pad}" y2="{pad}" stroke="#94a3b8" stroke-dasharray="4,3"/>',
    ]
    all_pts = [b["mean_pred"] for l in learners.values() for b in l.get("reliability", [])]
    all_pts += [b["mean_obs"] for l in learners.values() for b in l.get("reliability", [])]
    vmax = max(all_pts) if all_pts else 1.0
    vmax = min(1.0, max(vmax * 1.08, 0.05))

    def px(v: float) -> float:
        return pad + (v / vmax) * (w - 2 * pad)

    def py(v: float) -> float:
        return (h - pad) - (v / vmax) * (h - 2 * pad)

    show = [n for n in ("logit_iso", "lgbm_free", "periodic_resnet", "blend") if n in learners]
    for name in show:
        rel = learners[name].get("reliability", [])
        if not rel:
            continue
        col = COLORS.get(name, "#334155")
        pts = " ".join(f"{px(b['mean_pred']):.1f},{py(b['mean_obs']):.1f}" for b in rel)
        parts.append(f'<polyline fill="none" stroke="{col}" stroke-width="2" points="{pts}"/>')
        for b in rel:
            parts.append(f'<circle cx="{px(b["mean_pred"]):.1f}" cy="{py(b["mean_obs"]):.1f}" r="2.5" fill="{col}"/>')
    parts.append(f'<text x="{w / 2:.0f}" y="{h - 8}" text-anchor="middle" fill="#475569">Mean predicted (0 .. {vmax:.2f})</text>')
    parts.append(f'<text x="12" y="{h / 2:.0f}" text-anchor="middle" fill="#475569" transform="rotate(-90 12 {h / 2:.0f})">Observed rate</text>')
    parts.append("</svg>")
    return "\n".join(parts)


def _svg_shap(shap_summary: dict) -> str:
    ranked = shap_summary.get("mean_abs_shap", [])[:10]
    if not ranked:
        return "<p>No TreeSHAP receipts recorded.</p>"
    w, h_row = 420, 24
    left, right, top = 165, 55, 18
    height = top + len(ranked) * h_row + 22
    vmax = max(r["mean_abs_shap"] for r in ranked) or 1.0
    parts = [
        f'<svg viewBox="0 0 {w} {height}" width="100%" style="max-width:{w}px;font-family:system-ui,sans-serif;font-size:11px">',
    ]
    for i, r in enumerate(ranked):
        y = top + i * h_row
        bw = (r["mean_abs_shap"] / vmax) * (w - left - right)
        parts.append(f'<text x="{left - 8}" y="{y + 13}" text-anchor="end" fill="#1e293b">{_esc(r["feature"])}</text>')
        parts.append(f'<rect x="{left}" y="{y + 3}" width="{max(bw, 1.0):.1f}" height="14" rx="2" fill="#2563eb" opacity="0.8"/>')
        parts.append(f'<text x="{left + bw + 6:.1f}" y="{y + 13}" fill="#475569">{100 * r["share"]:.1f}%</text>')
    rho = shap_summary.get("mean_spearman")
    rho_txt = f"Cross-year rank stability (mean Spearman ρ = {rho:.3f})" if rho is not None else "TreeSHAP share"
    parts.append(f'<text x="{left}" y="{height - 4}" fill="#64748b" font-size="10">{_esc(rho_txt)}</text>')
    parts.append("</svg>")
    return "\n".join(parts)


def render_scorecard_html(r: dict) -> str:
    hw = r.get("hardware", {})
    gpu_str = hw.get("gpu_name") or "CPU only"
    sections = []
    for target, t in r["targets"].items():
        learners = t["learners"]
        rows = []
        for name, l in learners.items():
            m = l["matched_full_vs_base"]
            rf = l["full_vs_ref_full"]
            rb = l["base_vs_ref_base"]
            cox = l["cox_calibration"]
            eb = l["ece_bootstrap_95"]
            rob = l["robustness"]
            cand = '<span class="pill ok">candidate</span>' if l["candidate"] else '<span class="pill no">no</span>'
            rows.append(
                f"<tr><td><b>{_esc(name)}</b></td>"
                f"<td class='num'><b>{_fmt(m['ll_skill'])}</b></td>"
                f"<td class='num'>[{_fmt(m['skill_ci_low'])}, {_fmt(m['skill_ci_high'])}]</td>"
                f"<td class='num'>{_fmt(rb['ll_skill'])}</td>"
                f"<td class='num'>{_fmt(rf['ll_skill'])}</td>"
                f"<td class='num'>{_fmt(m['roc_auc'], False)}</td>"
                f"<td class='num'>{m['ece']:.4f} <span class='muted'>[{_fmt(eb['ci_low'], False, 3)}, {_fmt(eb['ci_high'], False, 3)}]</span></td>"
                f"<td class='num'>{_fmt(cox['slope'], False, 2)}</td>"
                f"<td class='num'>{_fmt(rob.get('company_day_weighted_skill'))}</td>"
                f"<td class='num'>{l['positive_years_matched']}/{len(l['per_year'])}</td>"
                f"<td>{cand}</td></tr>"
            )
        stripped = ", ".join(t.get("stripped_price_derived", [])) or "none"
        sections.append(f"""
        <section class="card">
          <h2>{_esc(target)} <span class="sub">({_esc(t['model_id'])} · {t['rows']:,} cases · pure-SEC features {len(t['base_features'])}→{len(t['full_features'])} · stripped: {_esc(stripped)})</span></h2>
          <div class="grid">
            <div>{_svg_matched_bars(target, learners)}</div>
            <div>{_svg_reliability(learners)}</div>
            <div>{_svg_shap(t.get('shap_lgbm_free', {}))}</div>
          </div>
          <div class="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Learner</th>
                  <th class="num">Matched skill<br>(full vs base)</th>
                  <th class="num">Adj. CI (k={r['k_comparisons']})</th>
                  <th class="num">Base vs<br>ref base</th>
                  <th class="num">Full vs<br>ref full</th>
                  <th class="num">ROC AUC</th>
                  <th class="num">ECE [95% CI]</th>
                  <th class="num">Cox slope</th>
                  <th class="num">1/day-wt<br>matched</th>
                  <th class="num">Yrs &gt; 0</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>{''.join(rows)}</tbody>
            </table>
          </div>
        </section>
        """)

    return f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{_esc(r['study'])} — Visual Scorecard</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; margin: 0; padding: 24px; background: #f1f5f9; color: #0f172a; }}
  header {{ max-width: 1280px; margin: 0 auto 20px; background: #0f172a; color: #f8fafc; padding: 20px 24px; border-radius: 12px; }}
  header h1 {{ margin: 0 0 6px; font-size: 22px; }}
  header p {{ margin: 4px 0; color: #cbd5e1; font-size: 13px; }}
  .card {{ max-width: 1280px; margin: 0 auto 20px; background: #fff; border-radius: 12px; padding: 20px 24px; box-shadow: 0 1px 3px rgba(15,23,42,.08); }}
  h2 {{ margin: 0 0 14px; font-size: 18px; }}
  .sub {{ font-size: 12px; font-weight: 400; color: #64748b; }}
  .grid {{ display: grid; grid-template-columns: 1.5fr 0.9fr 1.1fr; gap: 16px; align-items: center; margin-bottom: 16px; }}
  @media (max-width: 980px) {{ .grid {{ grid-template-columns: 1fr; }} }}
  .table-wrap {{ overflow-x: auto; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 12.5px; }}
  th, td {{ padding: 7px 8px; border-bottom: 1px solid #e2e8f0; text-align: left; }}
  th {{ background: #f8fafc; color: #334155; font-weight: 600; }}
  .num {{ text-align: right; font-variant-numeric: tabular-nums; }}
  .muted {{ color: #64748b; font-size: 11px; }}
  .pill {{ display: inline-block; padding: 2px 8px; border-radius: 999px; font-size: 11px; font-weight: 600; }}
  .pill.ok {{ background: #dcfce7; color: #166534; }}
  .pill.no {{ background: #f1f5f9; color: #64748b; }}
</style>
</head>
<body>
  <header>
    <h1>{_esc(r['study'])} — Pure-SEC Matched-Learner Research Scorecard</h1>
    <p>Spec SHA-256 <code>{_esc(r['spec_sha256'][:12])}…</code> · Run {_esc(r['started'][:10])} · Hardware: {_esc(gpu_str)} ({_esc(hw.get('cpu_count'))} CPUs) · Purged OOF isotonic calibration · Complete run: <b>{'yes' if r['complete_run'] else 'partial'}</b></p>
    <p>Walk-forward years only — zero lockbox rows exported, zero price-derived features used. Candidates require confirmation on a fresh forward lockbox (not recommendations).</p>
  </header>
  {''.join(sections)}
</body>
</html>
"""
