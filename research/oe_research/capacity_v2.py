"""`research.model_capacity@2`: pure-SEC matched-learner capacity, ownership value-add,
purged OOF calibration, and GPU PeriodicResNet + diverse GBDT benchmark
(spec `research/specs/model_capacity.v2.md`).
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
from .capacity import check_reference, log
from .data import (Export, folds, inner_split, load_export, preflight_exports,
                   purged_calibration_blocks)
from .learners import _jsonable
from .metrics import (brier, ece_and_reliability, fnv1a_64, log_loss, roc_auc, skill,
                      two_way_bootstrap_skill)

STUDY_ID = "research.model_capacity@2"
SPEC_PATH = Path(__file__).resolve().parents[1] / "specs" / "model_capacity.v2.md"
K_COMPARISONS = 19
DRAWS = 1000
ECE_DRAWS = 500
CANDIDATE_MAX_ECE = 0.02


def spec_sha256() -> str:
    return hashlib.sha256(SPEC_PATH.read_bytes().replace(b"\r", b"")).hexdigest()


@dataclass
class FoldV2:
    year: int
    test: np.ndarray
    base_probs: dict = field(default_factory=dict)
    full_probs: dict = field(default_factory=dict)
    base_choices: dict = field(default_factory=dict)
    full_choices: dict = field(default_factory=dict)
    seconds: dict = field(default_factory=dict)
    full_shap: Optional[dict[str, float]] = None


def _zscore_from(arr: np.ndarray) -> tuple[float, float]:
    mu = float(np.mean(arr))
    sd = float(np.std(arr))
    return mu, (sd if sd > 1e-12 else 1.0)


def _fit_arm(
    target: str,
    year: int,
    arm: str,
    x: np.ndarray,
    y: np.ndarray,
    known_on: np.ndarray,
    gap_days: int,
    monotone: list[int],
    feature_names: list[str],
    tr: np.ndarray,
    te: np.ndarray,
    learner_names: list[str],
    threads: int = 0,
    use_gpu: Optional[bool] = None,
    compute_shap: bool = False,
) -> tuple[dict, dict, dict, Optional[dict[str, float]]]:
    xtr, ytr = x[tr], y[tr]
    ktr = known_on[tr]
    fit, val = inner_split(ktr, gap_days)
    blocks = purged_calibration_blocks(ktr, gap_days)
    oof_idx = np.concatenate([np.arange(cut, end) for _, cut, end in blocks]) if blocks else np.arange(0)

    probs: dict = {}
    choices: dict = {}
    seconds: dict = {}
    raws: dict = {}  # learner -> (oof_raw, test_raw)
    shap_out: Optional[dict[str, float]] = None

    has_constraints = any(m != 0 for m in monotone)

    for name in [n for n in learner_names if n != "blend"]:
        # On the base arm, if no monotone constraints exist and lgbm_free already ran, reuse it.
        if name == "lgbm_mono" and not has_constraints and "lgbm_free" in raws:
            probs[name] = probs["lgbm_free"]
            raws[name] = raws["lgbm_free"]
            choices[name] = dict(choices["lgbm_free"], reused_from="lgbm_free")
            seconds[name] = 0.0
            continue

        t0 = time.time()
        lr = L2.make_v2(name, threads=threads, use_gpu=use_gpu)
        choice = lr.choose(xtr[fit], ytr[fit], xtr[val], ytr[val], monotone)

        if compute_shap and name == "lgbm_free" and isinstance(lr, L2.LGBMWithShap):
            booster, score = lr.refit_with_booster(choice, xtr, ytr, monotone)
            shap_out = lr.mean_abs_shap(booster, x[te], feature_names)
        else:
            score = lr.refit(choice, xtr, ytr, monotone)

        test_raw = score(x[te])
        oof_raw = np.empty(len(oof_idx), dtype=np.float64)
        pos = 0
        for fit_end, cut, end in blocks:
            sub = lr.refit(choice, xtr[:fit_end], ytr[:fit_end], monotone)
            oof_raw[pos:pos + (end - cut)] = sub(xtr[cut:end])
            pos += end - cut

        cal = Isotonic.fit(oof_raw, ytr[oof_idx]) if len(oof_idx) else Isotonic()
        probs[name] = cal.apply(test_raw)
        raws[name] = (oof_raw, test_raw)
        choices[name] = {
            "params": _jsonable(choice.params),
            "rounds": choice.rounds,
            "inner_ll": choice.inner_ll,
            "tried": choice.tried,
            "purged_oof_n": int(len(oof_idx)),
            "calibration_blocks": int(len(cal.prob)),
        }
        seconds[name] = round(time.time() - t0, 1)
        log(f"  {target} {year} [{arm}] {name}: {choice.params} rounds={choice.rounds} "
            f"test_ll={log_loss(y[te], probs[name]):.5f} ({seconds[name]} s)")

    if "blend" in learner_names:
        parts = [n for n in L2.V2_NONLINEAR_BASE if n in raws]
        if parts:
            z_oof = np.zeros(len(oof_idx), dtype=np.float64)
            z_test = np.zeros(len(te), dtype=np.float64)
            for n in parts:
                oof_r, test_r = raws[n]
                # Standardize strictly by OUT-OF-FOLD statistics (fixes @1's in-sample z-score bug).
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
                "standardized_by": "purged_oof",
                "purged_oof_n": int(len(oof_idx)),
                "calibration_blocks": int(len(cal.prob)),
            }
            seconds["blend"] = 0.0
            log(f"  {target} {year} [{arm}] blend({','.join(parts)}): "
                f"test_ll={log_loss(y[te], probs['blend']):.5f}")

    return probs, choices, seconds, shap_out


def run_fold_v2(ex: Export, fold, learner_names: list[str],
                threads: int = 0, use_gpu: Optional[bool] = None) -> FoldV2:
    xb = ex.pure_sec_base
    xf = ex.pure_sec_full
    b_probs, b_choices, b_sec, _ = _fit_arm(
        ex.target, fold.year, "base", xb, ex.y, ex.known_on, ex.gap_days,
        ex.pure_sec_base_monotone, ex.pure_sec_base_names,
        fold.train, fold.test, learner_names, threads=threads, use_gpu=use_gpu,
        compute_shap=False,
    )
    f_probs, f_choices, f_sec, shap_vals = _fit_arm(
        ex.target, fold.year, "full", xf, ex.y, ex.known_on, ex.gap_days,
        ex.pure_sec_monotone, ex.pure_sec_full_names,
        fold.train, fold.test, learner_names, threads=threads, use_gpu=use_gpu,
        compute_shap=True,
    )
    tot_sec = {n: round(b_sec.get(n, 0.0) + f_sec.get(n, 0.0), 1) for n in learner_names}
    return FoldV2(
        year=fold.year,
        test=fold.test,
        base_probs=b_probs,
        full_probs=f_probs,
        base_choices=b_choices,
        full_choices=f_choices,
        seconds=tot_sec,
        full_shap=shap_vals,
    )


def evaluate_v2(ex: Export, fold_scores: list[FoldV2], learner_names: list[str],
                years_required: int, k_comparisons: int = K_COMPARISONS,
                draws: int = DRAWS, ece_draws: int = ECE_DRAWS) -> dict:
    idx = np.concatenate([f.test for f in fold_scores])
    y = ex.y[idx]
    months, comps = ex.month[idx], ex.issuer_cik[idx]
    known_on = ex.known_on[idx]
    years_arr = np.concatenate([np.full(len(f.test), f.year, dtype=np.int64) for f in fold_scores])
    p_full_ref, p_base_ref = ex.p_full_ref[idx], ex.p_base_ref[idx]

    same_day = None
    if "same_day_other_buyers" in ex.pure_sec_full_names:
        sd_col = ex.pure_sec_full_names.index("same_day_other_buyers")
        same_day = ex.pure_sec_full[idx, sd_col]

    p_logit_iso_full = (
        np.concatenate([f.full_probs["logit_iso"] for f in fold_scores])
        if "logit_iso" in learner_names else None
    )

    learners_out = {}
    for name in learner_names:
        pf = np.concatenate([f.full_probs[name] for f in fold_scores])
        pb = np.concatenate([f.base_probs[name] for f in fold_scores])
        seed_m = fnv1a_64(f"{STUDY_ID}|{ex.target}|{name}|matched")
        matched = two_way_bootstrap_skill(y, pf, pb, months, comps, k_comparisons, draws, seed_m)
        vs_ref_full = two_way_bootstrap_skill(
            y, pf, p_full_ref, months, comps, k_comparisons, draws, seed_m ^ 0x517CC1B727220A95
        )
        base_vs_ref_base = two_way_bootstrap_skill(
            y, pb, p_base_ref, months, comps, k_comparisons, draws, seed_m ^ 0x9E3779B97F4A7C15
        )
        vs_logit_iso = (
            two_way_bootstrap_skill(
                y, pf, p_logit_iso_full, months, comps, k_comparisons, draws, seed_m ^ 0xBF58476D1CE4E5B9
            ).to_dict()
            if p_logit_iso_full is not None else None
        )

        per_year = []
        for f in fold_scores:
            yy = ex.y[f.test]
            ppf, ppb = f.full_probs[name], f.base_probs[name]
            ll_f, ll_b = log_loss(yy, ppf), log_loss(yy, ppb)
            ll_rf = log_loss(yy, ex.p_full_ref[f.test])
            ll_rb = log_loss(yy, ex.p_base_ref[f.test])
            per_year.append({
                "year": f.year,
                "n": int(len(yy)),
                "positives": int(yy.sum()),
                "ll_full": ll_f,
                "ll_base": ll_b,
                "ll_ref_full": ll_rf,
                "ll_ref_base": ll_rb,
                "matched_skill": skill(ll_f, ll_b),
                "skill_vs_ref_full": skill(ll_f, ll_rf),
                "base_vs_ref_base": skill(ll_b, ll_rb),
                "roc_auc_full": roc_auc(yy, ppf),
                "roc_auc_base": roc_auc(yy, ppb),
                "ece_full": ece_and_reliability(yy, ppf)[0],
                "seconds": f.seconds.get(name),
            })

        pos_years_matched = sum(1 for r in per_year if r["matched_skill"] > 0)
        candidate = (
            matched.skill_ci_low is not None
            and matched.skill_ci_low > 0
            and pos_years_matched >= years_required
            and matched.ece <= CANDIDATE_MAX_ECE
        )
        _, rel = ece_and_reliability(y, pf)
        ece_ci = D.bootstrap_ece_ci(y, pf, months, comps, draws=ece_draws, seed=seed_m ^ 0xA5A5A5A5)
        cox = D.cox_calibration(y, pf)
        brier_dec = D.brier_decomposition(y, pf)
        robust = D.cluster_and_concentration_checks(y, pf, pb, comps, known_on, same_day=same_day)
        drift = D.regime_drift(y, pf, years_arr)

        learners_out[name] = {
            "matched_full_vs_base": matched.to_dict(),
            "full_vs_ref_full": vs_ref_full.to_dict(),
            "base_vs_ref_base": base_vs_ref_base.to_dict(),
            "full_vs_logit_iso": vs_logit_iso,
            "base_roc_auc": roc_auc(y, pb),
            "base_ece": ece_and_reliability(y, pb)[0],
            "per_year": per_year,
            "positive_years_matched": pos_years_matched,
            "years_required": years_required,
            "candidate": bool(candidate),
            "ece_bootstrap_95": ece_ci,
            "cox_calibration": cox,
            "brier_decomposition": brier_dec,
            "robustness": robust,
            "regime_drift": drift,
            "reliability": [r.__dict__ for r in rel],
        }

    per_year_shap = {f.year: f.full_shap for f in fold_scores if f.full_shap}
    shap_summary = D.feature_stability(per_year_shap)

    return {
        "learners": learners_out,
        "shap_lgbm_free": shap_summary,
        "logistic_ref_full": {
            "ll": log_loss(y, p_full_ref),
            "roc_auc": roc_auc(y, p_full_ref),
            "ece": ece_and_reliability(y, p_full_ref)[0],
            "brier": brier(y, p_full_ref),
            "cox_calibration": D.cox_calibration(y, p_full_ref),
            "calibration_method": ex.meta.get("calibration"),
        },
        "logistic_ref_base": {
            "ll": log_loss(y, p_base_ref),
            "roc_auc": roc_auc(y, p_base_ref),
            "ece": ece_and_reliability(y, p_base_ref)[0],
        },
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


def _write_predictions_v2(path: Path, ex: Export, scores: list[FoldV2], learner_names: list[str]) -> None:
    import pandas as pd

    rows = []
    for f in scores:
        d = {
            "case_ref": ex.case_ref[f.test],
            "issuer_cik": ex.issuer_cik[f.test],
            "known_on": ex.known_on[f.test].astype(str),
            "year": f.year,
            "y": ex.y[f.test].astype(int),
            "p_logistic_base_ref": ex.p_base_ref[f.test],
            "p_logistic_full_ref": ex.p_full_ref[f.test],
        }
        for n in learner_names:
            d[f"p_base_{n}"] = f.base_probs[n]
            d[f"p_full_{n}"] = f.full_probs[n]
        rows.append(pd.DataFrame(d))
    pd.concat(rows).to_csv(path, index=False)


def run_v2(
    export_dirs,
    out_dir,
    learner_names: Optional[list[str]] = None,
    years: Optional[list[int]] = None,
    threads: int = 0,
    use_gpu: Optional[bool] = None,
    draws: int = DRAWS,
    ece_draws: int = ECE_DRAWS,
) -> dict:
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    hw = L2.detect_hardware()
    log(f"hardware: CPUs={hw['cpu_count']} CUDA={hw['cuda']} GPU={hw['gpu_name']} "
        f"versions={hw['versions']}")

    preflight = preflight_exports(export_dirs, require_pure_sec=False)
    if not preflight["ok"]:
        raise SystemExit("preflight failed: " + "; ".join(preflight["problems"]))

    results = {
        "study": STUDY_ID,
        "spec_sha256": spec_sha256(),
        "k_comparisons": K_COMPARISONS,
        "draws": draws,
        "ece_draws": ece_draws,
        "started": time.strftime("%Y-%m-%dT%H:%M:%S"),
        "python": sys.version.split()[0],
        "hardware": hw,
        "complete_run": False,
        "targets": {},
    }

    seen_targets = set()
    all_default_learners = learner_names is None and years is None

    for d in export_dirs:
        ex = load_export(d)
        seen_targets.add(ex.target)
        fs = folds(ex)
        if years:
            fs = [f for f in fs if f.year in years]
        ref = check_reference(ex, folds(ex))
        if not ref["ok"]:
            raise SystemExit(f"{ex.target}: reference check failed: {'; '.join(ref['problems'])}")

        target_learners = L2.learners_for_target(ex.pure_sec_monotone, learner_names)
        stripped = sorted(set(ex.price_derived_columns + ex.meta.get("stripped_price_derived", [])))
        log(f"{ex.target}: {len(ex)} cases, folds={[f.year for f in fs]}, "
            f"pure-SEC features {len(ex.pure_sec_base_names)}->{len(ex.pure_sec_full_names)} "
            f"(stripped={stripped}), learners={target_learners}")

        t0 = time.time()
        scores = [run_fold_v2(ex, f, target_learners, threads=threads, use_gpu=use_gpu) for f in fs]
        ev = evaluate_v2(
            ex, scores, target_learners, int(ex.meta["min_positive_folds"]),
            k_comparisons=K_COMPARISONS, draws=draws, ece_draws=ece_draws,
        )
        ev.update({
            "model_id": ex.meta["model_id"],
            "model_spec_sha256": ex.meta["spec_sha256"],
            "ledger_date": ex.meta.get("ledger_date"),
            "rows": len(ex),
            "base_features": ex.pure_sec_base_names,
            "full_features": ex.pure_sec_full_names,
            "stripped_price_derived": stripped,
            "learners_run": target_learners,
            "reference_check": ref,
            "base_choices": {str(f.year): f.base_choices for f in scores},
            "full_choices": {str(f.year): f.full_choices for f in scores},
            "seconds": round(time.time() - t0, 1),
        })
        results["targets"][ex.target] = ev
        _write_predictions_v2(out_dir / f"{ex.target}.predictions.csv", ex, scores, target_learners)
        (out_dir / "results.json").write_text(json.dumps(results, indent=1, default=_json_default),
                                              encoding="utf-8")
        for n in target_learners:
            m = ev["learners"][n]["matched_full_vs_base"]
            rf = ev["learners"][n]["full_vs_ref_full"]
            cox = ev["learners"][n]["cox_calibration"]
            log(f"  SUMMARY {ex.target} {n}: matched={m['ll_skill']:+.4f} "
                f"[{_fmt(m['skill_ci_low'])}, {_fmt(m['skill_ci_high'])}] "
                f"vs_ref={rf['ll_skill']:+.4f} AUC={_fmt(m['roc_auc'], False)} "
                f"ECE={m['ece']:.4f} Cox_slope={_fmt(cox['slope'], False)} "
                f"cand={ev['learners'][n]['candidate']}")

    results["complete_run"] = (
        all_default_learners
        and seen_targets == {"next_buyer", "sale_follows_notice", "bankruptcy"}
    )
    results["finished"] = time.strftime("%Y-%m-%dT%H:%M:%S")
    (out_dir / "results.json").write_text(json.dumps(results, indent=1, default=_json_default),
                                          encoding="utf-8")
    from .report import capacity_v2_report
    from .scorecard import render_scorecard_html
    (out_dir / "report.md").write_text(capacity_v2_report(results), encoding="utf-8")
    (out_dir / "scorecard.html").write_text(render_scorecard_html(results), encoding="utf-8")
    return results


def _fmt(v: Optional[float], signed: bool = True) -> str:
    if v is None:
        return "—"
    return f"{v:+.4f}" if signed else f"{v:.4f}"
