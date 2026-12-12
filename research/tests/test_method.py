"""The Python method against golden values shared with `oe-model`, and the export guards."""

import json

import numpy as np
import pytest

from oe_research.calibrate import Isotonic
from oe_research.data import calibration_blocks, folds, inner_split, load_export
from oe_research.metrics import (ece_and_reliability, fnv1a_64, log_loss, roc_auc,
                                 splitmix64_stream, two_way_bootstrap_skill)


def test_splitmix_and_fnv_match_the_rust_generators():
    # SplitMix64(0).next_u64() is the reference value of the algorithm.
    assert int(splitmix64_stream(0, 1)[0]) == 0xE220A8397B1DCDAF
    # A stream is the same in one piece or in two.
    a = splitmix64_stream(42, 10)
    assert np.array_equal(a[5:], splitmix64_stream(42, 5, start=5))
    assert fnv1a_64("") == 0xCBF29CE484222325
    assert fnv1a_64("insider.next_buyer@1") == 9164118095945128735


def test_isotonic_golden_values_shared_with_rust():
    """Same data and numbers as `isotonic_golden_values_shared_with_the_python_port`."""
    n = 2000
    u = splitmix64_stream(7, n).astype(np.float64) / 18446744073709551615.0
    z = np.array([(i - 1000) / 250 for i in range(n)])
    y = u < 1 / (1 + np.exp(-0.8 * z))
    c = Isotonic.fit(z, y)
    assert list(c.cases) == [172, 190, 66, 71, 157, 107, 77, 91, 100, 121, 132, 92, 54, 230,
                             124, 161, 55]
    assert c.prob[0] == pytest.approx(0.026011560694, abs=1e-11)
    assert c.prob[-1] == pytest.approx(0.991071428571, abs=1e-11)
    assert c.mean_logit[8] == pytest.approx(-0.078, abs=1e-11)
    for zz, p in [(-5.0, 0.026011560694), (-1.234, 0.288300773203), (0.0, 0.518081002893),
                  (0.77, 0.665037667063), (3.9, 0.991071428571)]:
        assert float(c.apply(zz)) == pytest.approx(p, abs=1e-11)
    # Too few cases or one class: identity.
    assert len(Isotonic.fit(z[:150], y[:150]).prob) == 0
    assert float(Isotonic().apply(0.0)) == 0.5


def test_metrics_basics():
    y = np.array([0, 0, 1, 1], dtype=bool)
    assert roc_auc(y, [0.1, 0.4, 0.35, 0.8]) == 0.75
    assert roc_auc(y, [0.5, 0.5, 0.5, 0.5]) == 0.5
    assert log_loss(y, [0.5] * 4) == pytest.approx(np.log(2))
    ece, bins = ece_and_reliability(y, [0.0, 0.0, 1.0, 1.0], 2)
    assert ece == 0.0 and len(bins) == 2


def test_bootstrap_detects_real_skill_and_not_noise():
    rng = np.random.default_rng(0)
    n = 4000
    z = rng.normal(size=n)
    y = rng.random(n) < 1 / (1 + np.exp(-2 * z))
    months = [f"2020-{1 + i % 12:02d}" for i in range(n)]
    comps = rng.integers(0, 300, n)
    good = 1 / (1 + np.exp(-2 * z))
    base = np.full(n, y.mean())
    s = two_way_bootstrap_skill(y, good, base, months, comps, 1, 300, 5)
    assert s.ll_skill > 0.1 and s.skill_ci_low > 0
    s0 = two_way_bootstrap_skill(y, base, base, months, comps, 1, 300, 5)
    assert s0.ll_skill == 0.0


