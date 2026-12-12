"""Exports written by `oe model-export` (`data.csv` + `meta.json`) and the folds of
`model_method@1` §3 on them."""

from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import pandas as pd

# Short names for the three Track 1 targets (research.model_capacity@1, "Data").
TARGETS = {
    "insider.next_buyer": "next_buyer",
    "insider.sale_follows_notice": "sale_follows_notice",
    "company.bankruptcy": "bankruptcy",
}

_SIGN = {"non_negative": 1, "non_positive": -1, "any": 0}


@dataclass
class Export:
    path: Path
    meta: dict
    case_ref: np.ndarray
    issuer_cik: np.ndarray
    known_on: np.ndarray  # datetime64[D]
    month: np.ndarray  # "YYYY-MM"
    y: np.ndarray  # bool
    wf_year: np.ndarray  # int, 0 = not a walk-forward test case
    p_base_ref: np.ndarray  # nan outside walk-forward
    p_full_ref: np.ndarray
    x_base: np.ndarray
    x_full: np.ndarray

    @property
    def target(self) -> str:
        return TARGETS.get(self.meta["name"], self.meta["name"])

    @property
    def full_names(self) -> list[str]:
        return [f["name"] for f in self.meta["full_features"]]

    @property
    def monotone(self) -> list[int]:
        return [_SIGN[f["constraint"]] for f in self.meta["full_features"]]

    @property
    def gap_days(self) -> int:
        return int(self.meta["horizon_days"]) + int(self.meta["embargo_days"])

    def __len__(self) -> int:
        return len(self.y)


def load_export(path) -> Export:
    path = Path(path)
    meta = json.loads((path / "meta.json").read_text(encoding="utf-8"))
    df = pd.read_csv(path / "data.csv", dtype={"case_ref": str, "month": str, "known_on": str,
                                               "wf_year": "Int64"}, keep_default_na=True)
    # Same order as `evaluate_model`: known_on, then case_ref (byte order).
    df = df.sort_values(["known_on", "case_ref"], kind="stable").reset_index(drop=True)
    b_cols = [f["column"] for f in meta["base_features"]]
    f_cols = [f["column"] for f in meta["full_features"]]
    known = df["known_on"].to_numpy().astype("datetime64[D]")
    lockbox = np.datetime64(meta["lockbox_start"], "D")
    if (known >= lockbox).any():
        raise ValueError(f"{path}: export holds cases on or after the lockbox start {lockbox}")
    return Export(
        path=path,
        meta=meta,
        case_ref=df["case_ref"].to_numpy(),
        issuer_cik=df["issuer_cik"].to_numpy(np.int64),
        known_on=known,
        month=df["month"].to_numpy(),
        y=df["y"].to_numpy().astype(bool),
        wf_year=df["wf_year"].fillna(0).to_numpy(np.int64),
        p_base_ref=df["p_base_ref"].to_numpy(np.float64),
        p_full_ref=df["p_full_ref"].to_numpy(np.float64),
        x_base=df[b_cols].to_numpy(np.float64),
        x_full=df[f_cols].to_numpy(np.float64),
    )


@dataclass
class Fold:
    year: int
    train: np.ndarray  # indices, in time order
    test: np.ndarray


def folds(ex: Export) -> list[Fold]:
    """One test fold per walk-forward year; train = known_on <= test_start - (gap + 1)."""
    out = []
    for year in ex.meta["walkforward_years"]:
        start = np.datetime64(f"{year:04d}-01-01", "D")
        end = np.datetime64(f"{year:04d}-12-31", "D")
        cutoff = start - np.timedelta64(ex.gap_days + 1, "D")
        train = np.flatnonzero(ex.known_on <= cutoff)
        test = np.flatnonzero((ex.known_on >= start) & (ex.known_on <= end))
        if len(train) < 20 or len(test) == 0:
            continue
        out.append(Fold(int(year), train, test))
    return out


def inner_split(known_on: np.ndarray, gap_days: int, share: float = 0.25):
    """The last `share` of a training slice (time order) as validation, after a purge gap.

    Returns (fit, val) positions into `known_on`; `val` empty when the slice is too small.
    """
    n = len(known_on)
    first_val = int(np.floor(n * (1 - share)))
    if n < 200 or first_val >= n:
        return np.arange(n), np.arange(0)
    val_start = known_on[first_val]
    fit = np.flatnonzero(known_on <= val_start - np.timedelta64(gap_days + 1, "D"))
    val = np.arange(first_val, n)
    if len(fit) < 100:
        return np.arange(n), np.arange(0)
    return fit, val


def calibration_blocks(n: int):
    """`fit_calibrated`'s out-of-fold scheme: four time-ordered blocks; block k (1..3) is
    scored by a model fitted on blocks before it. Yields (cut, end)."""
    if n < 60:
        return []
    block = n // 4
    out = []
    for k in range(1, 4):
        cut = k * block
        end = n if k == 3 else (k + 1) * block
        if cut < 20 or end <= cut:
            continue
        out.append((cut, end))
    return out
