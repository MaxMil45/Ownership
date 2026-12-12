"""Distinct learner families for `research.model_capacity@2`, with GPU support on Colab.

Families:
  - `logit_iso`        : L2-regularized logistic regression (standardized features)
  - `lgbm_free`        : LightGBM leaf-wise GBDT (unconstrained) + exact TreeSHAP
  - `lgbm_mono`        : LightGBM leaf-wise GBDT with spec sign constraints (`next_buyer` only)
  - `xgb`              : XGBoost depth-wise GBDT (`hist`, CUDA on GPU)
  - `catboost`         : CatBoost symmetric/oblivious GBDT (GPU when available)
  - `periodic_resnet`  : PyTorch Residual Tabular Network with learnable Periodic/Fourier
                         Numerical Embeddings (Gorishniy et al., NeurIPS 2022) on GPU

Every learner implements `.choose(x_fit, y_fit, x_val, y_val, monotone)` and
`.refit(choice, x, y, monotone)` returning a callable `x -> raw_logits`.
"""

from __future__ import annotations

import itertools
import os
import warnings
from dataclasses import dataclass, field
from typing import Callable, Optional

import numpy as np

from .learners import Choice, LGBM, Learner, _jsonable
from .metrics import log_loss


def detect_hardware() -> dict:
    """Capture CPU, GPU, CUDA and ML library provenance for results.json."""
    info: dict = {"cpu_count": os.cpu_count(), "cuda": False, "gpu_name": None,
                  "gpu_vram_gb": None, "versions": {"numpy": np.__version__}}
    for mod in ("lightgbm", "xgboost", "catboost", "sklearn", "scipy", "pandas", "torch"):
        try:
            m = __import__(mod)
            info["versions"][mod] = getattr(m, "__version__", "?")
        except ImportError:
            info["versions"][mod] = None
    try:
        import torch
        if torch.cuda.is_available():
            props = torch.cuda.get_device_properties(0)
            info["cuda"] = True
            info["gpu_name"] = props.name
            info["gpu_vram_gb"] = round(props.total_memory / 1e9, 2)
            info["cuda_version"] = torch.version.cuda
    except Exception:  # noqa: BLE001
        pass
    return info


def _has_cuda() -> bool:
    try:
        import torch
        return bool(torch.cuda.is_available())
    except Exception:  # noqa: BLE001
        return False


# ---------------------------------------------------------------- Standardizers

class _Standardizer:
    def __init__(self, x: np.ndarray, signed_log1p: bool = False, clip: Optional[float] = None):
        self.signed_log1p = signed_log1p
        self.clip = clip
        u = self._pre(x)
        self.mean = np.nanmean(u, axis=0)
        self.mean = np.where(np.isfinite(self.mean), self.mean, 0.0)
        u0 = np.where(np.isfinite(u), u, self.mean)
        sd = u0.std(axis=0)
        self.sd = np.where(sd > 1e-12, sd, 1.0)

    def _pre(self, x: np.ndarray) -> np.ndarray:
        a = np.asarray(x, dtype=np.float64)
        if self.signed_log1p:
            return np.sign(a) * np.log1p(np.abs(a))
        return a

    def __call__(self, x: np.ndarray) -> np.ndarray:
        u = self._pre(x)
        u = np.where(np.isfinite(u), u, self.mean)
        z = (u - self.mean) / self.sd
        if self.clip is not None:
            z = np.clip(z, -self.clip, self.clip)
        return z


# ---------------------------------------------------------------- LogitIso

LOGIT_GRID = [{"C": c} for c in (1e-3, 1e-2, 1e-1, 1.0, 10.0)]


