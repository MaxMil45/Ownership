"""`research.sequence_transformer@1`: Round 3b, a filing-sequence Transformer against the
frozen `r2_filings` LightGBM winners (spec `research/specs/sequence_transformer.v1.md`).

Same cases, folds and Purged Blocked K-Fold Ensemble calibration as
`research.feature_headroom@1`; the only new input is the issuer's recent filings as a
dated token sequence (written by `oe model-export --sequences`).
"""

from __future__ import annotations

import hashlib
import json
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Optional

import numpy as np

from . import diagnostics as D
from . import headroom as H
from .calibrate import Isotonic
from .capacity import log
from .data import (Round2Export, folds, inner_split, load_round2_export,
                   purged_kfold_blocks)
from .metrics import (brier, ece_and_reliability, fnv1a_64, log_loss, roc_auc, skill,
                      two_way_bootstrap_skill)

STUDY_ID = "research.sequence_transformer@1"
SPEC_PATH = Path(__file__).resolve().parents[1] / "specs" / "sequence_transformer.v1.md"
K_COMPARISONS = 4
DRAWS = 1000
ECE_DRAWS = 500
N_KBLOCKS = 4
INNER_BLOCK_VAL_SHARE = 0.20
ADOPT_MIN_LIFT = 0.015
ADOPT_MAX_ECE = 0.02
ADOPT_MAX_COX_ABS_INTERCEPT = 0.20

MAX_TOKENS = 64
RECORD_BYTES = 8
MAX_AGE_DAYS = 730
SEEDS = (0, 1)
LR_GRID = (3e-4, 1e-3)
MAX_EPOCHS = 12
PATIENCE = 2
BATCH = 512
D_MODEL = 64
N_HEADS = 4
N_LAYERS = 2
FFN = 128
DROPOUT = 0.1
WEIGHT_DECAY = 0.01
N_KINDS = 9  # 0 = padding, 1..8
UNITS_HARD_STOP = 12.0

# Per-fold log-loss of `lgbm_free` in `research/results/feature_headroom.v1.md`
# (`data/research/runs/feature_headroom.v1/results.json`), for the spec's reproduction check
# (matched skill over `base` within +-0.0005 on every fold).
REFERENCE_LL = {
    "next_buyer": {
        "base": {2019: 0.58187, 2020: 0.63817, 2021: 0.60056, 2022: 0.61952, 2023: 0.61295, 2024: 0.59979},
        "r2_filings": {2019: 0.55432, 2020: 0.59967, 2021: 0.56677, 2022: 0.57743, 2023: 0.55908, 2024: 0.55349},
    },
    "sale_follows_notice": {
        "base": {2024: 0.33706, 2025: 0.31191},
        "r2_filings": {2024: 0.28735, 2025: 0.27504},
    },
}
REPRODUCTION_TOLERANCE = 0.0005

TEST_ARMS = ("seq_only", "seq_plus_tab")
BENCH = (
    ("base", "lgbm_free"),
    ("r1_full", "lgbm_free"),
    ("r2_filings", "lgbm_free"),
    ("r2_filings", "periodic_resnet"),
)
REF = ("r2_filings", "lgbm_free")


def spec_sha256() -> str:
    return hashlib.sha256(SPEC_PATH.read_bytes().replace(b"\r", b"")).hexdigest()


# ------------------------------------------------------------------ data

@dataclass
class SeqData:
    """Token arrays aligned to the rows of a `Round2Export` (rows in time order)."""

    kind: np.ndarray  # (n, L) uint8
    role: np.ndarray
    vbin: np.ndarray
    flag: np.ndarray
    sub: np.ndarray  # (n, L) uint16
    age: np.ndarray  # (n, L) uint16
    meta: dict

    def __len__(self) -> int:
        return len(self.kind)


