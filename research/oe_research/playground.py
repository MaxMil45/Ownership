"""Free exploration on walk-forward years, stamped *exploratory*.

    from oe_research import playground as pg
    ex = pg.load("data/research/exports/insider.next_buyer.v1")
    r = pg.walk_forward(ex, lambda: HistGradientBoostingClassifier(max_iter=200))
    print(r.summary())

Any object with `fit(x, y)` and `predict_proba(x)` works. The same folds, purge and
isotonic out-of-fold calibration as `model_method@2` are applied, and the result is
compared with the pre-registered logistic arms. Exports hold no lockbox case, so
nothing here can touch a lockbox. An exploratory result is a reason to write a spec,
never a finding.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Callable, Optional

import numpy as np

from .calibrate import Isotonic
from .data import Export, calibration_blocks, folds, load_export
from .metrics import SkillSummary, fnv1a_64, two_way_bootstrap_skill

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


@dataclass
class Exploration:
    target: str
    label: str
    vs_full: SkillSummary
    vs_base: SkillSummary
    per_year: list

    def summary(self) -> str:
        f, b = self.vs_full, self.vs_base
        ci = "—" if f.skill_ci_low is None else f"[{f.skill_ci_low:+.4f}, {f.skill_ci_high:+.4f}]"
        years = " ".join(f"{y}:{s:+.4f}" for y, s in self.per_year)
        return (f"EXPLORATORY {self.target} {self.label}: skill vs logistic full {f.ll_skill:+.4f} {ci} "
                f"(unadjusted 95%), vs baseline arm {b.ll_skill:+.4f}, AUC {f.roc_auc:.4f}, "
                f"ECE {f.ece:.4f} | {years}")


def walk_forward(ex: Export, make_model: Callable[[], object], features: Optional[np.ndarray] = None,
                 label: str = "custom", draws: int = 1000, log_path=LOG_PATH) -> Exploration:
    """Fit `make_model()` per walk-forward fold on `features` (default: the full set).

    Every call is appended to `log_path` (default `data/research/explorations.tsv`), so the
    number of looks at the walk-forward years is on record (EVALUATION.md item 13).
    """
    x = ex.x_full if features is None else np.asarray(features, dtype=np.float64)
    if len(x) != len(ex):
        raise ValueError("features must have one row per exported case, in export order")
    idx, probs, per_year = [], [], []
    for f in folds(ex):
        xtr, ytr = x[f.train], ex.y[f.train]
        m = make_model()
        m.fit(xtr, ytr)
        blocks = calibration_blocks(len(f.train))
        oof_raw, oof_y = [], []
        for c, e in blocks:
            sub = make_model()
            sub.fit(xtr[:c], ytr[:c])
            oof_raw.append(_raw(sub, xtr[c:e]))
            oof_y.append(ytr[c:e])
        cal = Isotonic.fit(np.concatenate(oof_raw), np.concatenate(oof_y)) if blocks else Isotonic()
        p = cal.apply(_raw(m, x[f.test]))
        idx.append(f.test)
        probs.append(p)
        from .metrics import log_loss, skill
        per_year.append((f.year, skill(log_loss(ex.y[f.test], p),
                                       log_loss(ex.y[f.test], ex.p_full_ref[f.test]))))
    idx = np.concatenate(idx)
    p = np.concatenate(probs)
    seed = fnv1a_64(f"exploratory|{ex.target}|{label}")
    args = (ex.month[idx], ex.issuer_cik[idx], 1, draws, seed)
    result = Exploration(ex.target, label,
                         two_way_bootstrap_skill(ex.y[idx], p, ex.p_full_ref[idx], *args),
                         two_way_bootstrap_skill(ex.y[idx], p, ex.p_base_ref[idx], *args),
                         per_year)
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
    cols = [time.strftime("%Y-%m-%dT%H:%M:%S"), ex.target, ex.meta["model_id"], r.label,
            str(n_features), model, f"{r.vs_full.ll_skill:.6f}", f"{r.vs_base.ll_skill:.6f}",
            str(r.vs_full.roc_auc), f"{r.vs_full.ece:.6f}"]
    with path.open("a", encoding="utf-8") as f:
        if new:
            f.write("when\ttarget\tmodel_id\tlabel\tfeatures\tmodel\tskill_vs_full\tskill_vs_base\tauc\tece\n")
        f.write("\t".join(c.replace("\t", " ") for c in cols) + "\n")