class LogitIso(Learner):
    """L2-regularized logistic regression (standardized) paired with purged isotonic calibration."""

    name = "logit_iso"

    def choose(self, x_fit, y_fit, x_val, y_val, monotone) -> Choice:
        from sklearn.linear_model import LogisticRegression

        sc = _Standardizer(x_fit)
        xf = sc(x_fit)
        xv = sc(x_val) if len(x_val) else x_val
        tried = []
        best = None
        for g in LOGIT_GRID:
            if len(x_val) == 0 or len(np.unique(y_fit)) < 2:
                tried.append({**g, "rounds": 1, "inner_ll": None})
                if best is None:
                    best = Choice(self.name, g, 1, None)
                continue
            with warnings.catch_warnings():
                warnings.simplefilter("ignore")
                m = LogisticRegression(C=g["C"], solver="lbfgs", max_iter=500, random_state=0)
                m.fit(xf, y_fit.astype(int))
            ll = log_loss(y_val, m.predict_proba(xv)[:, 1])
            tried.append({**g, "rounds": 1, "inner_ll": ll})
            if best is None or best.inner_ll is None or ll < best.inner_ll:
                best = Choice(self.name, g, 1, ll)
        best.tried = tried
        return best

    def tune_rounds(self, choice: Choice, x_fit, y_fit, x_val, y_val, monotone) -> int:
        return 1

    def refit(self, choice: Choice, x, y, monotone) -> Callable[[np.ndarray], np.ndarray]:
        from sklearn.linear_model import LogisticRegression

        if len(np.unique(y)) < 2:
            p = float(np.clip(np.mean(y), 1e-6, 1 - 1e-6))
            const = float(np.log(p) - np.log1p(-p))
            return lambda xx: np.full(len(xx), const, dtype=np.float64)
        sc = _Standardizer(x)
        xs = sc(x)
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            m = LogisticRegression(C=choice.params["C"], solver="lbfgs", max_iter=500, random_state=0)
            m.fit(xs, y.astype(int))
        return lambda xx: np.asarray(m.decision_function(sc(xx)), dtype=np.float64)


# ---------------------------------------------------------------- LightGBM with TreeSHAP

class LGBMWithShap(LGBM):
    """Extends `LGBM` with exact TreeSHAP feature contributions on test folds and per-block
    early stopping for Purged Blocked K-Fold Ensemble calibration."""

    def tune_rounds(self, choice: Choice, x_fit, y_fit, x_val, y_val, monotone) -> int:
        import lightgbm as lgb
        from .learners import LGBM_MAX_ROUNDS, LGBM_PATIENCE

        if len(x_val) == 0 or len(np.unique(y_fit)) < 2 or len(np.unique(y_val)) < 2:
            return choice.rounds
        params = self._params(choice.params, monotone)
        dtr = lgb.Dataset(x_fit, label=y_fit.astype(np.float64))
        dva = lgb.Dataset(x_val, label=y_val.astype(np.float64), reference=dtr)
        bst = lgb.train(
            params, dtr, num_boost_round=LGBM_MAX_ROUNDS,
            valid_sets=[dva], callbacks=[lgb.early_stopping(LGBM_PATIENCE, verbose=False)],
        )
        return max(int(bst.best_iteration), 1)

    def refit_with_booster(self, choice: Choice, x, y, monotone):
        import lightgbm as lgb

        params = self._params(choice.params, monotone)
        booster = lgb.train(params, lgb.Dataset(x, label=y.astype(np.float64)),
                            num_boost_round=choice.rounds)
        return booster, (lambda xx: booster.predict(xx, raw_score=True))

    @staticmethod
    def mean_abs_shap(booster, x: np.ndarray, feature_names: list[str]) -> dict[str, float]:
        # Exact TreeSHAP (last column is the bias/expected value).
        contrib = booster.predict(x, pred_contrib=True)
        vals = np.abs(contrib[:, :-1]).mean(axis=0)
        return {name: float(v) for name, v in zip(feature_names, vals)}


# ---------------------------------------------------------------- XGBoost

XGB_GRID = [
    {"max_depth": md, "min_child_weight": mcw}
    for md, mcw in itertools.product([4, 6], [20, 100])
]
XGB_MAX_ROUNDS = 2000
XGB_PATIENCE = 100