def load_sequences(seq_dir, ex: Round2Export) -> SeqData:
    """Read `tokens.bin` / `cases.csv` / `meta.json` and align them to `ex` by `case_ref`."""
    import pandas as pd

    d = Path(seq_dir)
    meta = json.loads((d / "meta.json").read_text(encoding="utf-8"))
    problems = check_sequence_meta(meta, ex)
    if problems:
        raise ValueError(f"{d}: " + "; ".join(problems))
    cases = pd.read_csv(d / "cases.csv", dtype={"case_ref": str, "known_on": str})
    raw = np.fromfile(d / "tokens.bin", dtype=np.uint8)
    n = len(cases)
    if raw.size != n * MAX_TOKENS * RECORD_BYTES:
        raise ValueError(f"{d}: tokens.bin size does not match cases.csv")
    rec = raw.reshape(n, MAX_TOKENS, RECORD_BYTES)
    order = {c: i for i, c in enumerate(cases["case_ref"].to_numpy())}
    if len(order) != n:
        raise ValueError(f"{d}: duplicate case_ref")
    if set(order) != set(ex.case_ref):
        raise ValueError(f"{d}: cases differ from the Round 2 export")
    pos = np.fromiter((order[c] for c in ex.case_ref), dtype=np.int64, count=len(ex))
    if not (cases["known_on"].to_numpy()[pos] == ex.known_on.astype(str)).all():
        raise ValueError(f"{d}: known_on differs from the Round 2 export")
    rec = rec[pos]
    sub = np.ascontiguousarray(rec[:, :, 4:6]).view("<u2")[:, :, 0]
    age = np.ascontiguousarray(rec[:, :, 6:8]).view("<u2")[:, :, 0]
    out = SeqData(
        kind=np.ascontiguousarray(rec[:, :, 0]),
        role=np.ascontiguousarray(rec[:, :, 1]),
        vbin=np.ascontiguousarray(rec[:, :, 2]),
        flag=np.ascontiguousarray(rec[:, :, 3]),
        sub=sub.astype(np.uint16),
        age=age.astype(np.uint16),
        meta=meta,
    )
    problems = check_tokens(out)
    if problems:
        raise ValueError(f"{d}: " + "; ".join(problems))
    return out


def check_sequence_meta(meta: dict, ex: Optional[Round2Export] = None) -> list[str]:
    """Lockbox, pure-SEC and layout checks of a `sequence.v1` meta.json."""
    problems = []
    if meta.get("schema") != "sequence.v1":
        problems.append(f"schema {meta.get('schema')!r} is not 'sequence.v1'")
    if meta.get("track") == 2 or meta.get("survivors_only") or meta.get("price_derived"):
        problems.append("price-dependent or Track 2 sequence export")
    if meta.get("max_tokens") != MAX_TOKENS or meta.get("record_bytes") != RECORD_BYTES:
        problems.append("token layout differs from this code")
    if meta.get("max_age_days") != MAX_AGE_DAYS:
        problems.append("max_age_days differs from this code")
    if str(meta.get("max_known_on", "")) >= str(meta.get("lockbox_start", "")):
        problems.append("a case on or after the lockbox start")
    if ex is not None and meta.get("lockbox_start") != ex.meta.get("lockbox_start"):
        problems.append("lockbox start differs from the Round 2 export")
    return problems


def check_tokens(sd: SeqData) -> list[str]:
    problems = []
    kinds = set(int(k) for k in sd.meta.get("kinds", []))
    seen = set(np.unique(sd.kind).tolist()) - {0}
    if not seen <= kinds:
        problems.append(f"token kinds {sorted(seen - kinds)} are not in this target's list")
    nonpad = sd.kind > 0
    if (sd.age[nonpad] > MAX_AGE_DAYS).any():
        problems.append("a token older than 730 days")
    # Left aligned: once padding starts it stays.
    if (np.diff(nonpad.astype(np.int8), axis=1) > 0).any():
        problems.append("padding before a token (not left aligned)")
    return problems


# ------------------------------------------------------------------ model

def _build_net(n_tab: int):
    import torch
    import torch.nn as nn

    class Net(nn.Module):
        def __init__(self):
            super().__init__()
            d = D_MODEL
            self.kind = nn.Embedding(N_KINDS, d, padding_idx=0)
            self.role = nn.Embedding(6, d)
            self.vbin = nn.Embedding(7, d)
            self.flag = nn.Embedding(2, d)
            self.sub_small = nn.Embedding(8, d)  # Item 4 group / Item 408 flags
            self.sub_bits = nn.Linear(16, d)  # 8-K items, multi-hot
            self.age = nn.Linear(1, d)
            self.cls = nn.Parameter(torch.zeros(1, 1, d))
            layer = nn.TransformerEncoderLayer(
                d_model=d, nhead=N_HEADS, dim_feedforward=FFN, dropout=DROPOUT,
                batch_first=True, norm_first=True,
            )
            self.encoder = nn.TransformerEncoder(layer, num_layers=N_LAYERS, enable_nested_tensor=False)
            self.norm = nn.LayerNorm(d)
            self.tab = nn.Sequential(nn.Linear(n_tab, 64), nn.ReLU())
            self.head = nn.Sequential(nn.Linear(d + 64, 64), nn.ReLU(), nn.Dropout(DROPOUT), nn.Linear(64, 1))
            self.register_buffer("bit_index", torch.arange(16, dtype=torch.int64))
            nn.init.normal_(self.cls, std=0.02)

        def forward(self, kind, role, vbin, flag, sub, age, tab):
            is8k = (kind == 3).unsqueeze(-1)
            bits = ((sub.unsqueeze(-1) >> self.bit_index) & 1).to(self.age.weight.dtype)
            small = torch.where(kind == 3, torch.zeros_like(sub), sub).clamp(max=7)
            a = torch.log1p(age.to(self.age.weight.dtype)) / float(np.log1p(MAX_AGE_DAYS))
            sb = self.sub_bits(bits)
            h = (
                self.kind(kind) + self.role(role) + self.vbin(vbin) + self.flag(flag)
                + self.sub_small(small) + torch.where(is8k, sb, torch.zeros_like(sb))
                + self.age(a.unsqueeze(-1))
            )
            b = h.shape[0]
            h = torch.cat([self.cls.expand(b, -1, -1), h], dim=1)
            pad = torch.cat([torch.zeros(b, 1, dtype=torch.bool, device=kind.device), kind == 0], dim=1)
            z = self.norm(self.encoder(h, src_key_padding_mask=pad)[:, 0])
            return self.head(torch.cat([z, self.tab(tab)], dim=1)).squeeze(-1)

    return Net()


