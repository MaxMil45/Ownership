"""Tests for Round 3b (`research.sequence_transformer@1`): sequence file loading and gates, the model on a
synthetic signal that only the sequence carries, and the end-to-end run with its benchmarks."""

from __future__ import annotations

import json
from pathlib import Path

import numpy as np
import pandas as pd
import pytest

from oe_research import sequence as S
from oe_research.data import folds, load_round2_export

N = 4800


def _write_pair(root: Path, *, lockbox_start="2024-01-01", extra_kind=None, shuffle_cases=True,
                max_known_on=None) -> Path:
    """A Round 2 export + a sequence export whose label depends on the sequence only
    (an 8-K carrying the 2.02 bit)."""
    rng = np.random.default_rng(7)
    dates = np.datetime64("2020-01-01") + rng.integers(0, 1450, size=N).astype("timedelta64[D]")
    dates.sort()
    tokens = np.zeros((N, S.MAX_TOKENS, S.RECORD_BYTES), dtype=np.uint8)
    signal = np.zeros(N, dtype=bool)
    for i in range(N):
        k = int(rng.integers(0, 12))
        ages = np.sort(rng.integers(0, 700, size=k))[::-1]  # oldest first
        for j, a in enumerate(ages):
            kind = int(rng.integers(1, 7))
            sub = 0
            if kind == 3:
                sub = int(rng.integers(0, 2) << 3)  # item 2.02 is bit 3
                if sub:
                    signal[i] = True
            tokens[i, j, 0] = kind
            tokens[i, j, 4:6] = np.frombuffer(np.uint16(sub).tobytes(), dtype=np.uint8)
            tokens[i, j, 6:8] = np.frombuffer(np.uint16(a).tobytes(), dtype=np.uint8)
    if extra_kind is not None:
        tokens[0, 0, 0] = extra_kind
    p = np.where(signal, 0.8, 0.25)
    y = (rng.random(N) < p).astype(int)
    month = rng.integers(1, 13, size=N)
    known = dates.astype(str)
    case_ref = [f"c{i:06d}" for i in range(N)]
    r2 = root / "next_buyer.r2"
    r2.mkdir(parents=True, exist_ok=True)
    pd.DataFrame({
        "case_ref": case_ref, "issuer_cik": rng.integers(1, 200, size=N), "known_on": known,
        "month": [s[:7] for s in known], "y": y,
        "x0": np.sin(2 * np.pi * month / 12), "x1": np.cos(2 * np.pi * month / 12),
        "x2": rng.normal(size=N), "x3": rng.normal(size=N),
    }).to_csv(r2 / "data.csv", index=False)
    (r2 / "meta.json").write_text(json.dumps({
        "schema": "round2.v1", "target": "next_buyer", "model_id": "test.next_buyer@1", "track": 1,
        "survivors_only": False, "horizon_days": 30, "embargo_days": 30, "walkforward_years": [2022, 2023],
        "min_positive_folds": 2, "max_ece": 0.02, "lockbox_start": lockbox_start, "ledger_date": "2023-12-31",
        "rows": N, "positives": int(y.sum()), "base_columns": ["x0", "x1"], "r1_columns": ["x0", "x1", "x2"],
        "r2_groups": {"r2_filings": ["x3"]},
        "features": [
            {"column": "x0", "name": "month_sin", "price_derived": False},
            {"column": "x1", "name": "month_cos", "price_derived": False},
            {"column": "x2", "name": "r1_noise", "price_derived": False},
            {"column": "x3", "name": "r2_noise", "price_derived": False},
        ],
    }), encoding="utf-8")

    seq = root / "next_buyer.seq"
    seq.mkdir(parents=True, exist_ok=True)
    order = np.arange(N)[::-1] if shuffle_cases else np.arange(N)
    tokens[order].tofile(seq / "tokens.bin")
    pd.DataFrame({"case_ref": np.array(case_ref)[order], "known_on": known[order],
                  "tokens": (tokens[order, :, 0] > 0).sum(axis=1)}).to_csv(seq / "cases.csv", index=False)
    (seq / "meta.json").write_text(json.dumps({
        "schema": "sequence.v1", "study": S.STUDY_ID, "target": "next_buyer", "rows": N,
        "max_tokens": S.MAX_TOKENS, "record_bytes": S.RECORD_BYTES, "max_age_days": S.MAX_AGE_DAYS,
        "kinds": [1, 2, 3, 4, 5, 6], "lockbox_start": lockbox_start,
        "max_known_on": max_known_on or max(known.tolist()), "track": 1, "survivors_only": False,
        "price_derived": False,
    }), encoding="utf-8")
    return root


def test_sequences_are_aligned_to_the_round2_rows_whatever_their_file_order(tmp_path):
    root = _write_pair(tmp_path)
    ex = load_round2_export(root / "next_buyer.r2")
    sd = S.load_sequences(root / "next_buyer.seq", ex)
    assert len(sd) == N
    # Row i of the export and of the sequences describe the same case: the signal tokens line up.
    sig = np.array([bool(((sd.kind[i] == 3) & ((sd.sub[i] & 8) > 0)).any()) for i in range(N)])
    assert ex.y[sig].mean() > ex.y[~sig].mean() + 0.3