class XGBLearner(Learner):
    name = "xgb"

    def __init__(self, threads: int = 0, use_gpu: Optional[bool] = None):
        self.threads = threads
        self.use_gpu = _has_cuda() if use_gpu is None else use_gpu

    def _params(self, g: dict) -> dict:
        p = {
            "objective": "binary:logistic",
            "eval_metric": "logloss",
            "tree_method": "hist",
            "learning_rate": 0.05,
            "subsample": 0.8,
            "colsample_bytree": 0.9,
            "reg_lambda": 2.0,
            "seed": 0,
            "verbosity": 0,
            **g,
        }
        if self.use_gpu:
            p["device"] = "cuda"
        elif self.threads:
            p["nthread"] = self.threads
        return p

    def choose(self, x_fit, y_fit, x_val, y_val, monotone) -> Choice:
        import xgboost as xgb

        tried = []
        best = None
        for g in XGB_GRID:
            if len(x_val) == 0:
                tried.append({**g, "rounds": 300, "inner_ll": None})
                if best is None:
                    best = Choice(self.name, g, 300, None)
                continue
            params = self._params(g)
            dtr = xgb.DMatrix(x_fit, label=y_fit.astype(np.float32))
            dva = xgb.DMatrix(x_val, label=y_val.astype(np.float32))
            bst = xgb.train(
                params, dtr, num_boost_round=XGB_MAX_ROUNDS,
                evals=[(dva, "val")], early_stopping_rounds=XGB_PATIENCE,
                verbose_eval=False,
            )
            rounds = max(int(bst.best_iteration) + 1, 1)
            preds = bst.predict(dva, iteration_range=(0, rounds))
            ll = log_loss(y_val, preds)
            tried.append({**g, "rounds": rounds, "inner_ll": ll})
            if best is None or best.inner_ll is None or ll < best.inner_ll:
                best = Choice(self.name, g, rounds, ll)
        best.tried = tried
        return best

    def tune_rounds(self, choice: Choice, x_fit, y_fit, x_val, y_val, monotone) -> int:
        import xgboost as xgb

        if len(x_val) == 0 or len(np.unique(y_fit)) < 2 or len(np.unique(y_val)) < 2:
            return choice.rounds
        params = self._params(choice.params)
        dtr = xgb.DMatrix(x_fit, label=y_fit.astype(np.float32))
        dva = xgb.DMatrix(x_val, label=y_val.astype(np.float32))
        bst = xgb.train(
            params, dtr, num_boost_round=XGB_MAX_ROUNDS,
            evals=[(dva, "val")], early_stopping_rounds=XGB_PATIENCE,
            verbose_eval=False,
        )
        return max(int(bst.best_iteration) + 1, 1)

    def refit(self, choice: Choice, x, y, monotone) -> Callable[[np.ndarray], np.ndarray]:
        import xgboost as xgb

        params = self._params(choice.params)
        dtr = xgb.DMatrix(x, label=y.astype(np.float32))
        bst = xgb.train(params, dtr, num_boost_round=choice.rounds, verbose_eval=False)
        return lambda xx: np.asarray(
            bst.predict(xgb.DMatrix(xx), output_margin=True), dtype=np.float64
        )


# ---------------------------------------------------------------- CatBoost

CAT_GRID = [
    {"depth": d, "l2_leaf_reg": l2}
    for d, l2 in itertools.product([4, 6], [3.0, 15.0])
]
CAT_MAX_ROUNDS = 2000
CAT_PATIENCE = 100