class _Tensors:
    """The whole case table on the compute device: integer token fields and standardised tabular rows."""

    def __init__(self, sd: SeqData, tab: np.ndarray, y: np.ndarray, device):
        import torch

        t = lambda a, dt: torch.as_tensor(np.asarray(a).astype(dt), device=device)  # noqa: E731
        self.kind = t(sd.kind, np.int64)
        self.role = t(sd.role, np.int64)
        self.vbin = t(sd.vbin, np.int64)
        self.flag = t(sd.flag, np.int64)
        self.sub = t(sd.sub, np.int64)
        self.age = t(sd.age, np.int64)
        self.tab = t(tab, np.float32)
        self.y = t(y.astype(np.float32), np.float32)
        self.device = device

    def with_tab(self, tab: np.ndarray) -> "_Tensors":
        """Same token tensors, another tabular matrix (the token tensors are built once per target)."""
        import copy
        import torch

        other = copy.copy(self)
        other.tab = torch.as_tensor(np.asarray(tab).astype(np.float32), device=self.device)
        return other

    def batch(self, idx):
        return (self.kind[idx], self.role[idx], self.vbin[idx], self.flag[idx],
                self.sub[idx], self.age[idx], self.tab[idx])


def _seed_for(target: str, year: int, arm: str, seed: int) -> int:
    return fnv1a_64(f"{STUDY_ID}|{target}|{year}|{arm}|{seed}") & 0x7FFFFFFF


def _predict(model, T: "_Tensors", idx: np.ndarray, dev) -> np.ndarray:
    import torch

    model.eval()
    out = []
    with torch.no_grad():
        for s in range(0, len(idx), 4096):
            ii = torch.as_tensor(idx[s:s + 4096], device=dev)
            with _autocast(dev):
                out.append(model(*T.batch(ii)).float().cpu().numpy())
    return np.concatenate(out).astype(np.float64) if out else np.empty(0)


def _autocast(dev):
    import torch

    if dev.type == "cuda":
        return torch.autocast(device_type="cuda", dtype=torch.bfloat16)
    return torch.autocast(device_type="cpu", enabled=False)


def _val_loss(model, T, idx, dev) -> float:
    z = _predict(model, T, idx, dev)
    y = T.y[torch_idx(idx, dev)].cpu().numpy().astype(bool)
    return log_loss(y, 1.0 / (1.0 + np.exp(-np.clip(z, -30, 30))))


def torch_idx(idx, dev):
    import torch

    return torch.as_tensor(idx, device=dev)


