"""Tests for `research.model_capacity@2`: purged OOF calibration, pure-SEC sanitization,
diagnostics battery, matched-arm evaluation, and visual scorecard generation."""

import json

import numpy as np
import pytest
from sklearn.linear_model import LogisticRegression

from oe_research import capacity_v2, diagnostics as D, learners_v2 as L2, playground
from oe_research.data import (load_export, preflight_exports, purged_calibration_blocks,
                              sanitize_exports_for_remote)

from test_method import write_export


def test_purged_calibration_blocks_never_overlap_label_windows():
    days = np.datetime64("2018-01-01", "D") + np.arange(0, 1200, 1).astype("timedelta64[D]")
    gap = 60
    blocks = purged_calibration_blocks(days, gap_days=gap, min_train=50)
    assert len(blocks) == 3
    for fit_end, cut, end in blocks:
        assert fit_end > 0 and cut < end
        assert days[fit_end - 1] <= days[cut] - np.timedelta64(gap + 1, "D")
        assert days[fit_end] > days[cut] - np.timedelta64(gap + 1, "D")


def test_sanitize_strips_price_derived_columns_and_passes_preflight(tmp_path):
    d = write_export(tmp_path, n=1200, name="insider.next_buyer")
    meta_p = d / "meta.json"
    meta = json.loads(meta_p.read_text(encoding="utf-8"))
    # Tag x0 on base/full as `size_band_ord` (legacy price-derived column).
    meta["base_features"].append({"column": "b0", "name": "size_band_ord", "constraint": "any"})
    meta["full_features"].append({"column": "f0", "name": "size_band_ord", "constraint": "any",
                                  "price_derived": True})
    # Better: add a dedicated b_pd / f_pd column so non-price columns remain intact.
    csv_lines = (d / "data.csv").read_text(encoding="utf-8").splitlines()
    new_lines = [csv_lines[0] + ",b1,f2"] + [line + ",1.0,1.0" for line in csv_lines[1:]]
    (d / "data.csv").write_text("\n".join(new_lines) + "\n", encoding="utf-8")
    meta["base_features"][-1] = {"column": "b1", "name": "size_band_ord", "constraint": "any",
                                  "price_derived": True}
    meta["full_features"][-1] = {"column": "f2", "name": "size_band_ord", "constraint": "any",
                                  "price_derived": True}
    meta_p.write_text(json.dumps(meta), encoding="utf-8")

    pre_before = preflight_exports([d], require_pure_sec=True)
    assert not pre_before["ok"]
    assert any("size_band_ord" in p for p in pre_before["problems"])

    san_root = tmp_path / "sanitized"
    out = sanitize_exports_for_remote([d], san_root)
    assert out["preflight"]["ok"]
    assert out["stripped"][d.name] == ["size_band_ord"]
    san_ex = load_export(san_root / d.name)
    assert san_ex.price_derived_columns == []
    assert "size_band_ord" not in san_ex.full_names
    assert "size_band_ord" not in san_ex.base_names


def test_track2_export_is_refused(tmp_path):
    d = write_export(tmp_path, n=500)
    meta_p = d / "meta.json"
    meta = json.loads(meta_p.read_text(encoding="utf-8"))
    meta["track"] = 2
    meta_p.write_text(json.dumps(meta), encoding="utf-8")
    with pytest.raises(ValueError, match="Track 2"):
        load_export(d)


def test_learners_for_target_skips_mono_when_unconstrained():
    assert "lgbm_mono" in L2.learners_for_target([0, 1, -1])
    assert "lgbm_mono" not in L2.learners_for_target([0, 0, 0])


def test_diagnostics_battery_properties():
    rng = np.random.default_rng(42)
    n = 4000
    z = rng.normal(scale=1.2, size=n)
    p_true = 1.0 / (1.0 + np.exp(-z))
    y = rng.random(n) < p_true
    # Well-calibrated probabilities -> intercept ~ 0, slope ~ 1.
    cox_ok = D.cox_calibration(y, p_true)
    assert abs(cox_ok["intercept"]) < 0.15
    assert 0.85 < cox_ok["slope"] < 1.15
    # Overconfident probabilities (stretched logits) -> slope < 0.7.
    p_over = 1.0 / (1.0 + np.exp(-2.5 * z))
    cox_over = D.cox_calibration(y, p_over)
    assert cox_over["slope"] < 0.65

    # Murphy Brier decomposition: Reliability - Resolution + Uncertainty close to Brier.
    bd = D.brier_decomposition(y, p_true, num_bins=10)
    assert bd["uncertainty"] > 0.20
    assert bd["resolution"] > 0.05
    assert bd["reliability"] < 0.01
    assert abs((bd["reliability"] - bd["resolution"] + bd["uncertainty"]) - bd["brier"]) < 0.02

    # Bootstrap ECE CI brackets point estimate.
    months = [f"2020-{1 + i % 12:02d}" for i in range(n)]
    comps = rng.integers(100, 300, size=n)
    eci = D.bootstrap_ece_ci(y, p_true, months, comps, draws=100, seed=7)
    assert eci["ci_low"] is not None and eci["ci_high"] is not None
    assert 0.0 <= eci["ci_low"] <= eci["ci_high"]

    # Cluster & concentration check.
    days = np.datetime64("2020-01-01", "D") + (np.arange(n) % 200).astype("timedelta64[D]")
    p_base = np.full(n, y.mean())
    rob = D.cluster_and_concentration_checks(y, p_true, p_base, comps, days,
                                             same_day=rng.integers(0, 3, size=n))
    assert rob["unit_weighted_skill"] > 0.1
    assert rob["company_day_weighted_skill"] > 0.1
    assert rob["leave_top10_companies_skill"] > 0.1
    assert rob["singleton_day_skill"] > 0.1

    # Feature stability: identical order across years -> Spearman = 1.0.
    st = D.feature_stability({
        2021: {"a": 0.4, "b": 0.2, "c": 0.1, "d": 0.05},
        2022: {"a": 0.5, "b": 0.3, "c": 0.15, "d": 0.02},
    })
    assert st["mean_spearman"] == pytest.approx(1.0)