class CatBoostLearner(Learner):
    name = "catboost"

    def __init__(self, threads: int = 0, use_gpu: Optional[bool] = None):
        self.threads = threads
        self.use_gpu = _has_cuda() if use_gpu is None else use_gpu

    def _fit_cb(self, g: dict, x_fit, y_fit, x_val=None, y_val=None, iterations=CAT_MAX_ROUNDS):
        from catboost import CatBoostClassifier

        def make(task_type: str):
            kw = dict(
                loss_function="Logloss",
                eval_metric="Logloss",
                learning_rate=0.05,
                iterations=iterations,
                depth=g["depth"],
                l2_leaf_reg=g["l2_leaf_reg"],
                random_seed=0,
                verbose=False,
                allow_writing_files=False,
                task_type=task_type,
            )
            if task_type == "CPU" and self.threads:
                kw["thread_count"] = self.threads
            return CatBoostClassifier(**kw)

        task = "GPU" if self.use_gpu else "CPU"
        try:
            m = make(task)
            if x_val is not None:
                m.fit(x_fit, y_fit.astype(int), eval_set=(x_val, y_val.astype(int)),
                      early_stopping_rounds=CAT_PATIENCE, use_best_model=True)
            else:
                m.fit(x_fit, y_fit.astype(int))
            return m
        except Exception:  # noqa: BLE001 (fallback if GPU fails on tiny/degenerate fold)
            if task == "GPU":
                m = make("CPU")
                if x_val is not None:
                    m.fit(x_fit, y_fit.astype(int), eval_set=(x_val, y_val.astype(int)),
                          early_stopping_rounds=CAT_PATIENCE, use_best_model=True)
                else:
                    m.fit(x_fit, y_fit.astype(int))
                return m
            raise

    def choose(self, x_fit, y_fit, x_val, y_val, monotone) -> Choice:
        tried = []
        best = None
        for g in CAT_GRID:
            if len(x_val) == 0:
                tried.append({**g, "rounds": 300, "inner_ll": None})
                if best is None:
                    best = Choice(self.name, g, 300, None)
                continue
            m = self._fit_cb(g, x_fit, y_fit, x_val, y_val, iterations=CAT_MAX_ROUNDS)
            bi = m.get_best_iteration()
            rounds = max(int(bi) + 1 if bi is not None else int(m.tree_count_), 1)
            ll = log_loss(y_val, m.predict_proba(x_val)[:, 1])
            tried.append({**g, "rounds": rounds, "inner_ll": ll})
            if best is None or best.inner_ll is None or ll < best.inner_ll:
                best = Choice(self.name, g, rounds, ll)
        best.tried = tried
        return best

    def tune_rounds(self, choice: Choice, x_fit, y_fit, x_val, y_val, monotone) -> int:
        if len(x_val) == 0 or len(np.unique(y_fit)) < 2 or len(np.unique(y_val)) < 2:
            return choice.rounds
        m = self._fit_cb(choice.params, x_fit, y_fit, x_val, y_val, iterations=CAT_MAX_ROUNDS)
        bi = m.get_best_iteration()
        return max(int(bi) + 1 if bi is not None else int(m.tree_count_), 1)

    def refit(self, choice: Choice, x, y, monotone) -> Callable[[np.ndarray], np.ndarray]:
        m = self._fit_cb(choice.params, x, y, iterations=choice.rounds)
        return lambda xx: np.asarray(m.predict(xx, prediction_type="RawFormulaVal"), dtype=np.float64)


# ---------------------------------------------------------------- PeriodicResNet (PyTorch GPU)

RESNET_GRID = [
    {"width": w, "dropout": d}
    for w, d in itertools.product([128, 256], [0.1, 0.25])
]
RESNET_MAX_EPOCHS = 40
RESNET_PATIENCE = 6
RESNET_BATCH = 1024
RESNET_NFREQ = 16