def train_net(T: "_Tensors", n_tab: int, fit_idx: np.ndarray, val_idx: Optional[np.ndarray], lr: float,
              seed: int, epochs: int, early_stop: bool):
    """Train from scratch; with `early_stop` stop on the validation loss and return the best epoch.
    Returns `(model, best_epochs, best_val_loss)`; `model` holds the best weights when early stopping."""
    import copy
    import torch
    import torch.nn.functional as F

    dev = T.device
    torch.manual_seed(seed)
    if dev.type == "cuda":
        torch.cuda.manual_seed_all(seed)
    model = _build_net(n_tab).to(dev)
    opt = torch.optim.AdamW(model.parameters(), lr=lr, weight_decay=WEIGHT_DECAY)
    gen = torch.Generator(device=dev)
    gen.manual_seed(seed)
    fit_t = torch_idx(fit_idx, dev)
    n = len(fit_t)
    best_ll, best_ep, best_state, since = None, epochs, None, 0
    for ep in range(1, epochs + 1):
        model.train()
        perm = fit_t[torch.randperm(n, generator=gen, device=dev)]
        for s in range(0, n, BATCH):
            ii = perm[s:s + BATCH]
            opt.zero_grad(set_to_none=True)
            with _autocast(dev):
                logit = model(*T.batch(ii))
            loss = F.binary_cross_entropy_with_logits(logit.float(), T.y[ii])
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
        if early_stop and val_idx is not None and len(val_idx):
            ll = _val_loss(model, T, val_idx, dev)
            if best_ll is None or ll < best_ll - 1e-6:
                best_ll, best_ep, since = ll, ep, 0
                best_state = copy.deepcopy(model.state_dict())
            else:
                since += 1
                if since >= PATIENCE:
                    break
    if early_stop and best_state is not None:
        model.load_state_dict(best_state)
    return model, best_ep, best_ll


# ------------------------------------------------------------------ one arm, one fold

def fit_seq_arm(
    target: str, year: int, arm: str, T: "_Tensors", n_tab: int,
    y: np.ndarray, known_on: np.ndarray, gap_days: int,
    tr: np.ndarray, te: np.ndarray, seeds=SEEDS, n_blocks: int = N_KBLOCKS,
    epochs_cap: int = MAX_EPOCHS,
) -> tuple[np.ndarray, dict, float]:
    """Purged Blocked K-Fold Ensemble (`K = 4`) of the sequence model on one fold.

    Mirrors `headroom.fit_arm_purged_kfold`: pick the learning rate once on the outer purged
    split (seed 0); for each seed and each purged block, early-stop on the block's own purged
    20% split, refit on the block's rows for those epochs, score the out-of-fold block and the
    test rows; calibrate the seed- and block-averaged logits with the isotonic calibrator.
    """
    t0 = time.time()
    dev = T.device
    ktr = known_on[tr]
    fit, val = inner_split(ktr, gap_days)
    blocks = purged_kfold_blocks(ktr, gap_days, n_blocks=n_blocks)
    if not blocks:
        raise RuntimeError(f"{target} {year}: training window too small for {n_blocks} purged blocks")
    oof_idx = np.concatenate([np.arange(lo, hi) for _, lo, hi in blocks])

    tried = []
    for lr in LR_GRID:
        _, ep, ll = train_net(T, n_tab, tr[fit], tr[val], lr, _seed_for(target, year, arm, 0),
                              epochs_cap, early_stop=True)
        tried.append({"lr": lr, "epochs": int(ep), "val_ll": None if ll is None else float(ll)})
    best = min(tried, key=lambda r: float("inf") if r["val_ll"] is None else r["val_ll"])
    lr = best["lr"]

    oof_sum = np.zeros(len(oof_idx))
    test_sum = np.zeros(len(te))
    block_epochs = []
    for seed in seeds:
        pos = 0
        test_seed = np.zeros(len(te))
        for bi, (tr_k, lo, hi) in enumerate(blocks):
            fit_k, val_k = inner_split(ktr[tr_k], gap_days, share=INNER_BLOCK_VAL_SHARE)
            s = _seed_for(target, year, arm, seed * 100 + bi + 1)
            if len(val_k) > 0:
                _, ek, _ = train_net(T, n_tab, tr[tr_k[fit_k]], tr[tr_k[val_k]], lr, s, epochs_cap, True)
            else:
                ek = best["epochs"]
            block_epochs.append(int(ek))
            model, _, _ = train_net(T, n_tab, tr[tr_k], None, lr, s, int(ek), False)
            oof_sum[pos:pos + (hi - lo)] += _predict(model, T, tr[lo:hi], dev)
            test_seed += _predict(model, T, te, dev)
            pos += hi - lo
            del model
        test_sum += test_seed / len(blocks)
    oof_raw = oof_sum / len(seeds)
    test_raw = test_sum / len(seeds)
    cal = Isotonic.fit(oof_raw, y[tr][oof_idx])
    p = cal.apply(test_raw)
    info = {
        "lr_tried": tried, "lr": lr, "block_epochs": block_epochs,
        "seeds": list(seeds), "purged_oof_n": int(len(oof_idx)),
        "calibration_blocks": int(len(cal.prob)),
    }
    secs = round(time.time() - t0, 1)
    log(f"  {target} {year} [{arm}] lr={lr} epochs={block_epochs} "
        f"test_ll={log_loss(y[te], p):.5f} ({secs} s)")
    return p, info, secs


