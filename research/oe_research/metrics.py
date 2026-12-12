"""Metrics of `model_method@1` §5, written to give the same numbers as `oe_model::metrics`.

Log loss, Brier, ROC AUC (mid-ranks), 10-bin equal-count ECE, and the two-way
(month x company) bootstrap with the same SplitMix64 stream, seed and percentile
rule, so a Python run reproduces a Rust range to the last digit.
"""

from __future__ import annotations

from dataclasses import dataclass, asdict
from typing import Optional, Sequence

import numpy as np

PROB_EPS = 1e-6
_MASK = np.uint64(0xFFFFFFFFFFFFFFFF)


def _losses(y: np.ndarray, p: np.ndarray) -> np.ndarray:
    q = np.clip(np.asarray(p, dtype=np.float64), PROB_EPS, 1.0 - PROB_EPS)
    y = np.asarray(y, dtype=bool)
    return np.where(y, -np.log(q), -np.log(1.0 - q))


def log_loss(y, p) -> float:
    if len(y) == 0:
        return 0.0
    return float(_losses(y, p).sum() / len(y))


def skill(model: float, baseline: float) -> float:
    """`1 - model / baseline` (0 when the baseline is ~0), for log loss and Brier alike."""
    return 0.0 if baseline <= 1e-12 else 1.0 - model / baseline


def brier(y, p) -> float:
    if len(y) == 0:
        return 0.0
    d = np.clip(np.asarray(p, dtype=np.float64), 0.0, 1.0) - np.asarray(y, dtype=np.float64)
    return float((d * d).sum() / len(y))


def roc_auc(y, p) -> Optional[float]:
    y = np.asarray(y, dtype=bool)
    p = np.asarray(p, dtype=np.float64)
    n_pos = int(y.sum())
    n_neg = len(y) - n_pos
    if n_pos == 0 or n_neg == 0:
        return None
    order = np.argsort(p, kind="stable")
    ps = p[order]
    ys = y[order]
    # mid-rank of each tie group (ranks start at 1)
    n = len(ps)
    starts = np.r_[0, np.flatnonzero(np.diff(ps) != 0) + 1]
    ends = np.r_[starts[1:], n]
    mid = (starts + 1 + ends) / 2.0
    ranks = np.repeat(mid, ends - starts)
    u = ranks[ys].sum() - n_pos * (n_pos + 1) / 2.0
    return float(u / (n_pos * n_neg))


@dataclass
class ReliabilityBin:
    bin: int
    count: int
    mean_pred: float
    mean_obs: float
    min_pred: float
    max_pred: float


def ece_and_reliability(y, p, num_bins: int = 10):
    y = np.asarray(y, dtype=np.float64)
    p = np.asarray(p, dtype=np.float64)
    n = len(y)
    if n == 0 or num_bins == 0:
        return 0.0, []
    order = np.argsort(p, kind="stable")
    b_count = min(num_bins, n)
    ece = 0.0
    bins = []
    for b in range(b_count):
        lo = (b * n) // b_count
        hi = ((b + 1) * n) // b_count
        if lo >= hi:
            continue
        idx = order[lo:hi]
        mp = float(p[idx].sum() / len(idx))
        mo = float(y[idx].sum() / len(idx))
        ece += (len(idx) / n) * abs(mo - mp)
        bins.append(ReliabilityBin(b + 1, len(idx), mp, mo, float(p[idx[0]]), float(p[idx[-1]])))
    return float(ece), bins


def fnv1a_64(s: str) -> int:
    h = 0xCBF29CE484222325
    for b in s.encode("utf-8"):
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def splitmix64_stream(seed: int, count: int, start: int = 0) -> np.ndarray:
    """Outputs `start+1 .. start+count` of `SplitMix64(seed).next_u64()`."""
    with np.errstate(over="ignore"):
        k = np.arange(start + 1, start + count + 1, dtype=np.uint64)
        z = np.uint64(seed) + k * np.uint64(0x9E3779B97F4A7C15)
        z = (z ^ (z >> np.uint64(30))) * np.uint64(0xBF58476D1CE4E5B9)
        z = (z ^ (z >> np.uint64(27))) * np.uint64(0x94D049BB133111EB)
        return z ^ (z >> np.uint64(31))


