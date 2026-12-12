"""Versioned, checksummed frozen tree ensemble artifacts (`oe.tree_ensemble.v1`).

Exports Python-trained LightGBM Purged Blocked K-Fold Ensembles (`model_method@3`) into
the deterministic 3-line envelope format verified and scored by `oe_model::tree::TreeArtifact`
(std-only Rust, ADR 0001).
"""

from __future__ import annotations

import hashlib
import json
import sys
import time
from pathlib import Path
from typing import Optional

import numpy as np

from .calibrate import Isotonic
from .data import Round2Export, inner_split, purged_kfold_blocks
from .learners import Choice
from .learners_v2 import LGBMWithShap

SCHEMA_VERSION = "oe.tree_ensemble.v1"

_MISSING_CODE = {"NaN": "n", "Zero": "z", "None": "x"}


def _flatten_lgbm_tree(struct: dict) -> dict:
    """Convert one LightGBM `dump_model()` tree_structure into flat validated nodes (root=0)."""
    nodes: list[dict] = []

    def emit(nd: dict) -> int:
        idx = len(nodes)
        nodes.append({})  # placeholder
        if "split_index" not in nd:
            nodes[idx] = {
                "k": "l",
                "v": float(nd["leaf_value"]),
                "c": float(nd.get("leaf_count", 0.0)),
            }
            return idx
        left = emit(nd["left_child"])
        right = emit(nd["right_child"])
        dt = nd["decision_type"]
        feat = int(nd["split_feature"])
        cnt = float(nd.get("internal_count", 0.0))
        dl = bool(nd["default_left"])
        if dt == "==":
            cats = sorted({int(c) for c in str(nd["threshold"]).split("||") if c != ""})
            nodes[idx] = {
                "k": "c",
                "f": feat,
                "cats": cats,
                "d": dl,
                "l": left,
                "r": right,
                "c": cnt,
            }
        elif dt == "<=":
            mt = nd.get("missing_type", "None")
            if mt not in _MISSING_CODE:
                raise ValueError(f"unsupported LightGBM missing_type {mt!r}")
            nodes[idx] = {
                "k": "n",
                "f": feat,
                "t": float(nd["threshold"]),
                "m": _MISSING_CODE[mt],
                "d": dl,
                "l": left,
                "r": right,
                "c": cnt,
            }
        else:
            raise ValueError(f"unsupported LightGBM decision_type {dt!r}")
        return idx

    emit(struct)
    return {"nodes": nodes}


def serialize_booster(booster) -> dict:
    dm = booster.dump_model()
    trees = [_flatten_lgbm_tree(t["tree_structure"]) for t in dm["tree_info"]]
    return {"num_rounds": len(trees), "trees": trees}


def serialize_isotonic(cal: Isotonic) -> dict:
    blocks = [
        {
            "mean_logit": float(ml),
            "cases": int(c),
            "positives": int(p),
            "prob": float(pr),
        }
        for ml, c, p, pr in zip(cal.mean_logit, cal.cases, cal.positives, cal.prob)
    ]
    return {"raised": int(cal.raised), "blocks": blocks}


def serialize_arm(
    feature_names: list[str],
    boosters: list,
    calibrator: Isotonic,
    categorical_features: Optional[list[int]] = None,
) -> dict:
    return {
        "feature_names": list(feature_names),
        "categorical_features": list(categorical_features or []),
        "calibrator": serialize_isotonic(calibrator),
        "members": [serialize_booster(b) for b in boosters],
    }


def encode_artifact(payload: dict) -> tuple[str, str]:
    """Encode a canonical `oe.tree_ensemble.v1` artifact payload into its 3-line envelope.

    Returns `(text, sha256_hex)`.
    """
    if payload.get("schema") != SCHEMA_VERSION:
        raise ValueError(f"payload schema must be {SCHEMA_VERSION!r}")
    body = json.dumps(payload, sort_keys=True, separators=(",", ":"), ensure_ascii=True)
    digest = hashlib.sha256(body.encode("utf-8")).hexdigest()
    return f"{SCHEMA_VERSION}\nsha256={digest}\n{body}\n", digest


def decode_artifact(text: str) -> tuple[dict, str]:
    """Decode and verify the checksum of an `oe.tree_ensemble.v1` artifact file."""
    lines = text.splitlines()
    if len(lines) < 3 or lines[0] != SCHEMA_VERSION:
        raise ValueError("invalid tree artifact header")
    if not lines[1].startswith("sha256="):
        raise ValueError("missing sha256 line")
    expected = lines[1][len("sha256="):]
    actual = hashlib.sha256(lines[2].encode("utf-8")).hexdigest()
    if actual.lower() != expected.lower():
        raise ValueError(f"checksum mismatch: expected {expected}, got {actual}")
    return json.loads(lines[2]), actual