# ------------------------------------------------------------------ the run

@dataclass
class FoldSeq:
    year: int
    test: np.ndarray
    probs: dict[str, np.ndarray] = field(default_factory=dict)  # key "arm|learner"
    info: dict[str, dict] = field(default_factory=dict)
    seconds: dict[str, float] = field(default_factory=dict)


def _key(arm: str, learner: str) -> str:
    return f"{arm}|{learner}"


def month_columns(ex: Round2Export) -> list[int]:
    names = ["month_sin", "month_cos"]
    if not all(n in ex.feature_names for n in names):
        raise ValueError(f"{ex.target}: month_sin/month_cos are not in the export")
    return [ex.feature_names.index(n) for n in names]


def run_fold(ex: Round2Export, base_t: "_Tensors", fold, threads: int, use_gpu: Optional[bool],
             skip_bench: bool = False, epochs_cap: int = MAX_EPOCHS, seeds=SEEDS) -> FoldSeq:
    from . import learners_v2 as L2

    out = FoldSeq(year=fold.year, test=fold.test)
    # Benchmarks: the frozen winner and its neighbours, same folds and calibration.
    if not skip_bench:
        for arm in ("base", "r1_full", "r2_filings"):
            x_arm, names = ex.arm_matrix(arm)
            learners = ["lgbm_free"] + (["periodic_resnet"] if arm == "r2_filings" else [])
            p, ch, sec, _ = H.fit_arm_purged_kfold(
                ex.target, fold.year, arm, x_arm, ex.y, ex.known_on, ex.gap_days, names,
                fold.train, fold.test, learners, threads=threads, use_gpu=use_gpu,
            )
            for ln in learners:
                out.probs[_key(arm, ln)] = p[ln]
                out.info[_key(arm, ln)] = ch[ln]
                out.seconds[_key(arm, ln)] = sec[ln]

    month = ex.x_all[:, month_columns(ex)]
    tab_arms = {"seq_only": month, "seq_plus_tab": ex.arm_matrix("r2_filings")[0]}
    for arm in TEST_ARMS:
        raw = tab_arms[arm]
        # Standardised from the fitting rows of this fold only (signed log1p, clipped z-score).
        std = L2._Standardizer(raw[fold.train], signed_log1p=True, clip=5.0)
        T = base_t.with_tab(std(raw))
        p, info, sec = fit_seq_arm(
            ex.target, fold.year, arm, T, raw.shape[1], ex.y, ex.known_on, ex.gap_days,
            fold.train, fold.test, seeds=seeds, epochs_cap=epochs_cap,
        )
        out.probs[_key(arm, "transformer")] = p
        out.info[_key(arm, "transformer")] = info
        out.seconds[_key(arm, "transformer")] = sec
        del T
    return out


def reproduction_check(ex: Round2Export, scores: list[FoldSeq]) -> dict:
    """Spec: the re-fitted `lgbm_free` on `r2_filings` reproduces the Round 2 matched skill over
    `base` on every fold within +-0.0005."""
    ref = REFERENCE_LL.get(ex.target)
    rows, ok = [], True
    for f in scores:
        if ref is None or _key("r2_filings", "lgbm_free") not in f.probs or _key("base", "lgbm_free") not in f.probs:
            continue
        yy = ex.y[f.test]
        ll_b = log_loss(yy, f.probs[_key("base", "lgbm_free")])
        ll_r = log_loss(yy, f.probs[_key("r2_filings", "lgbm_free")])
        mine = skill(ll_r, ll_b)
        theirs = skill(ref["r2_filings"][f.year], ref["base"][f.year])
        good = abs(mine - theirs) <= REPRODUCTION_TOLERANCE
        ok = ok and good
        rows.append({"year": f.year, "skill_now": mine, "skill_round2": theirs, "ok": bool(good)})
    return {"ok": bool(ok and rows), "tolerance": REPRODUCTION_TOLERANCE, "folds": rows}