def _build_periodic_resnet(n_features: int, width: int, dropout: float, n_freq: int = RESNET_NFREQ):
    import math
    import torch
    import torch.nn as nn

    class PeriodicEmbeddings(nn.Module):
        def __init__(self, d_in: int, k: int, sigma: float = 0.1):
            super().__init__()
            self.coeffs = nn.Parameter(torch.randn(d_in, k) * sigma)

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            # x: (B, d_in) -> (B, d_in, k)
            v = (2.0 * math.pi) * x.unsqueeze(-1) * self.coeffs.unsqueeze(0)
            return torch.cat([torch.sin(v), torch.cos(v)], dim=-1).flatten(1)

    class ResBlock(nn.Module):
        def __init__(self, d: int, p: float):
            super().__init__()
            self.net = nn.Sequential(
                nn.LayerNorm(d),
                nn.Linear(d, d),
                nn.SiLU(),
                nn.Dropout(p),
                nn.Linear(d, d),
            )

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            return x + self.net(x)

    class PeriodicResNet(nn.Module):
        def __init__(self):
            super().__init__()
            self.emb = PeriodicEmbeddings(n_features, n_freq)
            self.proj = nn.Sequential(
                nn.Linear(n_features * 2 * n_freq, width),
                nn.SiLU(),
            )
            self.block1 = ResBlock(width, dropout)
            self.block2 = ResBlock(width, dropout)
            self.head = nn.Sequential(
                nn.LayerNorm(width),
                nn.SiLU(),
                nn.Linear(width, 1),
            )

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            h = self.proj(self.emb(x))
            h = self.block2(self.block1(h))
            return self.head(h).squeeze(-1)

    return PeriodicResNet()


class PeriodicResNetLearner(Learner):
    """PyTorch GPU Residual Tabular Network with learnable Periodic Numerical Embeddings
    (Gorishniy et al., NeurIPS 2022) — designed specifically for heavy-tailed tabular inputs."""

    name = "periodic_resnet"

    def __init__(self, use_gpu: Optional[bool] = None, max_epochs: int = RESNET_MAX_EPOCHS):
        self.use_gpu = _has_cuda() if use_gpu is None else use_gpu
        self.max_epochs = max_epochs

    def _device(self):
        import torch
        return torch.device("cuda" if self.use_gpu and torch.cuda.is_available() else "cpu")

    def _train_model(self, g: dict, x_fit: np.ndarray, y_fit: np.ndarray,
                     x_val: Optional[np.ndarray], y_val: Optional[np.ndarray],
                     epochs: int):
        import torch
        import torch.nn as nn

        torch.manual_seed(0)
        if torch.cuda.is_available():
            torch.cuda.manual_seed_all(0)
        dev = self._device()
        model = _build_periodic_resnet(x_fit.shape[1], g["width"], g["dropout"]).to(dev)
        opt = torch.optim.AdamW(model.parameters(), lr=1e-3, weight_decay=1e-4)
        sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=max(epochs, 1))
        loss_fn = nn.BCEWithLogitsLoss()

        # Keep full fold tensor on GPU (<= 20 MB for 200k x 16 float32) for zero DataLoader overhead.
        xf_t = torch.as_tensor(x_fit, dtype=torch.float32, device=dev)
        yf_t = torch.as_tensor(y_fit, dtype=torch.float32, device=dev)
        n = len(xf_t)
        gen = torch.Generator(device=dev)
        gen.manual_seed(0)

        xv_t = torch.as_tensor(x_val, dtype=torch.float32, device=dev) if x_val is not None else None
        best_ll = None
        best_ep = 1
        since = 0

        for ep in range(1, epochs + 1):
            model.train()
            perm = torch.randperm(n, generator=gen, device=dev)
            for start in range(0, n, RESNET_BATCH):
                idx = perm[start:start + RESNET_BATCH]
                opt.zero_grad(set_to_none=True)
                logits = model(xf_t[idx])
                loss = loss_fn(logits, yf_t[idx])
                loss.backward()
                torch.nn.utils.clip_grad_norm_(model.parameters(), 2.0)
                opt.step()
            sched.step()
            if xv_t is not None and y_val is not None:
                model.eval()
                with torch.no_grad():
                    probs = []
                    for s in range(0, len(xv_t), 4096):
                        probs.append(torch.sigmoid(model(xv_t[s:s + 4096])).cpu().numpy())
                    p_val = np.concatenate(probs)
                ll = log_loss(y_val, p_val)
                if best_ll is None or ll < best_ll - 1e-6:
                    best_ll, best_ep, since = ll, ep, 0
                else:
                    since += 1
                    if since >= RESNET_PATIENCE:
                        break
        return model, best_ep, best_ll

    def choose(self, x_fit, y_fit, x_val, y_val, monotone) -> Choice:
        sc = _Standardizer(x_fit, signed_log1p=True, clip=10.0)
        xf = sc(x_fit)
        xv = sc(x_val) if len(x_val) else None
        tried = []
        best = None
        for g in RESNET_GRID:
            if xv is None or len(x_val) == 0:
                tried.append({**g, "rounds": 15, "inner_ll": None})
                if best is None:
                    best = Choice(self.name, g, 15, None)
                continue
            _, ep, ll = self._train_model(g, xf, y_fit, xv, y_val, epochs=self.max_epochs)
            tried.append({**g, "rounds": ep, "inner_ll": ll})
            if best is None or best.inner_ll is None or (ll is not None and ll < best.inner_ll):
                best = Choice(self.name, g, ep, ll)
        best.tried = tried
        return best

    def tune_rounds(self, choice: Choice, x_fit, y_fit, x_val, y_val, monotone) -> int:
        if len(x_val) == 0 or len(np.unique(y_fit)) < 2 or len(np.unique(y_val)) < 2:
            return choice.rounds
        sc = _Standardizer(x_fit, signed_log1p=True, clip=10.0)
        _, ep, _ = self._train_model(
            choice.params, sc(x_fit), y_fit, sc(x_val), y_val, epochs=self.max_epochs
        )
        return max(int(ep), 1)

    def refit(self, choice: Choice, x, y, monotone) -> Callable[[np.ndarray], np.ndarray]:
        import torch

        sc = _Standardizer(x, signed_log1p=True, clip=10.0)
        xs = sc(x)
        model, _, _ = self._train_model(choice.params, xs, y, None, None, epochs=choice.rounds)
        dev = self._device()
        model.eval()

        def score(xx: np.ndarray) -> np.ndarray:
            xt = torch.as_tensor(sc(xx), dtype=torch.float32, device=dev)
            out = []
            with torch.no_grad():
                for s in range(0, len(xt), 4096):
                    out.append(model(xt[s:s + 4096]).cpu().numpy())
            return np.concatenate(out).astype(np.float64)

        return score