def test_sequence_files_are_refused_when_they_break_a_gate(tmp_path):
    ex_root = _write_pair(tmp_path / "a")
    ex = load_round2_export(ex_root / "next_buyer.r2")

    bad = _write_pair(tmp_path / "kind", extra_kind=8)  # kind 8 is not in this target's list
    with pytest.raises(ValueError, match="kinds"):
        S.load_sequences(bad / "next_buyer.seq", load_round2_export(bad / "next_buyer.r2"))

    late = _write_pair(tmp_path / "late", max_known_on="2024-02-01")
    with pytest.raises(ValueError, match="lockbox"):
        S.load_sequences(late / "next_buyer.seq", load_round2_export(late / "next_buyer.r2"))

    # Another set of cases is not accepted.
    other = _write_pair(tmp_path / "other")
    cases = pd.read_csv(other / "next_buyer.seq" / "cases.csv", dtype=str)
    cases.loc[0, "case_ref"] = "zzz"
    cases.to_csv(other / "next_buyer.seq" / "cases.csv", index=False)
    with pytest.raises(ValueError, match="differ"):
        S.load_sequences(other / "next_buyer.seq", ex)


def test_unaligned_padding_is_refused(tmp_path):
    root = _write_pair(tmp_path)
    ex = load_round2_export(root / "next_buyer.r2")
    sd = S.load_sequences(root / "next_buyer.seq", ex)
    sd.kind[5, 0] = 0
    sd.kind[5, 1] = 3
    assert any("left aligned" in p for p in S.check_tokens(sd))


def test_the_model_learns_a_signal_only_the_sequence_carries(tmp_path):
    torch = pytest.importorskip("torch")

    torch.set_num_threads(2)
    root = _write_pair(tmp_path)
    ex = load_round2_export(root / "next_buyer.r2")
    sd = S.load_sequences(root / "next_buyer.seq", ex)
    fold = folds(ex)[-1]
    T = S._Tensors(sd, np.zeros((N, 1)), ex.y, torch.device("cpu"))
    T = T.with_tab(ex.x_all[:, :2])
    p, info, _ = S.fit_seq_arm("next_buyer", fold.year, "seq_only", T, 2, ex.y, ex.known_on, ex.gap_days,
                               fold.train, fold.test, seeds=(0,), epochs_cap=6)
    y = ex.y[fold.test]
    from oe_research.metrics import log_loss
    base_rate = log_loss(y, np.full(len(y), ex.y[fold.train].mean()))
    assert log_loss(y, p) < base_rate - 0.02, (log_loss(y, p), base_rate)
    assert info["lr"] in S.LR_GRID and len(info["block_epochs"]) == 4


def test_the_run_scores_arms_and_benchmarks_on_the_same_folds_and_writes_a_report(tmp_path):
    pytest.importorskip("torch")
    root = _write_pair(tmp_path / "in")
    out = tmp_path / "out"
    res = S.run_sequence(root, out, targets=["next_buyer"], use_gpu=False, draws=60, ece_draws=40,
                         epochs_cap=3, seeds=(0,))
    t = res["targets"]["next_buyer"]
    keys = set(t["learners"])
    assert keys == {"base|lgbm_free", "r1_full|lgbm_free", "r2_filings|lgbm_free",
                    "r2_filings|periodic_resnet", "seq_only|transformer", "seq_plus_tab|transformer"}
    assert res["complete_run"] is False  # only one of two targets
    seq = t["learners"]["seq_plus_tab|transformer"]
    ref = t["learners"]["r2_filings|lgbm_free"]
    # The sequence carries the signal: it beats the tabular winner, which has only noise columns.
    assert seq["ll"] < ref["ll"]
    assert [r["year"] for r in seq["per_year"]] == [2022, 2023]
    assert (out / "results.json").exists() and (out / "next_buyer.predictions.csv").exists()
    assert "seq_plus_tab" in (out / "report.md").read_text(encoding="utf-8")
    # Every arm predicts exactly the same test rows.
    pred = pd.read_csv(out / "next_buyer.predictions.csv")
    assert not pred.filter(like="p_").isna().any().any()


def test_preflight_and_sanitize_check_sequence_folders(tmp_path):
    from oe_research.data import preflight_exports, sanitize_exports_for_remote

    good = _write_pair(tmp_path / "good")
    dirs = [good / "next_buyer.r2", good / "next_buyer.seq"]
    assert preflight_exports(dirs)["ok"]
    rep = sanitize_exports_for_remote(dirs, tmp_path / "stage")
    assert sorted(p.name for p in (tmp_path / "stage" / "next_buyer.seq").iterdir()) == \
        ["cases.csv", "meta.json", "tokens.bin"]
    assert rep["preflight"]["ok"]

    # A case on the lockbox day in cases.csv is caught even when the meta claims otherwise.
    bad = _write_pair(tmp_path / "bad")
    cases = pd.read_csv(bad / "next_buyer.seq" / "cases.csv", dtype=str)
    cases.loc[0, "known_on"] = "2024-01-01"
    cases.to_csv(bad / "next_buyer.seq" / "cases.csv", index=False)
    r = preflight_exports([bad / "next_buyer.seq"])
    assert not r["ok"] and any("lockbox" in p for p in r["problems"])
    with pytest.raises(ValueError, match="lockbox"):
        sanitize_exports_for_remote([bad / "next_buyer.seq"], tmp_path / "stage2")

    # Anything else in the folder (a name list, a price file) blocks the upload.
    (good / "next_buyer.seq" / "names.csv").write_text("x", encoding="utf-8")
    assert not preflight_exports([good / "next_buyer.seq"])["ok"]


def test_a_spent_budget_stops_the_run_and_marks_it_incomplete(tmp_path):
    pytest.importorskip("torch")
    root = _write_pair(tmp_path / "in")
    res = S.run_sequence(root, tmp_path / "out", targets=["next_buyer"], use_gpu=False, max_hours=0.0)
    assert res["stopped_by_budget"] is True and res["complete_run"] is False
    assert res["targets"]["next_buyer"]["folds_done"] == []
    assert "incomplete" in (tmp_path / "out" / "report.md").read_text(encoding="utf-8")