def evaluate_sequence(ex: Round2Export, scores: list[FoldSeq], years_required: int,
                      draws: int = DRAWS, ece_draws: int = ECE_DRAWS) -> dict:
    idx = np.concatenate([f.test for f in scores])
    y = ex.y[idx]
    months, comps = ex.month[idx], ex.issuer_cik[idx]
    known_on = ex.known_on[idx]
    years_arr = np.concatenate([np.full(len(f.test), f.year, dtype=np.int64) for f in scores])
    same_day = None
    if "same_day_other_buyers" in ex.feature_names:
        same_day = ex.x_all[idx, ex.feature_names.index("same_day_other_buyers")]

    keys = sorted({k for f in scores for k in f.probs})
    pooled = {k: np.concatenate([f.probs[k] for f in scores]) for k in keys}
    ref_key = _key(*REF)
    base_key = _key("base", "lgbm_free")
    p_ref = pooled.get(ref_key)
    p_base = pooled.get(base_key)
    resnet_key = _key("r2_filings", "periodic_resnet")

    out: dict[str, dict] = {}
    for k in keys:
        pa = pooled[k]
        seed = fnv1a_64(f"{STUDY_ID}|{ex.target}|{k}")

        def vs(pb, salt):
            if pb is None or pb is pa:
                return None
            return two_way_bootstrap_skill(y, pa, pb, months, comps, K_COMPARISONS, draws, seed ^ salt)

        vs_base = vs(p_base, 0)
        vs_ref = vs(p_ref, 0x517CC1B727220A95)
        vs_resnet = vs(pooled.get(resnet_key), 0x2545F4914F6CDD1D) if k.startswith("seq_plus_tab") else None

        per_year = []
        for f in scores:
            yy = ex.y[f.test]
            ppa = f.probs[k]
            lla = log_loss(yy, ppa)
            llb = log_loss(yy, f.probs[base_key]) if base_key in f.probs else None
            llr = log_loss(yy, f.probs[ref_key]) if ref_key in f.probs else None
            per_year.append({
                "year": f.year, "n": int(len(yy)), "positives": int(yy.sum()), "ll": lla,
                "skill_vs_base": skill(lla, llb) if llb is not None else None,
                "skill_vs_ref": skill(lla, llr) if llr is not None and k != ref_key else None,
                "roc_auc": roc_auc(yy, ppa), "ece": ece_and_reliability(yy, ppa)[0],
                "seconds": f.seconds.get(k),
            })
        pos_ref = sum(1 for r in per_year if (r["skill_vs_ref"] or 0.0) > 0)
        pos_base = sum(1 for r in per_year if (r["skill_vs_base"] or 0.0) > 0)
        ece_val, rel = ece_and_reliability(y, pa)
        cox = D.cox_calibration(y, pa)
        rob_base = D.cluster_and_concentration_checks(y, pa, p_base, comps, known_on, same_day=same_day) \
            if p_base is not None and k != base_key else {}
        rob_ref = D.cluster_and_concentration_checks(y, pa, p_ref, comps, known_on, same_day=same_day) \
            if p_ref is not None and k != ref_key else {}
        cal_ok = bool(ece_val <= ADOPT_MAX_ECE and cox["intercept"] is not None
                      and abs(cox["intercept"]) <= ADOPT_MAX_COX_ABS_INTERCEPT)
        base_ok = bool(
            vs_base is not None and vs_base.skill_ci_low is not None and vs_base.skill_ci_low > 0
            and (rob_base.get("company_day_weighted_skill") or 0.0) > 0
            and (rob_base.get("leave_top10_companies_skill") or 0.0) > 0
        )
        graduates = False
        if k.split("|")[0] in TEST_ARMS and vs_ref is not None:
            lift_ok = (vs_ref.ll_skill >= ADOPT_MIN_LIFT and vs_ref.skill_ci_low is not None
                       and vs_ref.skill_ci_low > 0)
            graduates = bool(lift_ok and pos_ref >= years_required and cal_ok and base_ok)
        out[k] = {
            "ll": log_loss(y, pa), "brier": brier(y, pa), "roc_auc": roc_auc(y, pa), "ece": ece_val,
            "vs_base": vs_base.to_dict() if vs_base is not None else None,
            "vs_ref": vs_ref.to_dict() if vs_ref is not None else None,
            "vs_resnet": vs_resnet.to_dict() if vs_resnet is not None else None,
            "per_year": per_year, "positive_years_vs_ref": pos_ref, "positive_years_vs_base": pos_base,
            "years_required": years_required, "cal_ok": cal_ok, "base_ok": base_ok,
            "graduates": bool(graduates),
            "ece_bootstrap_95": D.bootstrap_ece_ci(y, pa, months, comps, draws=ece_draws, seed=seed ^ 0xA5A5A5A5),
            "cox_calibration": cox, "brier_decomposition": D.brier_decomposition(y, pa),
            "robustness_vs_base": rob_base, "robustness_vs_ref": rob_ref,
            "regime_drift": D.regime_drift(y, pa, years_arr),
            "reliability": [r.__dict__ for r in rel],
        }
    grads = [k for k, v in out.items() if v["graduates"]]
    return {
        "learners": out,
        "reproduction": reproduction_check(ex, scores),
        "graduating": grads,
        "decision": ("GRADUATE " + ", ".join(grads)) if grads else "NO SEQUENCE ARM GRADUATED",
    }


