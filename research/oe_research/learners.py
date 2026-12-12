"""Learners of `research.model_capacity@1` with the spec's fixed grids.

A learner is chosen once per training slice (`choose`) on an inner, purged, time-ordered
validation set, and then refitted with the chosen settings (`refit`) on any slice:
the whole training slice, or the prefixes used for out-of-fold calibration. Every
learner returns raw scores on the logit scale.
"""

from __future__ import annotations

import itertools
import warnings
from dataclasses import dataclass, field
from typing import Any, Callable, Optional

import numpy as np

from .metrics import log_loss


def _sigmoid(z):
    return 1.0 / (1.0 + np.exp(-np.clip(z, -35, 35)))


@dataclass
class Choice:
    """The grid point a learner chose, with its rounds/epochs and inner log loss."""
    learner: str
    params: dict
    rounds: int
    inner_ll: Optional[float]
    tried: list = field(default_factory=list)


class Learner:
    name: str = ""

    def choose(self, x_fit, y_fit, x_val, y_val, monotone) -> Choice:
        raise NotImplementedError

    def refit(self, choice: Choice, x, y, monotone) -> Callable[[np.ndarray], np.ndarray]:
        """Fit on (x, y) with the chosen settings; returns a raw-score function."""
        raise NotImplementedError


# ---------------------------------------------------------------- LightGBM

LGBM_GRID = [
    {"num_leaves": nl, "min_child_samples": mc}
    for nl, mc in itertools.product([15, 63], [50, 200])
]
LGBM_FIXED = {
    "objective": "binary",
    "learning_rate": 0.05,
    "feature_fraction": 0.9,
    "bagging_fraction": 0.8,
    "bagging_freq": 1,
    "lambda_l2": 1.0,
    "seed": 0,
    "deterministic": True,
    "force_row_wise": True,
    "verbosity": -1,
}
LGBM_MAX_ROUNDS = 2000
LGBM_PATIENCE = 100


class LGBM(Learner):
    def __init__(self, monotone: bool, threads: int = 0):
        self.use_monotone = monotone
        self.name = "lgbm_mono" if monotone else "lgbm_free"
        self.threads = threads

    def _params(self, grid_point, monotone):
        p = dict(LGBM_FIXED, **grid_point)
        if self.threads:
            p["num_threads"] = self.threads
        if self.use_monotone and any(monotone):
            p["monotone_constraints"] = list(monotone)
            p["monotone_constraints_method"] = "advanced"
        return p

    def choose(self, x_fit, y_fit, x_val, y_val, monotone) -> Choice:
        import lightgbm as lgb

        tried = []
        best = None
        for g in LGBM_GRID:
            params = self._params(g, monotone)
            if len(x_val) == 0:
                tried.append({**g, "rounds": 300, "inner_ll": None})
                if best is None:
                    best = Choice(self.name, g, 300, None)
                continue
            dtr = lgb.Dataset(x_fit, label=y_fit.astype(np.float64), free_raw_data=False)
            dva = lgb.Dataset(x_val, label=y_val.astype(np.float64), reference=dtr)
            booster = lgb.train(params, dtr, num_boost_round=LGBM_MAX_ROUNDS, valid_sets=[dva],
                                callbacks=[lgb.early_stopping(LGBM_PATIENCE, verbose=False)])
            rounds = max(int(booster.best_iteration or booster.current_iteration()), 1)
            ll = log_loss(y_val, booster.predict(x_val, num_iteration=rounds))
            tried.append({**g, "rounds": rounds, "inner_ll": ll})
            if best is None or best.inner_ll is None or ll < best.inner_ll:
                best = Choice(self.name, g, rounds, ll)
        best.tried = tried
        return best

    def refit(self, choice, x, y, monotone):
        import lightgbm as lgb

        params = self._params(choice.params, monotone)
        booster = lgb.train(params, lgb.Dataset(x, label=y.astype(np.float64)),
                            num_boost_round=choice.rounds)
        return lambda xx: booster.predict(xx, raw_score=True)


# ---------------------------------------------------------------- MLP

MLP_GRID = [
    {"hidden": h, "alpha": a}
    for h, a in itertools.product([(64, 32), (128, 64)], [1e-4, 1e-2])
]
MLP_MAX_EPOCHS = 200
MLP_PATIENCE = 10


class _Scaler:
    def __init__(self, x):
        self.mean = x.mean(axis=0)
        sd = x.std(axis=0)
        self.sd = np.where(sd > 1e-12, sd, 1.0)

    def __call__(self, x):
        return (x - self.mean) / self.sd


def _mlp(g):
    from sklearn.neural_network import MLPClassifier

    return MLPClassifier(hidden_layer_sizes=g["hidden"], alpha=g["alpha"], solver="adam",
                         learning_rate_init=1e-3, batch_size=512, random_state=0, shuffle=True)


def _mlp_raw(model, x):
    p = model.predict_proba(x)[:, 1]
    p = np.clip(p, 1e-12, 1 - 1e-12)
    return np.log(p) - np.log1p(-p)


class MLP(Learner):
    name = "mlp"

    def choose(self, x_fit, y_fit, x_val, y_val, monotone) -> Choice:
        tried = []
        best = None
        sc = _Scaler(x_fit)
        xf, xv = sc(x_fit), sc(x_val) if len(x_val) else x_val
        classes = np.array([False, True])
        for g in MLP_GRID:
            if len(x_val) == 0:
                tried.append({**_jsonable(g), "rounds": 30, "inner_ll": None})
                if best is None:
                    best = Choice(self.name, g, 30, None)
                continue
            m = _mlp(g)
            best_ll, best_ep, since = None, 1, 0
            with warnings.catch_warnings():
                warnings.simplefilter("ignore")
                for ep in range(1, MLP_MAX_EPOCHS + 1):
                    m.partial_fit(xf, y_fit, classes=classes)
                    ll = log_loss(y_val, m.predict_proba(xv)[:, 1])
                    if best_ll is None or ll < best_ll - 1e-7:
                        best_ll, best_ep, since = ll, ep, 0
                    else:
                        since += 1
                        if since >= MLP_PATIENCE:
                            break
            tried.append({**_jsonable(g), "rounds": best_ep, "inner_ll": best_ll})
            if best is None or best.inner_ll is None or best_ll < best.inner_ll:
                best = Choice(self.name, g, best_ep, best_ll)
        best.tried = tried
        return best

    def refit(self, choice, x, y, monotone):
        sc = _Scaler(x)
        xs = sc(x)
        m = _mlp(choice.params)
        classes = np.array([False, True])
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            for _ in range(choice.rounds):
                m.partial_fit(xs, y, classes=classes)
        return lambda xx: _mlp_raw(m, sc(xx))


def _jsonable(g: dict) -> dict:
    return {k: (list(v) if isinstance(v, tuple) else v) for k, v in g.items()}


def make(name: str, threads: int = 0) -> Learner:
    if name == "lgbm_mono":
        return LGBM(True, threads)
    if name == "lgbm_free":
        return LGBM(False, threads)
    if name == "mlp":
        return MLP()
    raise ValueError(f"unknown learner {name!r}")


BASE_LEARNERS = ["lgbm_mono", "lgbm_free", "mlp"]
ALL_LEARNERS = BASE_LEARNERS + ["blend"]
