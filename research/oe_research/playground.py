"""Free exploration on walk-forward years, stamped *exploratory*.

    from oe_research import playground as pg
    ex = pg.load("data/research/exports/insider.next_buyer.v1")
    r = pg.walk_forward(ex, lambda: HistGradientBoostingClassifier(max_iter=200))
    print(r.summary())

Any object with `fit(x, y)` and `predict_proba(x)` works. By default:
  - Price-derived columns (`size_band_ord` on legacy `next_buyer@1`) are dropped (`pure_sec=True`).
  - Purged and embargoed OOF isotonic calibration is used (`purged_calibration=True`).
  - Both the full feature set and the matched baseline (`matched_base=True`) are fitted with
    the same learner so the reported ownership value-add is apples-to-apples.

Exports hold no lockbox case, so nothing here can touch a lockbox. Every call is appended
to `data/research/explorations.tsv`. An exploratory result is a reason to write a spec,
never a finding.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Callable, Optional

import numpy as np

from .calibrate import Isotonic
from .data import (Export, calibration_blocks, folds, load_export,
                   purged_calibration_blocks)
from .metrics import SkillSummary, fnv1a_64, log_loss, skill, two_way_bootstrap_skill

load = load_export
LOG_PATH = "data/research/explorations.tsv"


def _raw(model, x):
    if hasattr(model, "decision_function"):
        try:
            return np.asarray(model.decision_function(x), dtype=np.float64)
        except Exception:  # noqa: BLE001 (estimators without a usable margin)
            pass
    p = np.clip(model.predict_proba(x)[:, 1], 1e-12, 1 - 1e-12)
    return np.log(p) - np.log1p(-p)


def _fit_fold_calibrated(xtr, ytr, ktr, gap_days: int, xte, make_model, purged: bool) -> np.ndarray:
    m = make_model()
    m.fit(xtr, ytr)
    if purged:
        pblocks = purged_calibration_blocks(ktr, gap_days)
        oof_raw, oof_y = [], []
        for fit_end, cut, end in pblocks:
            sub = make_model()
            sub.fit(xtr[:fit_end], ytr[:fit_end])
            oof_raw.append(_raw(sub, xtr[cut:end]))
            oof_y.append(ytr[cut:end])
    else:
        blocks = calibration_blocks(len(xtr))
        oof_raw, oof_y = [], []
        for cut, end in blocks:
            sub = make_model()
            sub.fit(xtr[:cut], ytr[:cut])
            oof_raw.append(_raw(sub, xtr[cut:end]))
            oof_y.append(ytr[cut:end])
    cal = Isotonic.fit(np.concatenate(oof_raw), np.concatenate(oof_y)) if oof_raw else Isotonic()
    return cal.apply(_raw(m, xte))


@dataclass
class Exploration:
    target: str
    label: str
    vs_full: SkillSummary
    vs_base: SkillSummary
    per_year: list
    matched_vs_own_base: Optional[SkillSummary] = None

    def summary(self) -> str:
        f, b = self.vs_full, self.vs_base
        ci = "—" if f.skill_ci_low is None else f"[{f.skill_ci_low:+.4f}, {f.skill_ci_high:+.4f}]"
        years = " ".join(f"{y}:{s:+.4f}" for y, s in self.per_year)
        extra = ""
        if self.matched_vs_own_base is not None:
            m = self.matched_vs_own_base
            mci = "—" if m.skill_ci_low is None else f"[{m.skill_ci_low:+.4f}, {m.skill_ci_high:+.4f}]"
            extra = f", matched vs own base {m.ll_skill:+.4f} {mci}"
        return (f"EXPLORATORY {self.target} {self.label}: skill vs logistic full {f.ll_skill:+.4f} {ci} "
                f"(unadjusted 95%){extra}, vs ref baseline {b.ll_skill:+.4f}, AUC {f.roc_auc:.4f}, "
                f"ECE {f.ece:.4f} | {years}")


def walk_forward(
    ex: Export,
    make_model: Callable[[], object],
    features: Optional[np.ndarray] = None,
    label: str = "custom",
    draws: int = 1000,
    log_path=LOG_PATH,
    pure_sec: bool = True,
    purged_calibration: bool = True,
    matched_base: bool = False,
) -> Exploration:
    """Fit `make_model()` per walk-forward fold on `features` (default: pure-SEC full set).

    Every call is appended to `log_path` (default `data/research/explorations.tsv`), so the
    number of looks at the walk-forward years is on record (EVALUATION.md item 13).
    """
    if features is None:
        x = ex.pure_sec_full if pure_sec else ex.x_full
    else:
        x = np.asarray(features, dtype=np.float64)
    if len(x) != len(ex):
        raise ValueError("features must have one row per exported case, in export order")

    xb = (ex.pure_sec_base if pure_sec else ex.x_base) if matched_base else None
    idx, probs, base_probs, per_year = [], [], [], []
    for f in folds(ex):
        ktr = ex.known_on[f.train]
        p = _fit_fold_calibrated(x[f.train], ex.y[f.train], ktr, ex.gap_days, x[f.test],
                                 make_model, purged_calibration)
        idx.append(f.test)
        probs.append(p)
        if xb is not None:
            pb = _fit_fold_calibrated(xb[f.train], ex.y[f.train], ktr, ex.gap_days, xb[f.test],
                                      make_model, purged_calibration)
            base_probs.append(pb)
        per_year.append((f.year, skill(log_loss(ex.y[f.test], p),
                                       log_loss(ex.y[f.test], ex.p_full_ref[f.test]))))
    idx = np.concatenate(idx)
    p = np.concatenate(probs)
    seed = fnv1a_64(f"exploratory|{ex.target}|{label}")
    args = (ex.month[idx], ex.issuer_cik[idx], 1, draws, seed)
    matched = (
        two_way_bootstrap_skill(ex.y[idx], p, np.concatenate(base_probs), *args)
        if matched_base else None
    )
    result = Exploration(
        ex.target,
        label,
        two_way_bootstrap_skill(ex.y[idx], p, ex.p_full_ref[idx], *args),
        two_way_bootstrap_skill(ex.y[idx], p, ex.p_base_ref[idx], *args),
        per_year,
        matched_vs_own_base=matched,
    )
    if log_path:
        _log(log_path, ex, result, x.shape[1], make_model)
    return result


def _log(path, ex: Export, r: Exploration, n_features: int, make_model) -> None:
    import time
    from pathlib import Path

    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    new = not path.exists()
    try:
        model = " ".join(repr(make_model()).split())[:300]
    except Exception:  # noqa: BLE001
        model = "?"
    m_skill = "" if r.matched_vs_own_base is None else f"{r.matched_vs_own_base.ll_skill:.6f}"
    cols = [time.strftime("%Y-%m-%dT%H:%M:%S"), ex.target, ex.meta["model_id"], r.label,
            str(n_features), model, f"{r.vs_full.ll_skill:.6f}", f"{r.vs_base.ll_skill:.6f}",
            str(r.vs_full.roc_auc), f"{r.vs_full.ece:.6f}", m_skill]
    with path.open("a", encoding="utf-8") as f:
        if new:
            f.write("when\ttarget\tmodel_id\tlabel\tfeatures\tmodel\tskill_vs_full\tskill_vs_base\tauc\tece\tmatched_skill\n")
        f.write("\t".join(c.replace("\t", " ") for c in cols) + "\n")
