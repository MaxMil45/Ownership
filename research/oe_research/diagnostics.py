"""Publication-grade scientific diagnostics for `research.model_capacity@2` and playground runs.

Goes beyond scalar log-loss / AUC:
  - Two-way (month x company) bootstrap 95% CI on 10-bin ECE
  - Cox calibration intercept and slope (`y ~ a + b * logit(p)`)
  - Murphy (1973) exact 3-term Brier decomposition (Reliability, Resolution, Uncertainty)
  - Cluster & concentration robustness (company-day inverse weighting, singleton-day,
    leave-top-10-companies-out)
  - Feature attribution stability (cross-year Spearman rank correlation of TreeSHAP)
  - Regime-shift & yearly drift monitor (base rate vs mean prediction, yearly Cox slope)
"""

from __future__ import annotations

from typing import Optional

import numpy as np
from scipy.optimize import minimize
from scipy.stats import spearmanr

from .metrics import (PROB_EPS, _dense, _losses, _percentile, brier, ece_and_reliability,
                      log_loss, skill, splitmix64_stream)


def _logit(p: np.ndarray) -> np.ndarray:
    q = np.clip(np.asarray(p, dtype=np.float64), PROB_EPS, 1.0 - PROB_EPS)
    return np.log(q) - np.log1p(-q)


