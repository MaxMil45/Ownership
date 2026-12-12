"""Unit tests for Round 2 (`research.feature_headroom@1`):
- Bidirectional purge + embargo invariant in `purged_kfold_blocks`
- `load_round2_export` lockbox, Track 2, and pure-SEC gates
- End-to-end `headroom.run_headroom` with Purged Blocked K-Fold Ensemble calibration
"""

from __future__ import annotations

import json
from pathlib import Path

import numpy as np
import pandas as pd
import pytest

from oe_research import headroom
from oe_research.data import (load_round2_export, preflight_exports,
                              purged_kfold_blocks, sanitize_exports_for_remote)


def _write_r2_export(
    root: Path,
    *,
    target: str = "next_buyer",
    n: int = 4800,
    lockbox_start: str = "2024-01-01",
    inject_lockbox_row: bool = False,
    price_derived: bool = False,
) -> Path:
    rng = np.random.default_rng(123)
    dates = np.datetime64("2020-01-01") + rng.integers(0, 1450, size=n).astype("timedelta64[D]")
    if inject_lockbox_row:
        dates[0] = np.datetime64(lockbox_start, "D")
    dates.sort()

    x0 = rng.normal(size=n)  # base
    x1 = rng.normal(size=n)  # r1_full ownership signal
    x2 = rng.normal(size=n)  # r2_fin noise
    x3 = rng.normal(size=n)  # r2_filings strong nonlinear signal
    x4 = rng.normal(size=n)  # r2_f13 noise

    logit = -0.3 + 0.5 * x0 + 0.9 * np.abs(x1) + 1.4 * np.where(x3 > 0.3, x3, -0.6 * x3) - 1.0
    p = 1.0 / (1.0 + np.exp(-logit))
    y = (rng.random(n) < p).astype(int)

    d = root / f"{target}.r2"
    d.mkdir(parents=True, exist_ok=True)
    known_str = dates.astype(str)
    df = pd.DataFrame({
        "case_ref": [f"c{i:06d}" for i in range(n)],
        "issuer_cik": rng.integers(1, 200, size=n),
        "known_on": known_str,
        "month": [s[:7] for s in known_str],
        "y": y,
        "x0": x0,
        "x1": x1,
        "x2": x2,
        "x3": x3,
        "x4": x4,
    })
    df.to_csv(d / "data.csv", index=False)
    meta = {
        "schema": "round2.v1",
        "target": target,
        "model_id": f"test.{target}@2",
        "track": 1,
        "survivors_only": False,
        "horizon_days": 30,
        "embargo_days": 30,
        "walkforward_years": [2022, 2023],
        "min_positive_folds": 2,
        "max_ece": 0.02,
        "lockbox_start": lockbox_start,
        "ledger_date": "2023-12-31",
        "rows": n,
        "positives": int(y.sum()),
        "base_columns": ["x0"],
        "r1_columns": ["x0", "x1"],
        "r2_groups": {
            "r2_fin": ["x2"],
            "r2_filings": ["x3"],
            "r2_f13": ["x4"],
        },
        "features": [
            {"column": "x0", "name": "base_f", "price_derived": False},
            {"column": "x1", "name": "r1_own", "price_derived": False},
            {"column": "x2", "name": "log_assets", "price_derived": price_derived},
            {"column": "x3", "name": "item_202_earnings_30d", "price_derived": False},
            {"column": "x4", "name": "f13_holders_log", "price_derived": False},
        ],
    }
    (d / "meta.json").write_text(json.dumps(meta, indent=1), encoding="utf-8")
    return d


def test_purged_kfold_blocks_enforces_bidirectional_purge_and_embargo():
    # 1000 daily observations across ~3 years, 60-day gap (30d horizon + 30d embargo).
    known = np.datetime64("2020-01-01") + np.arange(1000).astype("timedelta64[D]")
    gap_days = 60
    blocks = purged_kfold_blocks(known, gap_days, n_blocks=4, min_train=100)
    assert len(blocks) == 4
    gap = np.timedelta64(gap_days + 1, "D")
    for tr_k, lo, hi in blocks:
        assert len(tr_k) >= 100
        # Chronological order preserved.
        assert np.all(np.diff(tr_k) > 0)
        # Strict bidirectional purge + embargo: no row within [known[lo]-gap_days, known[hi-1]+gap_days].
        left_cut = known[lo] - gap
        right_cut = known[hi - 1] + gap
        assert np.all((known[tr_k] <= left_cut) | (known[tr_k] >= right_cut))
        # Zero overlap with validation block [lo, hi).
        assert not np.any((tr_k >= lo) & (tr_k < hi))


def test_round2_export_refuses_lockbox_and_price_derived(tmp_path):
    bad_lb = _write_r2_export(tmp_path / "lb", inject_lockbox_row=True)
    with pytest.raises(ValueError, match="lockbox"):
        load_round2_export(bad_lb)

    bad_pd = _write_r2_export(tmp_path / "pd", price_derived=True)
    with pytest.raises(ValueError, match="pure-SEC"):
        load_round2_export(bad_pd, require_pure_sec=True)

    pf = preflight_exports([bad_pd], require_pure_sec=True)
    assert not pf["ok"]


def test_round2_sanitize_and_headroom_end_to_end(tmp_path):
    d = _write_r2_export(tmp_path / "exp", n=4800)
    stage = tmp_path / "stage"
    san = sanitize_exports_for_remote([d], stage)
    assert san["preflight"]["ok"]
    assert san["stripped"]["next_buyer.r2"] == []

    ex = load_round2_export(stage / "next_buyer.r2")
    assert ex.arm_names == ["base", "r1_full", "r2_fin", "r2_filings", "r2_f13", "r2_all"]
    x_fil, names_fil = ex.arm_matrix("r2_filings")
    assert names_fil == ["base_f", "r1_own", "item_202_earnings_30d"]
    assert x_fil.shape == (4800, 3)

    out = tmp_path / "out"
    res = headroom.run_headroom(
        [stage / "next_buyer.r2"],
        out,
        learner_names=["lgbm_free"],
        draws=80,
        ece_draws=40,
        n_blocks=4,
    )
    t = res["targets"]["next_buyer"]
    fil = t["arms"]["r2_filings"]["learners"]["lgbm_free"]
    r2_all = t["arms"]["r2_all"]["learners"]["lgbm_free"]
    fin = t["arms"]["r2_fin"]["learners"]["lgbm_free"]
    # Signal group (r2_filings) must lift well above +0.015 over r1_full; noise group (r2_fin) must not.
    assert fil["vs_r1_full"]["ll_skill"] > 0.05
    assert r2_all["vs_r1_full"]["ll_skill"] > 0.05
    assert fin["vs_r1_full"]["ll_skill"] < 0.015
    assert (out / "results.json").exists()
    assert (out / "report.md").exists()
    assert (out / "next_buyer.predictions.csv").exists()
    # TreeSHAP on r2_all must identify item_202_earnings_30d as the top driver.
    top_feat = t["shap_lgbm_free"]["r2_all"]["mean_abs_shap"][0]["feature"]
    assert top_feat == "item_202_earnings_30d"