def _json_default(o):
    if isinstance(o, np.integer):
        return int(o)
    if isinstance(o, np.floating):
        return float(o)
    if isinstance(o, np.ndarray):
        return o.tolist()
    if isinstance(o, tuple):
        return list(o)
    raise TypeError(type(o))


def _write_predictions(path: Path, ex: Round2Export, scores: list[FoldSeq]) -> None:
    import pandas as pd

    rows = []
    for f in scores:
        d = {"case_ref": ex.case_ref[f.test], "issuer_cik": ex.issuer_cik[f.test],
             "known_on": ex.known_on[f.test].astype(str), "year": f.year, "y": ex.y[f.test].astype(int)}
        for k, p in f.probs.items():
            d["p_" + k.replace("|", "_")] = p
        rows.append(pd.DataFrame(d))
    pd.concat(rows).to_csv(path, index=False)


def run_sequence(exports_dir, out_dir, targets: Optional[list[str]] = None, years: Optional[list[int]] = None,
                 threads: int = 0, use_gpu: Optional[bool] = None, draws: int = DRAWS,
                 ece_draws: int = ECE_DRAWS, epochs_cap: int = MAX_EPOCHS, seeds=SEEDS,
                 skip_bench: bool = False, max_hours: Optional[float] = None) -> dict:
    from . import learners_v2 as L2

    exports_dir, out_dir = Path(exports_dir), Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    hw = L2.detect_hardware()
    log(f"hardware: CPUs={hw['cpu_count']} CUDA={hw['cuda']} GPU={hw['gpu_name']} versions={hw['versions']}")
    names = targets or ["next_buyer", "sale_follows_notice"]
    results = {
        "study": STUDY_ID, "spec_sha256": spec_sha256(), "k_comparisons": K_COMPARISONS,
        "calibration": f"purged_blocked_kfold_K{N_KBLOCKS}_inner_es", "seeds": list(seeds),
        "lr_grid": list(LR_GRID), "max_epochs": epochs_cap, "draws": draws, "ece_draws": ece_draws,
        "started": time.strftime("%Y-%m-%dT%H:%M:%S"), "python": sys.version.split()[0], "hardware": hw,
        "complete_run": False, "stopped_by_budget": False, "max_hours": max_hours, "targets": {},
    }
    deadline = None if max_hours is None else time.time() + max_hours * 3600.0
    for name in names:
        ex = load_round2_export(exports_dir / f"{name}.r2", require_pure_sec=True)
        sd = load_sequences(exports_dir / f"{name}.seq", ex)
        fs = folds(ex)
        if years:
            fs = [f for f in fs if f.year in years]
        log(f"{ex.target}: {len(ex):,} cases ({int(ex.y.sum()):,} pos), folds={[f.year for f in fs]}, "
            f"{sd.meta['rows']:,} sequences")
        t0 = time.time()
        import torch

        dev = torch.device("cuda" if (use_gpu is not False and torch.cuda.is_available()) else "cpu")
        base_t = _Tensors(sd, np.zeros((len(ex), 1)), ex.y, dev)
        scores = []
        for f in fs:
            if deadline is not None and time.time() > deadline:
                # Spec: a hard stop at the compute budget; the run is incomplete and graduates nothing.
                results["stopped_by_budget"] = True
                log(f"  budget of {max_hours} h reached before {ex.target} {f.year}: stopping")
                break
            scores.append(run_fold(ex, base_t, f, threads, use_gpu, skip_bench=skip_bench,
                                   epochs_cap=epochs_cap, seeds=seeds))
        del base_t
        if results["stopped_by_budget"]:
            results["targets"][ex.target] = {"stopped_by_budget": True, "folds_done": [f.year for f in scores]}
            break
        if skip_bench:
            results["targets"][ex.target] = {"skipped_evaluation": "benchmarks skipped (smoke run)"}
            continue
        ev = evaluate_sequence(ex, scores, int(ex.meta["min_positive_folds"]), draws=draws, ece_draws=ece_draws)
        ev.update({
            "model_id": ex.meta["model_id"], "ledger_date": ex.meta.get("ledger_date"),
            "lockbox_start": ex.meta["lockbox_start"], "rows": len(ex), "positives": int(ex.y.sum()),
            "folds_run": [f.year for f in fs],
            "choices": {str(f.year): f.info for f in scores}, "seconds": round(time.time() - t0, 1),
        })
        results["targets"][ex.target] = ev
        _write_predictions(out_dir / f"{ex.target}.predictions.csv", ex, scores)
        (out_dir / "results.json").write_text(json.dumps(results, indent=1, default=_json_default), encoding="utf-8")
        log(f"  DECISION {ex.target}: {ev['decision']} (reproduction ok={ev['reproduction']['ok']}) ({ev['seconds']} s)")
    results["complete_run"] = bool(
        not skip_bench and not years and not results["stopped_by_budget"]
        and set(results["targets"]) == {"next_buyer", "sale_follows_notice"}
    )
    results["finished"] = time.strftime("%Y-%m-%dT%H:%M:%S")
    (out_dir / "results.json").write_text(json.dumps(results, indent=1, default=_json_default), encoding="utf-8")
    (out_dir / "report.md").write_text(render_report(results), encoding="utf-8")
    return results