def _percentile(sorted_vals: np.ndarray, q: float) -> float:
    if len(sorted_vals) == 0:
        return 0.0
    x = (len(sorted_vals) - 1) * min(max(q, 0.0), 1.0)
    idx = int(np.floor(x + 0.5))  # Rust f64::round: half away from zero (x >= 0)
    return float(sorted_vals[min(idx, len(sorted_vals) - 1)])


@dataclass
class SkillSummary:
    n: int
    positives: int
    months: int
    companies: int
    ll_baseline: float
    ll_model: float
    delta_ll: float
    ll_skill: float
    skill_ci_low: Optional[float]
    skill_ci_high: Optional[float]
    delta_ci_low: Optional[float]
    delta_ci_high: Optional[float]
    brier_baseline: float
    brier_model: float
    brier_skill: float
    roc_auc: Optional[float]
    ece: float

    def to_dict(self):
        return asdict(self)


def _dense(values: Sequence) -> tuple[np.ndarray, int]:
    """First-seen dense ids, as the Rust HashMap entry order assigns them."""
    seen: dict = {}
    out = np.empty(len(values), dtype=np.int64)
    for i, v in enumerate(values):
        out[i] = seen.setdefault(v, len(seen))
    return out, len(seen)


def two_way_bootstrap_skill(y, p_model, p_base, months, companies, k_comparisons: int,
                            draws: int, seed: int) -> SkillSummary:
    y = np.asarray(y, dtype=bool)
    p_model = np.asarray(p_model, dtype=np.float64)
    p_base = np.asarray(p_base, dtype=np.float64)
    n = len(y)
    lb_all, lm_all = log_loss(y, p_base), log_loss(y, p_model)
    br_b, br_m = brier(y, p_base), brier(y, p_model)
    ece, _ = ece_and_reliability(y, p_model, 10)
    m_idx, n_m = _dense(list(months))
    c_idx, n_c = _dense(list(companies))
    loss_m = _losses(y, p_model)
    loss_b = _losses(y, p_base)
    lo = hi = dlo = dhi = None
    if n >= 20 and n_m >= 2 and n_c >= 10 and draws > 0:
        per_draw = n_m + n_c
        stream = splitmix64_stream(seed, per_draw * draws)
        skills, deltas = [], []
        for d in range(draws):
            chunk = stream[d * per_draw:(d + 1) * per_draw]
            wm = np.bincount((chunk[:n_m] % np.uint64(n_m)).astype(np.int64), minlength=n_m)
            wc = np.bincount((chunk[n_m:] % np.uint64(n_c)).astype(np.int64), minlength=n_c)
            w = (wm[m_idx] * wc[c_idx]).astype(np.float64)
            sw = w.sum()
            if sw > 0:
                lm = float((w * loss_m).sum() / sw)
                lb = float((w * loss_b).sum() / sw)
                skills.append(skill(lm, lb))
                deltas.append(lb - lm)
        if skills:
            s = np.sort(np.array(skills))
            dl = np.sort(np.array(deltas))
            alpha = min(max(0.05 / max(k_comparisons, 1), 1e-4), 0.25)
            lo, hi = _percentile(s, alpha / 2), _percentile(s, 1 - alpha / 2)
            dlo, dhi = _percentile(dl, alpha / 2), _percentile(dl, 1 - alpha / 2)
    return SkillSummary(n, int(y.sum()), n_m, n_c, lb_all, lm_all, lb_all - lm_all,
                        skill(lm_all, lb_all), lo, hi, dlo, dhi, br_b, br_m, skill(br_m, br_b),
                        roc_auc(y, p_model), ece)
