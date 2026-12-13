"""Exports written by `oe model-export` (`data.csv` + `meta.json`) and the folds of
`model_method@1` §3 on them."""

from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import pandas as pd

# Short names for the Track 1 targets (`research.model_capacity@1/@2` and `research.feature_headroom@1`).
TARGETS = {
    "insider.next_buyer": "next_buyer",
    "insider.sale_follows_notice": "sale_follows_notice",
    "company.bankruptcy": "bankruptcy",
    "company.distress": "distress",
}

_SIGN = {"non_negative": 1, "non_positive": -1, "any": 0}

# Features in legacy Track 1 models that read local price tables (e.g. Stooq `price_daily`).
# Always stripped before Colab upload and excluded from pure-SEC studies (ADR 0003).
PRICE_DERIVED_FEATURES = {
    ("insider.next_buyer", "size_band_ord"),
}


def is_price_derived_feature(model_name: str, feature_meta: dict) -> bool:
    if feature_meta.get("price_derived") is True:
        return True
    return (model_name, feature_meta["name"]) in PRICE_DERIVED_FEATURES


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
    def base_names(self) -> list[str]:
        return [f["name"] for f in self.meta["base_features"]]

    @property
    def full_names(self) -> list[str]:
        return [f["name"] for f in self.meta["full_features"]]

    @property
    def base_monotone(self) -> list[int]:
        return [_SIGN[f["constraint"]] for f in self.meta["base_features"]]

    @property
    def monotone(self) -> list[int]:
        return [_SIGN[f["constraint"]] for f in self.meta["full_features"]]

    @property
    def price_derived_base_mask(self) -> np.ndarray:
        name = self.meta["name"]
        return np.array([is_price_derived_feature(name, f) for f in self.meta["base_features"]], dtype=bool)

    @property
    def price_derived_full_mask(self) -> np.ndarray:
        name = self.meta["name"]
        return np.array([is_price_derived_feature(name, f) for f in self.meta["full_features"]], dtype=bool)

    @property
    def price_derived_columns(self) -> list[str]:
        name = self.meta["name"]
        cols = [f["name"] for f in self.meta["base_features"] if is_price_derived_feature(name, f)]
        cols += [f["name"] for f in self.meta["full_features"] if is_price_derived_feature(name, f)]
        return sorted(set(cols))

    @property
    def pure_sec_base(self) -> np.ndarray:
        return self.x_base[:, ~self.price_derived_base_mask]

    @property
    def pure_sec_full(self) -> np.ndarray:
        return self.x_full[:, ~self.price_derived_full_mask]

    @property
    def pure_sec_base_names(self) -> list[str]:
        return [n for n, pd_flag in zip(self.base_names, self.price_derived_base_mask) if not pd_flag]

    @property
    def pure_sec_full_names(self) -> list[str]:
        return [n for n, pd_flag in zip(self.full_names, self.price_derived_full_mask) if not pd_flag]

    @property
    def pure_sec_base_monotone(self) -> list[int]:
        return [m for m, pd_flag in zip(self.base_monotone, self.price_derived_base_mask) if not pd_flag]

    @property
    def pure_sec_monotone(self) -> list[int]:
        return [m for m, pd_flag in zip(self.monotone, self.price_derived_full_mask) if not pd_flag]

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
    if meta.get("track") == 2 or meta.get("survivors_only"):
        raise ValueError(f"{path}: Track 2 / price-dependent exports are not allowed in research runs")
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
    scored by a model fitted on blocks before it. Yields (cut, end).

    Kept for exact parity with `oe-model` (`model_method@2`). New studies should prefer
    `purged_calibration_blocks`, which enforces the horizon + embargo gap before each block.
    """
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


def purged_calibration_blocks(known_on: np.ndarray, gap_days: int, min_train: int = 100):
    """Purged and embargoed out-of-fold calibration blocks inside a chronological training slice.

    Splits into 4 equal chronological blocks. For each block `k` in 1..3 covering `[cut, end)`,
    training uses ONLY rows strictly satisfying `known_on <= known_on[cut] - (gap_days + 1)`.
    Returns a list of `(fit_end, cut, end)` tuples where `0..fit_end` are the purged training
    positions (contiguous because `known_on` is sorted non-decreasing).
    """
    n = len(known_on)
    if n < max(60, min_train * 2):
        return []
    block = n // 4
    out = []
    gap = np.timedelta64(gap_days + 1, "D")
    for k in range(1, 4):
        cut = k * block
        end = n if k == 3 else (k + 1) * block
        if cut < 20 or end <= cut:
            continue
        cutoff = known_on[cut] - gap
        fit_end = int(np.searchsorted(known_on, cutoff, side="right"))
        if fit_end < min_train:
            continue
        out.append((fit_end, cut, end))
    return out


def purged_kfold_blocks(
    known_on: np.ndarray,
    gap_days: int,
    n_blocks: int = 4,
    min_train: int = 100,
) -> list[tuple[np.ndarray, int, int]]:
    """Bidirectionally purged and embargoed blocked K-fold splits inside a chronological slice.

    Partitions `0..n` into `n_blocks` equal chronological blocks `[lo, hi)`. For each block `k`,
    the training indices `tr_k` keep ONLY rows strictly satisfying:
        `known_on[i] <= known_on[lo] - (gap_days + 1)`
        OR `known_on[i] >= known_on[hi - 1] + (gap_days + 1)`.
    Returns a list of `(tr_k, lo, hi)` tuples (each `tr_k` stays in chronological order).
    """
    n = len(known_on)
    if n < max(60, min_train + 20) or n_blocks < 2:
        return []
    block = n // n_blocks
    if block < 1:
        return []
    gap = np.timedelta64(gap_days + 1, "D")
    out: list[tuple[np.ndarray, int, int]] = []
    for k in range(n_blocks):
        lo = k * block
        hi = n if k == n_blocks - 1 else (k + 1) * block
        if hi <= lo:
            continue
        left_cut = known_on[lo] - gap
        right_cut = known_on[hi - 1] + gap
        tr_k = np.flatnonzero((known_on <= left_cut) | (known_on >= right_cut))
        if len(tr_k) < min_train:
            continue
        out.append((tr_k, lo, hi))
    return out


@dataclass
class Round2Export:
    """Pure-SEC multi-table Round 2 export written by `oe model-export --round2` (`schema: round2.v1`)."""

    path: Path
    meta: dict
    case_ref: np.ndarray
    issuer_cik: np.ndarray
    known_on: np.ndarray  # datetime64[D]
    month: np.ndarray  # "YYYY-MM"
    y: np.ndarray  # bool
    x_all: np.ndarray  # (n, d) float64
    col_keys: list[str]  # ["x0", "x1", ...]
    feature_names: list[str]

    @property
    def target(self) -> str:
        raw = self.meta.get("target") or self.meta.get("name", "")
        return TARGETS.get(raw, raw)

    @property
    def gap_days(self) -> int:
        return int(self.meta["horizon_days"]) + int(self.meta["embargo_days"])

    @property
    def price_derived_columns(self) -> list[str]:
        name = self.meta.get("target") or self.meta.get("name", "")
        return sorted({
            f["name"]
            for f in self.meta.get("features", [])
            if is_price_derived_feature(name, f)
        })

    @property
    def group_names(self) -> list[str]:
        return list(self.meta.get("r2_groups", {}).keys())

    @property
    def arm_names(self) -> list[str]:
        return ["base", "r1_full"] + self.group_names + ["r2_all"]

    def arm_matrix(self, arm: str) -> tuple[np.ndarray, list[str]]:
        col_to_i = {c: i for i, c in enumerate(self.col_keys)}
        if arm == "base":
            cols = list(self.meta["base_columns"])
        elif arm == "r1_full":
            cols = list(self.meta["r1_columns"])
        elif arm in self.meta.get("r2_groups", {}):
            cols = list(self.meta["r1_columns"]) + [
                c for c in self.meta["r2_groups"][arm] if c not in self.meta["r1_columns"]
            ]
        elif arm == "r2_all":
            seen = list(self.meta["r1_columns"])
            seen_set = set(seen)
            for gcols in self.meta.get("r2_groups", {}).values():
                for c in gcols:
                    if c not in seen_set:
                        seen.append(c)
                        seen_set.add(c)
            cols = seen
        else:
            raise ValueError(f"unknown Round 2 arm {arm!r} (valid: {self.arm_names})")
        idx = [col_to_i[c] for c in cols]
        return self.x_all[:, idx], [self.feature_names[i] for i in idx]

    def __len__(self) -> int:
        return len(self.y)


def load_round2_export(path, require_pure_sec: bool = True) -> Round2Export:
    path = Path(path)
    meta = json.loads((path / "meta.json").read_text(encoding="utf-8"))
    if meta.get("schema") != "round2.v1":
        raise ValueError(f"{path}: expected schema 'round2.v1', got {meta.get('schema')!r}")
    if meta.get("track") == 2 or meta.get("survivors_only"):
        raise ValueError(f"{path}: Track 2 / price-dependent exports are not allowed")
    feats = meta.get("features", [])
    tname = meta.get("target") or meta.get("name", "")
    pd_cols = [f["name"] for f in feats if is_price_derived_feature(tname, f)]
    if require_pure_sec and pd_cols:
        raise ValueError(f"{path}: Round 2 export must be pure-SEC, found price-derived {pd_cols}")
    df = pd.read_csv(
        path / "data.csv",
        dtype={"case_ref": str, "month": str, "known_on": str},
        keep_default_na=True,
    )
    df = df.sort_values(["known_on", "case_ref"], kind="stable").reset_index(drop=True)
    known = df["known_on"].to_numpy().astype("datetime64[D]")
    lockbox = np.datetime64(meta["lockbox_start"], "D")
    if (known >= lockbox).any():
        raise ValueError(f"{path}: export holds cases on or after the lockbox start {lockbox}")
    col_keys = [f["column"] for f in feats]
    feature_names = [f["name"] for f in feats]
    return Round2Export(
        path=path,
        meta=meta,
        case_ref=df["case_ref"].to_numpy(),
        issuer_cik=df["issuer_cik"].to_numpy(np.int64),
        known_on=known,
        month=df["month"].to_numpy(),
        y=df["y"].to_numpy().astype(bool),
        x_all=df[col_keys].to_numpy(np.float64),
        col_keys=col_keys,
        feature_names=feature_names,
    )


def _is_round2_dir(d: Path) -> bool:
    mp = d / "meta.json"
    if not mp.exists():
        return False
    try:
        return json.loads(mp.read_text(encoding="utf-8")).get("schema") == "round2.v1"
    except Exception:  # noqa: BLE001
        return False


def _is_sequence_dir(d: Path) -> bool:
    mp = d / "meta.json"
    if not mp.exists():
        return False
    try:
        return json.loads(mp.read_text(encoding="utf-8")).get("schema") == "sequence.v1"
    except Exception:  # noqa: BLE001
        return False


def check_sequence_dir(d: Path) -> list[str]:
    """`research.sequence_transformer@1` token files: the meta gates, and every case in `cases.csv`
    strictly before the lockbox start (read from the file, not trusted from the meta)."""
    from .sequence import MAX_TOKENS, RECORD_BYTES, check_sequence_meta

    d = Path(d)
    meta = json.loads((d / "meta.json").read_text(encoding="utf-8"))
    problems = [f"{d.name}: {p}" for p in check_sequence_meta(meta)]
    cases = pd.read_csv(d / "cases.csv", dtype={"case_ref": str, "known_on": str})
    if len(cases) and str(cases["known_on"].max()) >= str(meta.get("lockbox_start", "")):
        problems.append(f"{d.name}: a case on or after the lockbox start {meta.get('lockbox_start')}")
    size = (d / "tokens.bin").stat().st_size
    if size != len(cases) * MAX_TOKENS * RECORD_BYTES:
        problems.append(f"{d.name}: tokens.bin size does not match cases.csv")
    extra = sorted(p.name for p in d.iterdir() if p.name not in {"meta.json", "cases.csv", "tokens.bin"})
    if extra:
        problems.append(f"{d.name}: unexpected files {extra}")
    return problems


def preflight_exports(export_dirs, require_pure_sec: bool = True) -> dict:
    """Audit every export directory (legacy, `round2.v1` or `sequence.v1`) for lockbox safety,
    Track 2 exclusion, and price-derived columns."""
    problems = []
    summary = []
    for d in export_dirs:
        d = Path(d)
        if _is_sequence_dir(d):
            try:
                seq_problems = check_sequence_dir(d)
            except Exception as exc:  # noqa: BLE001
                seq_problems = [f"{d}: {exc}"]
            problems += seq_problems
            meta = json.loads((d / "meta.json").read_text(encoding="utf-8"))
            summary.append({
                "dir": str(d), "target": meta.get("target"), "model_id": meta.get("study"),
                "rows": meta.get("rows"), "max_known_on": meta.get("max_known_on"),
                "lockbox_start": meta.get("lockbox_start"), "price_derived_columns": [],
                "pure_sec": not seq_problems,
            })
            continue
        try:
            ex = load_round2_export(d, require_pure_sec=False) if _is_round2_dir(d) else load_export(d)
        except Exception as exc:  # noqa: BLE001
            problems.append(f"{d}: {exc}")
            continue
        pd_cols = ex.price_derived_columns
        if require_pure_sec and pd_cols:
            problems.append(
                f"{d.name}: contains price-derived feature(s) {pd_cols} (strip via sanitize before remote upload)"
            )
        summary.append({
            "dir": str(d),
            "target": ex.target,
            "model_id": ex.meta["model_id"],
            "rows": len(ex),
            "max_known_on": str(ex.known_on.max()) if len(ex) else None,
            "lockbox_start": ex.meta["lockbox_start"],
            "price_derived_columns": pd_cols,
            "pure_sec": len(pd_cols) == 0,
        })
    return {"ok": len(problems) == 0, "problems": problems, "exports": summary}


def sanitize_exports_for_remote(export_dirs, dst_root) -> dict:
    """Copy exports into `dst_root`, stripping every `price_derived` column from both CSV and
    `meta.json` and verifying zero lockbox rows and zero Track 2 exports.
    """
    dst_root = Path(dst_root)
    dst_root.mkdir(parents=True, exist_ok=True)
    stripped_report = {}
    for d in export_dirs:
        d = Path(d)
        if _is_sequence_dir(d):
            seq_problems = check_sequence_dir(d)
            if seq_problems:
                raise ValueError("; ".join(seq_problems))
            out_dir = dst_root / d.name
            out_dir.mkdir(parents=True, exist_ok=True)
            for f in ("meta.json", "cases.csv", "tokens.bin"):
                (out_dir / f).write_bytes((d / f).read_bytes())
            stripped_report[d.name] = []
            continue
        if _is_round2_dir(d):
            ex_r2 = load_round2_export(d, require_pure_sec=True)
            out_dir = dst_root / d.name
            out_dir.mkdir(parents=True, exist_ok=True)
            (out_dir / "data.csv").write_bytes((d / "data.csv").read_bytes())
            (out_dir / "meta.json").write_bytes((d / "meta.json").read_bytes())
            stripped_report[d.name] = ex_r2.price_derived_columns
            continue
        ex = load_export(d)  # Enforces lockbox & Track 2 checks.
        meta = json.loads((d / "meta.json").read_text(encoding="utf-8"))
        df = pd.read_csv(d / "data.csv", dtype={"case_ref": str, "month": str, "known_on": str,
                                                "wf_year": "Int64"}, keep_default_na=True)
        name = meta["name"]
        drop_cols = []
        new_base = []
        for f in meta["base_features"]:
            if is_price_derived_feature(name, f):
                drop_cols.append(f["column"])
            else:
                new_base.append(f)
        new_full = []
        for f in meta["full_features"]:
            if is_price_derived_feature(name, f):
                drop_cols.append(f["column"])
            else:
                new_full.append(f)
        if drop_cols:
            df = df.drop(columns=[c for c in drop_cols if c in df.columns])
            meta["base_features"] = new_base
            meta["full_features"] = new_full
            meta["stripped_price_derived"] = sorted(set(
                meta.get("stripped_price_derived", []) + ex.price_derived_columns
            ))
        out_dir = dst_root / d.name
        out_dir.mkdir(parents=True, exist_ok=True)
        df.to_csv(out_dir / "data.csv", index=False)
        (out_dir / "meta.json").write_text(json.dumps(meta, indent=1) + "\n", encoding="utf-8")
        stripped_report[d.name] = ex.price_derived_columns
    # Re-verify every sanitized directory strictly passes pure-SEC preflight.
    check = preflight_exports([dst_root / Path(d).name for d in export_dirs], require_pure_sec=True)
    if not check["ok"]:
        raise ValueError("Sanitized exports failed preflight: " + "; ".join(check["problems"]))
    return {"stripped": stripped_report, "preflight": check}
