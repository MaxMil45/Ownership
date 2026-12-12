"""`research.feature_headroom@1`: Round 2 pure-SEC cross-filing feature headroom,
pooled distress (`company.distress@1`), and Purged Blocked K-Fold Ensemble calibration
(spec `research/specs/feature_headroom.v1.md`).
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
from . import learners_v2 as L2
from .calibrate import Isotonic
from .capacity import log
from .data import (Round2Export, folds, inner_split, load_round2_export,
                   preflight_exports, purged_kfold_blocks)
from .learners import Choice, _jsonable
from .metrics import (brier, ece_and_reliability, fnv1a_64, log_loss, roc_auc, skill,
                      two_way_bootstrap_skill)

STUDY_ID = "research.feature_headroom@1"
SPEC_PATH = Path(__file__).resolve().parents[1] / "specs" / "feature_headroom.v1.md"
K_COMPARISONS = 23
DRAWS = 1000
ECE_DRAWS = 500
N_KBLOCKS = 4
INNER_BLOCK_VAL_SHARE = 0.20
ADOPT_MIN_LIFT = 0.015
ADOPT_MAX_ECE = 0.02
ADOPT_MAX_COX_ABS_INTERCEPT = 0.20

H2_BASE_LEARNERS = ["lgbm_free", "xgb", "catboost", "periodic_resnet"]
H2_ALL_LEARNERS = H2_BASE_LEARNERS + ["blend"]
H2_ARMS = ("base", "r1_full", "r2_all")


def spec_sha256() -> str:
    return hashlib.sha256(SPEC_PATH.read_bytes().replace(b"\r", b"")).hexdigest()


@dataclass
class FoldR2:
    year: int
    test: np.ndarray
    # arm -> learner -> np.ndarray of test probs
    probs: dict[str, dict[str, np.ndarray]] = field(default_factory=dict)
    choices: dict[str, dict[str, dict]] = field(default_factory=dict)
    seconds: dict[str, dict[str, float]] = field(default_factory=dict)
    shap: dict[str, dict[str, float]] = field(default_factory=dict)  # arm -> {feat: mean|shap|}


def _zscore_from(arr: np.ndarray) -> tuple[float, float]:
    mu = float(np.mean(arr))
    sd = float(np.std(arr))
    return mu, (sd if sd > 1e-12 else 1.0)


def fit_arm_purged_kfold(
    target: str,
    year: int,
    arm: str,
    x: np.ndarray,
    y: np.ndarray,
    known_on: np.ndarray,
    gap_days: int,
    feature_names: list[str],
    tr: np.ndarray,
    te: np.ndarray,
    learner_names: list[str],
    threads: int = 0,
    use_gpu: Optional[bool] = None,
    compute_shap: bool = False,
    n_blocks: int = N_KBLOCKS,
) -> tuple[dict[str, np.ndarray], dict[str, dict], dict[str, float], Optional[dict[str, float]]]:
    """Fit every requested learner on `arm` using Purged Blocked K-Fold Ensemble calibration.

    1. Select hyperparameters once on the outer purged `inner_split(ktr, gap_days)`.
    2. Partition `tr` into `n_blocks` equal chronological blocks `[lo, hi)`.
    3. For each block `k`, train ONLY on bidirectionally purged/embargoed `tr_k`,
       early-stop rounds on `tr_k`'s own purged inner validation split (`share = 0.20`),
       refit on `tr_k` for those rounds, score OOF block `[lo, hi)`, and predict raw test logits.
    4. Fit `Isotonic` (`model_method@2`) on all valid OOF logits; apply to the mean raw test logit
       of the `K` block models.
    """
    xtr, ytr = x[tr], y[tr]
    ktr = known_on[tr]
    monotone = [0] * x.shape[1]
    fit, val = inner_split(ktr, gap_days)
    blocks = purged_kfold_blocks(ktr, gap_days, n_blocks=n_blocks)
    oof_idx = np.concatenate([np.arange(lo, hi) for _, lo, hi in blocks]) if blocks else np.arange(0)

    probs: dict[str, np.ndarray] = {}
    choices: dict[str, dict] = {}
    seconds: dict[str, float] = {}
    raws: dict[str, tuple[np.ndarray, np.ndarray]] = {}
    shap_out: Optional[dict[str, float]] = None

    for name in [n for n in learner_names if n != "blend"]:
        t0 = time.time()
        lr = L2.make_v2(name, threads=threads, use_gpu=use_gpu)
        choice = lr.choose(xtr[fit], ytr[fit], xtr[val], ytr[val], monotone)
        block_rounds: list[int] = []

        if blocks:
            oof_raw = np.empty(len(oof_idx), dtype=np.float64)
            test_raw_sum = np.zeros(len(te), dtype=np.float64)
            shap_acc = np.zeros(len(feature_names), dtype=np.float64)
            shap_cnt = 0
            pos = 0
            for tr_k, lo, hi in blocks:
                fit_k, val_k = inner_split(ktr[tr_k], gap_days, share=INNER_BLOCK_VAL_SHARE)
                if len(val_k) > 0:
                    rk = lr.tune_rounds(
                        choice,
                        xtr[tr_k[fit_k]], ytr[tr_k[fit_k]],
                        xtr[tr_k[val_k]], ytr[tr_k[val_k]],
                        monotone,
                    )
                else:
                    rk = choice.rounds
                block_rounds.append(int(rk))
                sub_choice = Choice(choice.learner, choice.params, int(rk), choice.inner_ll)
                if compute_shap and name == "lgbm_free" and isinstance(lr, L2.LGBMWithShap):
                    booster, score = lr.refit_with_booster(sub_choice, xtr[tr_k], ytr[tr_k], monotone)
                    s_map = lr.mean_abs_shap(booster, x[te], feature_names)
                    shap_acc += np.array([s_map[f] for f in feature_names], dtype=np.float64)
                    shap_cnt += 1
                else:
                    score = lr.refit(sub_choice, xtr[tr_k], ytr[tr_k], monotone)
                oof_raw[pos:pos + (hi - lo)] = score(xtr[lo:hi])
                test_raw_sum += score(x[te])
                pos += hi - lo

            test_raw = test_raw_sum / len(blocks)
            if shap_cnt > 0:
                shap_out = {f: float(v / shap_cnt) for f, v in zip(feature_names, shap_acc)}
            cal = Isotonic.fit(oof_raw, ytr[oof_idx])
            probs[name] = cal.apply(test_raw)
        else:
            # Tiny fallback if training window is narrower than gap_days + embargo.
            if compute_shap and name == "lgbm_free" and isinstance(lr, L2.LGBMWithShap):
                booster, score = lr.refit_with_booster(choice, xtr, ytr, monotone)
                shap_out = lr.mean_abs_shap(booster, x[te], feature_names)
            else:
                score = lr.refit(choice, xtr, ytr, monotone)
            oof_raw = np.empty(0, dtype=np.float64)
            test_raw = score(x[te])
            cal = Isotonic()
            probs[name] = cal.apply(test_raw)

        raws[name] = (oof_raw, test_raw)
        choices[name] = {
            "params": _jsonable(choice.params),
            "outer_rounds": int(choice.rounds),
            "block_rounds": block_rounds,
            "k_blocks_used": int(len(blocks)),
            "inner_ll": choice.inner_ll,
            "tried": choice.tried,
            "purged_oof_n": int(len(oof_idx)),
            "calibration_blocks": int(len(cal.prob)),
        }
        seconds[name] = round(time.time() - t0, 1)
        log(f"  {target} {year} [{arm}] {name}: {choice.params} blk_rounds={block_rounds} "
            f"test_ll={log_loss(y[te], probs[name]):.5f} ({seconds[name]} s)")

    if "blend" in learner_names:
        parts = [n for n in H2_BASE_LEARNERS if n in raws]
        if parts:
            z_oof = np.zeros(len(oof_idx), dtype=np.float64)
            z_test = np.zeros(len(te), dtype=np.float64)
            for n in parts:
                oof_r, test_r = raws[n]
                mu, sd = _zscore_from(oof_r) if len(oof_r) else _zscore_from(test_r)
                if len(oof_r):
                    z_oof += (oof_r - mu) / sd
                z_test += (test_r - mu) / sd
            z_oof /= len(parts)
            z_test /= len(parts)
            cal = Isotonic.fit(z_oof, ytr[oof_idx]) if len(oof_idx) else Isotonic()
            probs["blend"] = cal.apply(z_test)
            choices["blend"] = {
                "parts": parts,
                "standardized_by": "purged_kfold_oof",
                "purged_oof_n": int(len(oof_idx)),
                "calibration_blocks": int(len(cal.prob)),
            }
            seconds["blend"] = 0.0
            log(f"  {target} {year} [{arm}] blend({','.join(parts)}): "
                f"test_ll={log_loss(y[te], probs['blend']):.5f}")

    return probs, choices, seconds, shap_out


def arm_learners_for(arm: str, requested_learners: list[str]) -> list[str]:
    """H2 learners run on `base`, `r1_full`, `r2_all`; H1 ablation groups run `lgbm_free`."""
    if arm in H2_ARMS:
        return list(requested_learners)
    if "lgbm_free" in requested_learners:
        return ["lgbm_free"]
    non_blend = [n for n in requested_learners if n != "blend"]
    return non_blend[:1]


def run_fold_r2(
    ex: Round2Export,
    fold,
    arms: list[str],
    requested_learners: list[str],
    threads: int = 0,
    use_gpu: Optional[bool] = None,
    n_blocks: int = N_KBLOCKS,
) -> FoldR2:
    out = FoldR2(year=fold.year, test=fold.test)
    for arm in arms:
        x_arm, names = ex.arm_matrix(arm)
        lr_list = arm_learners_for(arm, requested_learners)
        compute_shap = arm in ("r1_full", "r2_all")
        p, ch, sec, sh = fit_arm_purged_kfold(
            ex.target, fold.year, arm, x_arm, ex.y, ex.known_on, ex.gap_days,
            names, fold.train, fold.test, lr_list,
            threads=threads, use_gpu=use_gpu, compute_shap=compute_shap, n_blocks=n_blocks,
        )
        out.probs[arm] = p
        out.choices[arm] = ch
        out.seconds[arm] = sec
        if sh:
            out.shap[arm] = sh
    return out


def evaluate_headroom(
    ex: Round2Export,
    fold_scores: list[FoldR2],
    arms: list[str],
    requested_learners: list[str],
    years_required: int,
    k_comparisons: int = K_COMPARISONS,
    draws: int = DRAWS,
    ece_draws: int = ECE_DRAWS,
) -> dict:
    idx = np.concatenate([f.test for f in fold_scores])
    y = ex.y[idx]
    months, comps = ex.month[idx], ex.issuer_cik[idx]
    known_on = ex.known_on[idx]
    years_arr = np.concatenate([np.full(len(f.test), f.year, dtype=np.int64) for f in fold_scores])

    same_day = None
    if "same_day_other_buyers" in ex.feature_names:
        sd_col = ex.feature_names.index("same_day_other_buyers")
        same_day = ex.x_all[idx, sd_col]

    # Collect pooled predictions per (arm, learner).
    pooled: dict[tuple[str, str], np.ndarray] = {}
    for arm in arms:
        for name in arm_learners_for(arm, requested_learners):
            pooled[(arm, name)] = np.concatenate([f.probs[arm][name] for f in fold_scores])

    arms_out: dict[str, dict] = {}
    for arm in arms:
        lr_list = arm_learners_for(arm, requested_learners)
        learners_out: dict[str, dict] = {}
        for name in lr_list:
            pa = pooled[(arm, name)]
            pb = pooled.get(("base", name))
            pr1 = pooled.get(("r1_full", name))

            seed = fnv1a_64(f"{STUDY_ID}|{ex.target}|{arm}|{name}")
            vs_base = (
                two_way_bootstrap_skill(y, pa, pb, months, comps, k_comparisons, draws, seed)
                if pb is not None else None
            )
            vs_r1 = (
                two_way_bootstrap_skill(
                    y, pa, pr1, months, comps, k_comparisons, draws, seed ^ 0x517CC1B727220A95
                )
                if pr1 is not None else None
            )

            per_year = []
            for f in fold_scores:
                yy = ex.y[f.test]
                ppa = f.probs[arm][name]
                lla = log_loss(yy, ppa)
                llb = log_loss(yy, f.probs["base"][name]) if "base" in f.probs and name in f.probs["base"] else None
                llr1 = log_loss(yy, f.probs["r1_full"][name]) if "r1_full" in f.probs and name in f.probs["r1_full"] else None
                per_year.append({
                    "year": f.year,
                    "n": int(len(yy)),
                    "positives": int(yy.sum()),
                    "ll": lla,
                    "ll_base": llb,
                    "ll_r1": llr1,
                    "skill_vs_base": skill(lla, llb) if llb is not None else None,
                    "skill_vs_r1": skill(lla, llr1) if llr1 is not None else None,
                    "roc_auc": roc_auc(yy, ppa),
                    "ece": ece_and_reliability(yy, ppa)[0],
                    "seconds": f.seconds.get(arm, {}).get(name),
                })

            pos_yrs_base = sum(1 for r in per_year if (r["skill_vs_base"] or 0.0) > 0)
            pos_yrs_r1 = sum(1 for r in per_year if (r["skill_vs_r1"] or 0.0) > 0)

            ece_val, rel = ece_and_reliability(y, pa)
            ece_ci = D.bootstrap_ece_ci(y, pa, months, comps, draws=ece_draws, seed=seed ^ 0xA5A5A5A5)
            cox = D.cox_calibration(y, pa)
            brier_dec = D.brier_decomposition(y, pa)
            rob_vs_base = (
                D.cluster_and_concentration_checks(y, pa, pb, comps, known_on, same_day=same_day)
                if pb is not None else {}
            )
            rob_vs_r1 = (
                D.cluster_and_concentration_checks(y, pa, pr1, comps, known_on, same_day=same_day)
                if pr1 is not None else {}
            )
            drift = D.regime_drift(y, pa, years_arr)

            cal_ok = (
                ece_val <= ADOPT_MAX_ECE
                and cox["intercept"] is not None
                and abs(cox["intercept"]) <= ADOPT_MAX_COX_ABS_INTERCEPT
            )
            base_ok = (
                vs_base is not None
                and vs_base.skill_ci_low is not None
                and vs_base.skill_ci_low > 0
                and (rob_vs_base.get("company_day_weighted_skill") or 0.0) > 0
                and (rob_vs_base.get("leave_top10_companies_skill") or 0.0) > 0
            )
            graduates = False
            if arm.startswith("r2_") and vs_r1 is not None:
                lift_ok = (
                    vs_r1.ll_skill >= ADOPT_MIN_LIFT
                    and vs_r1.skill_ci_low is not None
                    and vs_r1.skill_ci_low > 0
                )
                graduates = bool(lift_ok and pos_yrs_r1 >= years_required and cal_ok and base_ok)

            r1_passes = bool(
                arm == "r1_full" and base_ok and cal_ok and pos_yrs_base >= years_required
            )

            learners_out[name] = {
                "ll": log_loss(y, pa),
                "brier": brier(y, pa),
                "roc_auc": roc_auc(y, pa),
                "ece": ece_val,
                "vs_base": vs_base.to_dict() if vs_base is not None else None,
                "vs_r1_full": vs_r1.to_dict() if vs_r1 is not None else None,
                "per_year": per_year,
                "positive_years_vs_base": pos_yrs_base,
                "positive_years_vs_r1": pos_yrs_r1,
                "years_required": years_required,
                "cal_ok": bool(cal_ok),
                "base_ok": bool(base_ok),
                "graduates": bool(graduates),
                "r1_passes": bool(r1_passes),
                "ece_bootstrap_95": ece_ci,
                "cox_calibration": cox,
                "brier_decomposition": brier_dec,
                "robustness_vs_base": rob_vs_base,
                "robustness_vs_r1": rob_vs_r1,
                "regime_drift": drift,
                "reliability": [r.__dict__ for r in rel],
            }
        _, arm_feat_names = ex.arm_matrix(arm)
        arms_out[arm] = {
            "n_features": len(arm_feat_names),
            "features": arm_feat_names,
            "learners": learners_out,
        }

    shap_out = {}
    for arm in ("r1_full", "r2_all"):
        per_y = {f.year: f.shap[arm] for f in fold_scores if arm in f.shap}
        if per_y:
            shap_out[arm] = D.feature_stability(per_y)

    # Determine overall target recommendation per pre-registered adoption & stopping rules.
    graduating = [
        (arm, name, ld["vs_r1_full"]["ll_skill"])
        for arm, ad in arms_out.items()
        if arm.startswith("r2_")
        for name, ld in ad["learners"].items()
        if ld["graduates"]
    ]
    graduating.sort(key=lambda t: t[2], reverse=True)
    if graduating:
        best_arm, best_lr, best_lift = graduating[0]
        decision = f"GRADUATE {best_arm} ({best_lr}, +{best_lift:.4f} vs r1_full)"
    else:
        r1_ok = [
            (name, ld["vs_base"]["ll_skill"])
            for name, ld in arms_out.get("r1_full", {}).get("learners", {}).items()
            if ld["r1_passes"]
        ]
        r1_ok.sort(key=lambda t: t[1], reverse=True)
        if r1_ok:
            decision = f"STOP TABULAR; FREEZE r1_full ({r1_ok[0][0]}, +{r1_ok[0][1]:.4f} vs base)"
        else:
            decision = "NO CANDIDATE CLEARED ADOPTION GATES"

    return {
        "arms": arms_out,
        "shap_lgbm_free": shap_out,
        "graduating": [{"arm": a, "learner": n, "lift_vs_r1": l} for a, n, l in graduating],
        "decision": decision,
    }


def _json_default(o):
    if isinstance(o, (np.integer,)):
        return int(o)
    if isinstance(o, (np.floating,)):
        return float(o)
    if isinstance(o, np.ndarray):
        return o.tolist()
    if isinstance(o, tuple):
        return list(o)
    raise TypeError(type(o))


def _write_predictions_r2(path: Path, ex: Round2Export, scores: list[FoldR2], arms: list[str],
                          requested_learners: list[str]) -> None:
    import pandas as pd

    rows = []
    for f in scores:
        d = {
            "case_ref": ex.case_ref[f.test],
            "issuer_cik": ex.issuer_cik[f.test],
            "known_on": ex.known_on[f.test].astype(str),
            "year": f.year,
            "y": ex.y[f.test].astype(int),
        }
        for arm in arms:
            for n in arm_learners_for(arm, requested_learners):
                d[f"p_{arm}_{n}"] = f.probs[arm][n]
        rows.append(pd.DataFrame(d))
    pd.concat(rows).to_csv(path, index=False)


def run_headroom(
    export_dirs,
    out_dir,
    learner_names: Optional[list[str]] = None,
    arms_filter: Optional[list[str]] = None,
    years: Optional[list[int]] = None,
    threads: int = 0,
    use_gpu: Optional[bool] = None,
    draws: int = DRAWS,
    ece_draws: int = ECE_DRAWS,
    n_blocks: int = N_KBLOCKS,
) -> dict:
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    hw = L2.detect_hardware()
    log(f"hardware: CPUs={hw['cpu_count']} CUDA={hw['cuda']} GPU={hw['gpu_name']} "
        f"versions={hw['versions']}")

    preflight = preflight_exports(export_dirs, require_pure_sec=True)
    if not preflight["ok"]:
        raise SystemExit("preflight failed: " + "; ".join(preflight["problems"]))

    requested_learners = list(learner_names) if learner_names is not None else list(H2_ALL_LEARNERS)
    results = {
        "study": STUDY_ID,
        "spec_sha256": spec_sha256(),
        "k_comparisons": K_COMPARISONS,
        "calibration": f"purged_blocked_kfold_K{n_blocks}_inner_es",
        "draws": draws,
        "ece_draws": ece_draws,
        "started": time.strftime("%Y-%m-%dT%H:%M:%S"),
        "python": sys.version.split()[0],
        "hardware": hw,
        "complete_run": False,
        "targets": {},
    }

    seen_targets = set()
    all_default = learner_names is None and arms_filter is None and years is None

    for d in export_dirs:
        ex = load_round2_export(d, require_pure_sec=True)
        seen_targets.add(ex.target)
        fs = folds(ex)
        if years:
            fs = [f for f in fs if f.year in years]
        arms = list(arms_filter) if arms_filter else ex.arm_names
        # Ensure base & r1_full are always present if requested or by default.
        arms = [a for a in ex.arm_names if a in arms]
        log(f"{ex.target}: {len(ex):,} cases ({int(ex.y.sum()):,} pos), folds={[f.year for f in fs]}, "
            f"arms={arms}, H2 learners={requested_learners}")

        t0 = time.time()
        scores = [
            run_fold_r2(ex, f, arms, requested_learners, threads=threads, use_gpu=use_gpu,
                        n_blocks=n_blocks)
            for f in fs
        ]
        ev = evaluate_headroom(
            ex, scores, arms, requested_learners, int(ex.meta["min_positive_folds"]),
            k_comparisons=K_COMPARISONS, draws=draws, ece_draws=ece_draws,
        )
        ev.update({
            "model_id": ex.meta["model_id"],
            "ledger_date": ex.meta.get("ledger_date"),
            "lockbox_start": ex.meta["lockbox_start"],
            "rows": len(ex),
            "positives": int(ex.y.sum()),
            "arms_run": arms,
            "learners_run": requested_learners,
            "choices": {str(f.year): f.choices for f in scores},
            "seconds": round(time.time() - t0, 1),
        })
        results["targets"][ex.target] = ev
        _write_predictions_r2(out_dir / f"{ex.target}.predictions.csv", ex, scores, arms,
                              requested_learners)
        (out_dir / "results.json").write_text(
            json.dumps(results, indent=1, default=_json_default), encoding="utf-8"
        )
        log(f"  DECISION {ex.target}: {ev['decision']} ({ev['seconds']} s)")

    results["complete_run"] = (
        all_default and seen_targets == {"next_buyer", "sale_follows_notice", "distress"}
    )
    results["finished"] = time.strftime("%Y-%m-%dT%H:%M:%S")
    (out_dir / "results.json").write_text(
        json.dumps(results, indent=1, default=_json_default), encoding="utf-8"
    )
    from .report import headroom_report
    (out_dir / "report.md").write_text(headroom_report(results), encoding="utf-8")
    return results