def fit_frozen_arm(
    x: np.ndarray,
    y: np.ndarray,
    known_on: np.ndarray,
    gap_days: int,
    feature_names: list[str],
    n_blocks: int = 4,
    threads: int = 0,
    categorical_features: Optional[list[int]] = None,
) -> tuple[dict, dict]:
    """Fit a Purged Blocked K-Fold LightGBM ensemble (`model_method@3`) strictly on `(x, y)`
    and return `(serialized_arm, diagnostics)`.
    """
    monotone = [0] * x.shape[1]
    lr = LGBMWithShap(False, threads=threads)
    fit, val = inner_split(known_on, gap_days)
    choice = lr.choose(x[fit], y[fit], x[val], y[val], monotone)
    blocks = purged_kfold_blocks(known_on, gap_days, n_blocks=n_blocks)
    if not blocks:
        raise ValueError("training window too small for Purged Blocked K-Fold calibration")
    oof_idx = np.concatenate([np.arange(lo, hi) for _, lo, hi in blocks])
    oof_raw = np.empty(len(oof_idx), dtype=np.float64)
    boosters = []
    block_rounds = []
    pos = 0
    for tr_k, lo, hi in blocks:
        fit_k, val_k = inner_split(known_on[tr_k], gap_days, share=0.20)
        if len(val_k) > 0:
            rk = lr.tune_rounds(
                choice,
                x[tr_k[fit_k]], y[tr_k[fit_k]],
                x[tr_k[val_k]], y[tr_k[val_k]],
                monotone,
            )
        else:
            rk = choice.rounds
        block_rounds.append(int(rk))
        sub_choice = Choice(choice.learner, choice.params, int(rk), choice.inner_ll)
        booster, score = lr.refit_with_booster(sub_choice, x[tr_k], y[tr_k], monotone)
        boosters.append(booster)
        oof_raw[pos:pos + (hi - lo)] = score(x[lo:hi])
        pos += hi - lo

    cal = Isotonic.fit(oof_raw, y[oof_idx])
    arm = serialize_arm(feature_names, boosters, cal, categorical_features=categorical_features)
    diag = {
        "params": choice.params,
        "outer_rounds": int(choice.rounds),
        "block_rounds": block_rounds,
        "k_blocks_used": len(blocks),
        "purged_oof_n": int(len(oof_idx)),
        "calibration_blocks": int(len(cal.prob)),
    }
    return arm, diag


def freeze_from_round2_export(
    ex: Round2Export,
    *,
    model_id: str,
    spec_sha256: str,
    full_arm_name: str,
    lockbox_start: str,
    lockbox_end: str,
    out_path: Path,
    method: str = "model_method@3",
    n_blocks: int = 4,
    threads: int = 0,
) -> dict:
    """Train and freeze both matched arms (`base` and `full_arm_name`) strictly on cases
    satisfying `known_on <= lockbox_start - (horizon_days + embargo_days + 1)`.
    """
    import lightgbm as lgb

    lb = np.datetime64(lockbox_start, "D")
    cutoff = lb - np.timedelta64(ex.gap_days + 1, "D")
    keep = np.flatnonzero(ex.known_on <= cutoff)
    if len(keep) < 200:
        raise ValueError(f"too few training cases ({len(keep)}) on or before {cutoff}")
    known_tr = ex.known_on[keep]
    y_tr = ex.y[keep]
    trained_through = str(known_tr.max())

    x_base, base_names = ex.arm_matrix("base")
    x_full, full_names = ex.arm_matrix(full_arm_name)

    base_arm, base_diag = fit_frozen_arm(
        x_base[keep], y_tr, known_tr, ex.gap_days, base_names, n_blocks=n_blocks, threads=threads
    )
    full_arm, full_diag = fit_frozen_arm(
        x_full[keep], y_tr, known_tr, ex.gap_days, full_names, n_blocks=n_blocks, threads=threads
    )

    payload = {
        "schema": SCHEMA_VERSION,
        "model_id": model_id,
        "spec_sha256": spec_sha256,
        "method": method,
        "trained_through": trained_through,
        "lockbox_start": lockbox_start,
        "lockbox_end": lockbox_end,
        "horizon_days": int(ex.meta["horizon_days"]),
        "embargo_days": int(ex.meta["embargo_days"]),
        "n_blocks": int(n_blocks),
        "provenance": {
            "python": sys.version.split()[0],
            "lightgbm": lgb.__version__,
            "trained_at": time.strftime("%Y-%m-%dT%H:%M:%S"),
            "train_rows": int(len(keep)),
            "train_positives": int(y_tr.sum()),
            "base_diag": base_diag,
            "full_diag": full_diag,
        },
        "base_arm": base_arm,
        "full_arm": full_arm,
    }
    text, digest = encode_artifact(payload)
    out_path = Path(out_path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(text, encoding="utf-8", newline="\n")
    return {
        "path": str(out_path),
        "sha256": digest,
        "model_id": model_id,
        "trained_through": trained_through,
        "train_rows": int(len(keep)),
        "train_positives": int(y_tr.sum()),
        "base_diag": base_diag,
        "full_diag": full_diag,
    }