def test_capacity_v2_matched_arms_and_scorecard(tmp_path):
    # Synthetic export where x1 adds a clear, non-linear signal over x0 (matched full > base).
    d = write_export(tmp_path, n=6000, signal=0.8)
    import pandas as pd
    df = pd.read_csv(d / "data.csv", dtype={"case_ref": str, "month": str, "known_on": str,
                                            "wf_year": "Int64"})
    rng = np.random.default_rng(123)
    x0 = df["f0"].to_numpy(np.float64)
    x1 = df["f1"].to_numpy(np.float64)
    # Strong nonlinear term on x1 only visible in full_features (not base_features).
    y_new = rng.random(len(df)) < 1.0 / (1.0 + np.exp(-(0.8 * x0 + 1.8 * np.where(x1 > 0.2, 1.0, -1.0))))
    df["y"] = y_new.astype(int)
    df.to_csv(d / "data.csv", index=False)
    # Recompute reference meta so check_reference passes cleanly on the updated labels.
    from oe_research.metrics import ece_and_reliability, fnv1a_64, log_loss, roc_auc, two_way_bootstrap_skill
    meta = json.loads((d / "meta.json").read_text(encoding="utf-8"))
    wf = df["wf_year"].fillna(0).to_numpy(np.int64)
    pb = df["p_base_ref"].to_numpy(np.float64)
    pf = df["p_full_ref"].to_numpy(np.float64)
    for fm in meta["reference"]["folds"]:
        m = wf == fm["year"]
        fm["positives"] = int(y_new[m].sum())
        fm["ll_baseline"] = log_loss(y_new[m], pb[m])
        fm["ll_model"] = log_loss(y_new[m], pf[m])
        fm["roc_auc"] = roc_auc(y_new[m], pf[m])
        fm["ece"] = ece_and_reliability(y_new[m], pf[m])[0]
    w = wf > 0
    pooled = two_way_bootstrap_skill(
        y_new[w], pf[w], pb[w], df["month"].to_numpy()[w],
        df["issuer_cik"].to_numpy(np.int64)[w], 1, 1000, fnv1a_64(meta["model_id"])
    )
    meta["reference"]["pooled"] = pooled.to_dict()
    (d / "meta.json").write_text(json.dumps(meta), encoding="utf-8")

    out = tmp_path / "run_v2"
    res = capacity_v2.run_v2(
        [d], out,
        learner_names=["logit_iso", "lgbm_free", "lgbm_mono", "blend"],
        years=[2022, 2023],
        threads=1,
        use_gpu=False,
        draws=100,
        ece_draws=50,
    )
    t = res["targets"]["next_buyer"]
    assert t["reference_check"]["ok"]
    for name in ("logit_iso", "lgbm_free", "lgbm_mono", "blend"):
        assert t["learners"][name]["matched_full_vs_base"]["ll_skill"] > 0.10
    assert t["shap_lgbm_free"]["mean_abs_shap"]
    assert (out / "report.md").read_text(encoding="utf-8").startswith("# research.model_capacity@2")
    assert "Visual Scorecard" in (out / "scorecard.html").read_text(encoding="utf-8")
    assert (out / "next_buyer.predictions.csv").exists()
    json.loads((out / "results.json").read_text(encoding="utf-8"))


def test_playground_matched_base_and_purged_calibration(tmp_path):
    ex = load_export(write_export(tmp_path, n=2500))
    log = tmp_path / "exp.tsv"
    r = playground.walk_forward(
        ex, lambda: LogisticRegression(), label="matched_logit",
        draws=50, log_path=log, pure_sec=True, purged_calibration=True, matched_base=True,
    )
    assert r.matched_vs_own_base is not None
    assert "matched vs own base" in r.summary()


def test_recent_window_calibrator_tracks_base_rate_shift():
    from oe_research.calibrate import fit_logit_recalibration, fit_recent_isotonic

    rng = np.random.default_rng(9)
    n = 3000
    days = np.datetime64("2023-01-01", "D") + np.arange(n).astype("timedelta64[D]") // 3
    z = rng.normal(size=n)
    # Regime shift in the last 365 days: base rate jumps (+1.2 logit shift).
    cutoff = days.max() - np.timedelta64(365, "D")
    shift = np.where(days > cutoff, 1.2, 0.0)
    y = rng.random(n) < 1.0 / (1.0 + np.exp(-(z + shift)))

    iso_recent = fit_recent_isotonic(z, y, days, window_days=365, min_cases=500)
    a, b = fit_logit_recalibration(z, y, days, window_days=365, min_cases=500)
    # Recent calibrator should track the +1.2 shifted regime near z=0 (~0.77 vs unshifted 0.50).
    assert float(iso_recent.apply(0.0)) > 0.68
    assert a > 0.8 and 0.7 < b < 1.3