def bootstrap_ece_ci(y, p, months, companies, draws: int = 500, seed: int = 0,
                     num_bins: int = 10) -> dict:
    """Two-way (month x company) bootstrap 95% CI for equal-count ECE."""
    y = np.asarray(y, dtype=np.float64)
    p = np.asarray(p, dtype=np.float64)
    n = len(y)
    point, _ = ece_and_reliability(y, p, num_bins)
    m_idx, n_m = _dense(list(months))
    c_idx, n_c = _dense(list(companies))
    if n < 20 or n_m < 2 or n_c < 10 or draws <= 0:
        return {"ece": float(point), "ci_low": None, "ci_high": None, "draws": 0}
    order = np.argsort(p, kind="stable")
    ps = p[order]
    ys = y[order]
    ms = m_idx[order]
    cs = c_idx[order]
    b_count = min(num_bins, n)
    bounds = [((b * n) // b_count, ((b + 1) * n) // b_count) for b in range(b_count)]
    per_draw = n_m + n_c
    stream = splitmix64_stream(seed, per_draw * draws)
    vals = []
    for d in range(draws):
        chunk = stream[d * per_draw:(d + 1) * per_draw]
        wm = np.bincount((chunk[:n_m] % np.uint64(n_m)).astype(np.int64), minlength=n_m)
        wc = np.bincount((chunk[n_m:] % np.uint64(n_c)).astype(np.int64), minlength=n_c)
        w = (wm[ms] * wc[cs]).astype(np.float64)
        sw = w.sum()
        if sw <= 0:
            continue
        ece_d = 0.0
        for lo, hi in bounds:
            if lo >= hi:
                continue
            wb = w[lo:hi]
            swb = wb.sum()
            if swb <= 0:
                continue
            mp = float((wb * ps[lo:hi]).sum() / swb)
            mo = float((wb * ys[lo:hi]).sum() / swb)
            ece_d += (swb / sw) * abs(mo - mp)
        vals.append(ece_d)
    if not vals:
        return {"ece": float(point), "ci_low": None, "ci_high": None, "draws": 0}
    arr = np.sort(np.array(vals))
    return {
        "ece": float(point),
        "ci_low": _percentile(arr, 0.025),
        "ci_high": _percentile(arr, 0.975),
        "draws": len(vals),
    }


def cox_calibration(y, p) -> dict:
    """Fit logistic recalibration `logit(P(y=1)) = intercept + slope * logit(p)`.

    Ideal calibration has `intercept = 0.0` (no base-rate shift) and `slope = 1.0`
    (neither overconfident [<1] nor underconfident [>1]).
    """
    y = np.asarray(y, dtype=np.float64)
    z = _logit(p)
    if len(y) < 10 or y.sum() == 0 or y.sum() == len(y) or float(np.std(z)) < 1e-12:
        return {"intercept": None, "slope": None}

    def nll_and_grad(theta):
        a, b = theta
        eta = np.clip(a + b * z, -35.0, 35.0)
        q = 1.0 / (1.0 + np.exp(-eta))
        # Tiny L2 ridge (1e-8) prevents divergence on separable toy inputs.
        nll = float(np.mean(np.logaddexp(0.0, eta) - y * eta) + 0.5e-8 * (a * a + (b - 1.0) ** 2))
        diff = (q - y) / len(y)
        ga = float(diff.sum() + 1e-8 * a)
        gb = float((diff * z).sum() + 1e-8 * (b - 1.0))
        return nll, np.array([ga, gb], dtype=np.float64)

    res = minimize(nll_and_grad, np.array([0.0, 1.0]), jac=True, method="BFGS")
    return {"intercept": float(res.x[0]), "slope": float(res.x[1])}


def brier_decomposition(y, p, num_bins: int = 10) -> dict:
    """Murphy (1973) exact 3-term decomposition: Brier = Reliability - Resolution + Uncertainty.

    - Uncertainty = o_bar * (1 - o_bar) (inherent label entropy of the dataset)
    - Resolution  = sum_k (n_k / N) * (o_k - o_bar)^2 (higher = sharper separation)
    - Reliability = sum_k (n_k / N) * (f_k - o_k)^2 (lower = better calibration)
    """
    y = np.asarray(y, dtype=np.float64)
    p = np.clip(np.asarray(p, dtype=np.float64), 0.0, 1.0)
    n = len(y)
    if n == 0:
        return {"brier": 0.0, "reliability": 0.0, "resolution": 0.0, "uncertainty": 0.0}
    o_bar = float(y.mean())
    uncertainty = o_bar * (1.0 - o_bar)
    _, bins = ece_and_reliability(y, p, num_bins)
    rel = sum((b.count / n) * (b.mean_pred - b.mean_obs) ** 2 for b in bins)
    res = sum((b.count / n) * (b.mean_obs - o_bar) ** 2 for b in bins)
    return {
        "brier": brier(y, p),
        "reliability": float(rel),
        "resolution": float(res),
        "uncertainty": float(uncertainty),
    }


def _weighted_skill(y, p_model, p_base, weights: Optional[np.ndarray] = None) -> Optional[float]:
    if len(y) == 0:
        return None
    lm = _losses(y, p_model)
    lb = _losses(y, p_base)
    if weights is None:
        return skill(float(lm.mean()), float(lb.mean()))
    sw = float(weights.sum())
    if sw <= 0:
        return None
    return skill(float((weights * lm).sum() / sw), float((weights * lb).sum() / sw))


def cluster_and_concentration_checks(y, p_model, p_base, issuer_cik, known_on,
                                     same_day: Optional[np.ndarray] = None) -> dict:
    """Check whether matched skill survives company-day de-duplication, singleton days, and
    dropping the 10 most frequent companies (catches single-company/cluster artefacts)."""
    y = np.asarray(y, dtype=bool)
    p_model = np.asarray(p_model, dtype=np.float64)
    p_base = np.asarray(p_base, dtype=np.float64)
    ciks = np.asarray(issuer_cik, dtype=np.int64)
    days = np.asarray(known_on).astype(str)
    n = len(y)
    if n == 0:
        return {}

    # Company-day cluster sizes -> inverse weighting (each company-day counts once).
    keys = [f"{c}|{d}" for c, d in zip(ciks, days)]
    counts: dict[str, int] = {}
    for k in keys:
        counts[k] = counts.get(k, 0) + 1
    day_sizes = np.array([counts[k] for k in keys], dtype=np.float64)
    inv_w = 1.0 / day_sizes

    # Company concentration and leave-top-10-companies-out skill.
    uniq_c, cnt_c = np.unique(ciks, return_counts=True)
    order = np.argsort(-cnt_c)
    top1_share = float(cnt_c[order[0]] / n) if len(cnt_c) else 0.0
    top10_ciks = set(uniq_c[order[:10]].tolist())
    top10_mask = np.isin(ciks, list(top10_ciks))
    top10_share = float(top10_mask.mean())
    keep = ~top10_mask

    out = {
        "unit_weighted_skill": _weighted_skill(y, p_model, p_base),
        "company_day_weighted_skill": _weighted_skill(y, p_model, p_base, inv_w),
        "share_in_clusters_ge5": float((day_sizes >= 5).mean()),
        "top1_company_share": top1_share,
        "top10_company_share": top10_share,
        "leave_top10_companies_skill": (
            _weighted_skill(y[keep], p_model[keep], p_base[keep]) if keep.sum() >= 20 else None
        ),
    }
    if same_day is not None:
        sd = np.asarray(same_day, dtype=np.float64)
        single = sd == 0
        out["singleton_day_n"] = int(single.sum())
        out["singleton_day_skill"] = (
            _weighted_skill(y[single], p_model[single], p_base[single]) if single.sum() >= 20 else None
        )
    return out


def feature_stability(per_year_shap: dict[int, dict[str, float]]) -> dict:
    """Aggregate mean |SHAP| per feature across folds and measure rank stability across years."""
    if not per_year_shap:
        return {"mean_abs_shap": [], "mean_spearman": None, "min_spearman": None, "years": []}
    years = sorted(per_year_shap.keys())
    names = list(per_year_shap[years[0]].keys())
    mat = np.array([[per_year_shap[yr].get(f, 0.0) for f in names] for yr in years], dtype=np.float64)
    pooled = mat.mean(axis=0)
    total = float(pooled.sum())
    order = np.argsort(-pooled)
    ranked = [
        {
            "feature": names[i],
            "mean_abs_shap": float(pooled[i]),
            "share": float(pooled[i] / total) if total > 0 else 0.0,
            "by_year": {str(yr): float(mat[yi, i]) for yi, yr in enumerate(years)},
        }
        for i in order
    ]
    rhos = []
    if len(years) >= 2 and len(names) >= 3:
        for i in range(len(years)):
            for j in range(i + 1, len(years)):
                rho, _ = spearmanr(mat[i], mat[j])
                if np.isfinite(rho):
                    rhos.append(float(rho))
    return {
        "mean_abs_shap": ranked,
        "mean_spearman": float(np.mean(rhos)) if rhos else None,
        "min_spearman": float(np.min(rhos)) if rhos else None,
        "years": years,
    }


def regime_drift(y, p, years) -> list[dict]:
    """Per-year base-rate shift, calibration bias, ECE, and Cox calibration slope."""
    y = np.asarray(y, dtype=bool)
    p = np.asarray(p, dtype=np.float64)
    years = np.asarray(years, dtype=np.int64)
    out = []
    for yr in sorted(np.unique(years).tolist()):
        m = years == yr
        yy, pp = y[m], p[m]
        br = float(yy.mean())
        mp = float(pp.mean())
        ece, _ = ece_and_reliability(yy, pp, 10)
        cox = cox_calibration(yy, pp)
        out.append({
            "year": int(yr),
            "n": int(len(yy)),
            "positives": int(yy.sum()),
            "base_rate": br,
            "mean_pred": mp,
            "bias": mp - br,
            "ece": float(ece),
            "cox_intercept": cox["intercept"],
            "cox_slope": cox["slope"],
        })
    return out