def make_v2(name: str, threads: int = 0, use_gpu: Optional[bool] = None) -> Learner:
    if name == "logit_iso":
        return LogitIso()
    if name == "lgbm_free":
        return LGBMWithShap(False, threads)
    if name == "lgbm_mono":
        return LGBMWithShap(True, threads)
    if name == "xgb":
        return XGBLearner(threads=threads, use_gpu=use_gpu)
    if name == "catboost":
        return CatBoostLearner(threads=threads, use_gpu=use_gpu)
    if name == "periodic_resnet":
        return PeriodicResNetLearner(use_gpu=use_gpu)
    raise ValueError(f"unknown v2 learner {name!r}")


V2_NONLINEAR_BASE = ["lgbm_free", "lgbm_mono", "xgb", "catboost", "periodic_resnet"]
V2_ALL_LEARNERS = ["logit_iso"] + V2_NONLINEAR_BASE + ["blend"]


def learners_for_target(monotone: list[int], requested: Optional[list[str]] = None) -> list[str]:
    """Drop `lgbm_mono` on targets that have zero sign constraints (no wasted comparisons)."""
    has_constraints = any(m != 0 for m in monotone)
    pool = list(requested) if requested is not None else list(V2_ALL_LEARNERS)
    if not has_constraints:
        pool = [n for n in pool if n != "lgbm_mono"]
    return pool