# ------------------------------------------------------------------ report

def _f(v, nd=4, sign=False):
    if v is None:
        return "n/a"
    return f"{v:+.{nd}f}" if sign else f"{v:.{nd}f}"


def render_report(results: dict) -> str:
    L = [f"# `{STUDY_ID}`: results", "",
         f"Spec SHA-256 `{results['spec_sha256'][:16]}`; seeds {results['seeds']}; learning-rate grid "
         f"{results['lr_grid']}; calibration `{results['calibration']}`; complete run: "
         f"**{results['complete_run']}**.", ""]
    for tname, t in results["targets"].items():
        if "learners" not in t:
            why = t.get("skipped_evaluation") or (
                f"stopped by the compute budget after folds {t.get('folds_done')}: incomplete, graduates nothing"
                if t.get("stopped_by_budget") else "not evaluated")
            L += [f"## {tname}", "", why, ""]
            continue
        rep = t["reproduction"]
        L += [f"## {tname}", "",
              f"{t['rows']:,} cases ({t['positives']:,} positive); folds {t['folds_run']}; "
              f"**{t['decision']}**.", "",
              f"Benchmark reproduction (lgbm_free r2_filings vs the Round 2 result, tolerance "
              f"{rep['tolerance']}): **{'OK' if rep['ok'] else 'NOT REPRODUCED'}**", ""]
        L += ["| Fold | skill now | skill Round 2 | ok |", "| --- | --- | --- | --- |"]
        for r in rep["folds"]:
            L.append(f"| {r['year']} | {_f(r['skill_now'], 5)} | {_f(r['skill_round2'], 5)} | {r['ok']} |")
        L += ["", "| Arm | Learner | LL | AUC | ECE | Cox int. | vs base | vs lgbm r2_filings (adj. CI) | folds + | graduates |",
              "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"]
        for k, v in t["learners"].items():
            arm, ln = k.split("|")
            vr = v["vs_ref"]
            vb = v["vs_base"]
            ci = f"{_f(vr['ll_skill'], 4, True)} [{_f(vr['skill_ci_low'], 4, True)}, {_f(vr['skill_ci_high'], 4, True)}]" if vr else "reference"
            cox = v["cox_calibration"].get("intercept")
            L.append(f"| {arm} | {ln} | {_f(v['ll'], 5)} | {_f(v['roc_auc'], 4)} | {_f(v['ece'], 4)} | "
                     f"{_f(cox, 3, True)} | {_f(vb['ll_skill'], 4, True) if vb else 'n/a'} | {ci} | "
                     f"{str(v['positive_years_vs_ref']) + '/' + str(len(v['per_year'])) if arm in TEST_ARMS else '-'} | "
                     f"{v['graduates'] if arm in TEST_ARMS else '-'} |")
        L += ["", "Per fold, skill over `lgbm_free r2_filings`:", "",
              "| Arm | " + " | ".join(str(y) for y in t["folds_run"]) + " |",
              "| --- | " + " | ".join("---" for _ in t["folds_run"]) + " |"]
        for k, v in t["learners"].items():
            if k.split("|")[0] in TEST_ARMS:
                L.append(f"| {k.replace('|', ' ')} | " + " | ".join(_f(r["skill_vs_ref"], 4, True) for r in v["per_year"]) + " |")
        sp = t["learners"].get("seq_plus_tab|transformer", {}).get("vs_resnet")
        if sp:
            L += ["", f"`seq_plus_tab` vs `periodic_resnet` on `r2_filings` (not gated): "
                      f"{_f(sp['ll_skill'], 4, True)} [{_f(sp['skill_ci_low'], 4, True)}, {_f(sp['skill_ci_high'], 4, True)}]"]
        L.append("")
    return "\n".join(L)