def write_export(tmp_path, n=3000, lockbox="2024-01-01", signal=1.5, seed=0, name="insider.next_buyer"):
    """A small synthetic export in the `oe model-export` format (reference arms = truth
    plus noise, so the Rust figures in meta are computed here from the same numbers)."""
    rng = np.random.default_rng(seed)
    days = np.sort(rng.integers(0, (2023 - 2016 + 1) * 365, n))
    known = np.datetime64("2016-01-01") + days.astype("timedelta64[D]")
    x0 = rng.normal(size=n)
    x1 = rng.normal(size=n)
    logit = signal * x0 + 0.8 * x0 * (x1 > 0) - 0.3
    y = rng.random(n) < 1 / (1 + np.exp(-logit))
    years = known.astype("datetime64[Y]").astype(int) + 1970
    wf = np.where(years >= 2019, years, 0)
    pb = np.where(wf > 0, y.mean(), np.nan)
    pf = np.where(wf > 0, 1 / (1 + np.exp(-(signal * x0 - 0.3))), np.nan)
    d = tmp_path / f"{name}.v1"
    d.mkdir()
    lines = ["case_ref,issuer_cik,known_on,month,y,wf_year,p_base_ref,p_full_ref,b0,f0,f1"]
    for i in range(n):
        k = str(known[i])
        w = "" if wf[i] == 0 else str(wf[i])
        a = "" if wf[i] == 0 else repr(float(pb[i]))
        b = "" if wf[i] == 0 else repr(float(pf[i]))
        lines.append(f"c{i:06d},{1000 + i % 97},{k},{k[:7]},{int(y[i])},{w},{a},{b},"
                     f"{float(x0[i])!r},{float(x0[i])!r},{float(x1[i])!r}")
    (d / "data.csv").write_text("\n".join(lines) + "\n")
    folds_meta = []
    for yr in range(2019, 2024):
        m = wf == yr
        folds_meta.append({"year": yr, "train_n": int((known <= np.datetime64(f"{yr}-01-01") - np.timedelta64(61, "D")).sum()),
                           "test_n": int(m.sum()), "positives": int(y[m].sum()),
                           "ll_baseline": log_loss(y[m], pb[m]), "ll_model": log_loss(y[m], pf[m]),
                           "ll_skill": 0.0, "brier_skill": 0.0, "roc_auc": roc_auc(y[m], pf[m]),
                           "ece": ece_and_reliability(y[m], pf[m])[0]})
    w = wf > 0
    model_id = f"{name}@1"
    pooled = two_way_bootstrap_skill(y[w], pf[w], pb[w], np.array([str(k)[:7] for k in known])[w],
                                     (1000 + np.arange(n) % 97)[w], 1, 1000, fnv1a_64(model_id))
    meta = {"model_id": model_id, "name": name, "version": 1, "track": 1,
            "method": "model_method@2", "calibration": "isotonic", "spec_sha256": "0" * 64,
            "horizon_days": 30, "embargo_days": 30, "walkforward_years": list(range(2019, 2024)),
            "min_positive_folds": 4, "max_ece": 0.02, "lockbox_start": lockbox,
            "lockbox_end": "2025-12-31", "ledger_date": "2026-12-04", "rows": n,
            "positives": int(y.sum()), "left_out_lockbox_and_later": 0, "k_comparisons": 1,
            "base_features": [{"column": "b0", "name": "x0", "constraint": "any"}],
            "full_features": [{"column": "f0", "name": "x0", "constraint": "non_negative"},
                              {"column": "f1", "name": "x1", "constraint": "any"}],
            "reference": {"folds": folds_meta, "pooled": pooled.to_dict(),
                          "positive_folds": 5, "total_folds": 5}}
    (d / "meta.json").write_text(json.dumps(meta))
    return d


def test_folds_purge_and_match_the_exported_walk_forward(tmp_path):
    ex = load_export(write_export(tmp_path))
    fs = folds(ex)
    assert [f.year for f in fs] == [2019, 2020, 2021, 2022, 2023]
    for f in fs:
        start = np.datetime64(f"{f.year}-01-01")
        assert ex.known_on[f.train].max() <= start - np.timedelta64(61, "D")
        assert np.array_equal(np.flatnonzero(ex.wf_year == f.year), f.test)
        fit, val = inner_split(ex.known_on[f.train], ex.gap_days)
        if len(val):
            assert ex.known_on[f.train][fit].max() <= ex.known_on[f.train][val].min() - np.timedelta64(61, "D")
    assert calibration_blocks(59) == []
    assert calibration_blocks(100) == [(25, 50), (50, 75), (75, 100)]


def test_an_export_with_a_lockbox_case_is_refused(tmp_path):
    d = write_export(tmp_path, lockbox="2023-06-01")
    with pytest.raises(ValueError, match="lockbox"):
        load_export(d)
