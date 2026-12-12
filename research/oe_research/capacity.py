"""`research.model_capacity@1`: flexible learners against the pre-registered logistic arms
on the same cases, features, folds and calibration (spec `research/specs/model_capacity.v1.md`).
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

from . import learners as L
from .calibrate import Isotonic
from .data import Export, calibration_blocks, folds, inner_split, load_export
from .metrics import (ece_and_reliability, fnv1a_64, log_loss, roc_auc, skill,
                      two_way_bootstrap_skill, brier)

STUDY_ID = "research.model_capacity@1"
SPEC_PATH = Path(__file__).resolve().parents[1] / "specs" / "model_capacity.v1.md"
K_COMPARISONS = 12
DRAWS = 1000
CANDIDATE_MAX_ECE = 0.02


def spec_sha256() -> str:
    return hashlib.sha256(SPEC_PATH.read_bytes().replace(b"\r", b"")).hexdigest()


def log(msg: str) -> None:
    print(f"[{time.strftime('%H:%M:%S')}] {msg}", flush=True)


@dataclass
class FoldScores:
    year: int
    test: np.ndarray
    probs: dict = field(default_factory=dict)  # learner -> calibrated test probabilities
    choices: dict = field(default_factory=dict)  # learner -> Choice as dict
    seconds: dict = field(default_factory=dict)


def _zscore_from(train_raw):
    mu = float(np.mean(train_raw))
    sd = float(np.std(train_raw))
    return mu, (sd if sd > 1e-12 else 1.0)


def run_fold(ex: Export, fold, learner_names, threads: int = 0) -> FoldScores:
    x, y = ex.x_full, ex.y
    tr, te = fold.train, fold.test
    xtr, ytr = x[tr], y[tr]
    fit, val = inner_split(ex.known_on[tr], ex.gap_days)
    blocks = calibration_blocks(len(tr))
    out = FoldScores(fold.year, te)
    raws = {}  # learner -> (train_raw, oof_raw (aligned to oof_idx), test_raw)
    oof_idx = np.concatenate([np.arange(c, e) for c, e in blocks]) if blocks else np.arange(0)
    for name in [n for n in learner_names if n != "blend"]:
        t0 = time.time()
        lr = L.make(name, threads)
        choice = lr.choose(xtr[fit], ytr[fit], xtr[val], ytr[val], ex.monotone)
        score = lr.refit(choice, xtr, ytr, ex.monotone)
        train_raw, test_raw = score(xtr), score(x[te])
        oof_raw = np.empty(len(oof_idx))
        pos = 0
        for c, e in blocks:
            sub = lr.refit(choice, xtr[:c], ytr[:c], ex.monotone)
            oof_raw[pos:pos + (e - c)] = sub(xtr[c:e])
            pos += e - c
        cal = Isotonic.fit(oof_raw, ytr[oof_idx]) if blocks else Isotonic()
        out.probs[name] = cal.apply(test_raw)
        raws[name] = (train_raw, oof_raw, test_raw)
        out.choices[name] = {"params": L._jsonable(choice.params), "rounds": choice.rounds,
                             "inner_ll": choice.inner_ll, "tried": choice.tried,
                             "calibration_blocks": int(len(cal.prob))}
        out.seconds[name] = round(time.time() - t0, 1)
        log(f"  {ex.target} {fold.year} {name}: {choice.params} rounds={choice.rounds} "
            f"inner_ll={choice.inner_ll if choice.inner_ll is None else round(choice.inner_ll, 5)} "
            f"test_ll={log_loss(y[te], out.probs[name]):.5f} ({out.seconds[name]} s)")
    if "blend" in learner_names:
        parts = [n for n in L.BASE_LEARNERS if n in raws]
        z_oof = np.zeros(len(oof_idx))
        z_test = np.zeros(len(te))
        for n in parts:
            mu, sd = _zscore_from(raws[n][0])
            z_oof += (raws[n][1] - mu) / sd
            z_test += (raws[n][2] - mu) / sd
        z_oof /= len(parts)
        z_test /= len(parts)
        cal = Isotonic.fit(z_oof, ytr[oof_idx]) if blocks else Isotonic()
        out.probs["blend"] = cal.apply(z_test)
        out.choices["blend"] = {"parts": parts, "calibration_blocks": int(len(cal.prob))}
        log(f"  {ex.target} {fold.year} blend: test_ll={log_loss(y[te], out.probs['blend']):.5f}")
    return out


def check_reference(ex: Export, fs) -> dict:
    """The fold logic and metrics against the Rust run stored in the export."""
    problems = []
    folds_meta = {f["year"]: f for f in ex.meta["reference"]["folds"]}
    for f in fs:
        rows = np.flatnonzero(ex.wf_year == f.year)
        if not np.array_equal(rows, f.test):
            problems.append(f"{f.year}: test cases differ from the Rust fold")
        m = folds_meta.get(f.year)
        if m is None:
            problems.append(f"{f.year}: no Rust fold")
            continue
        if m["train_n"] != len(f.train):
            problems.append(f"{f.year}: train_n {len(f.train)} vs Rust {m['train_n']}")
        yb = ex.y[f.test]
        for key, arr in (("ll_baseline", ex.p_base_ref), ("ll_model", ex.p_full_ref)):
            ours = log_loss(yb, arr[f.test])
            if abs(ours - m[key]) > 1e-9:
                problems.append(f"{f.year}: {key} {ours:.12f} vs Rust {m[key]:.12f}")
        ece, _ = ece_and_reliability(yb, ex.p_full_ref[f.test])
        if abs(ece - m["ece"]) > 1e-9:
            problems.append(f"{f.year}: ece {ece} vs Rust {m['ece']}")
        auc = roc_auc(yb, ex.p_full_ref[f.test])
        if m["roc_auc"] is not None and abs(auc - m["roc_auc"]) > 1e-9:
            problems.append(f"{f.year}: auc {auc} vs Rust {m['roc_auc']}")
    wf = np.flatnonzero(ex.wf_year > 0)
    pooled = ex.meta["reference"]["pooled"]
    ours = two_way_bootstrap_skill(ex.y[wf], ex.p_full_ref[wf], ex.p_base_ref[wf],
                                   ex.month[wf], ex.issuer_cik[wf],
                                   int(ex.meta.get("k_comparisons", 1)), DRAWS,
                                   fnv1a_64(ex.meta["model_id"]))
    for key in ("ll_skill", "skill_ci_low", "skill_ci_high", "ece"):
        a, b = getattr(ours, key), pooled[key]
        if (a is None) != (b is None) or (a is not None and abs(a - b) > 1e-9):
            problems.append(f"pooled {key}: {a} vs Rust {b}")
    return {"ok": not problems, "problems": problems,
            "pooled_ll_skill": ours.ll_skill, "pooled_ci": [ours.skill_ci_low, ours.skill_ci_high]}


def evaluate(ex: Export, fold_scores, learner_names, years_required: int) -> dict:
    idx = np.concatenate([f.test for f in fold_scores])
    y = ex.y[idx]
    months, comps = ex.month[idx], ex.issuer_cik[idx]
    p_full, p_base = ex.p_full_ref[idx], ex.p_base_ref[idx]
    res = {}
    for name in learner_names:
        p = np.concatenate([f.probs[name] for f in fold_scores])
        seed = fnv1a_64(f"{STUDY_ID}|{ex.target}|{name}")
        prim = two_way_bootstrap_skill(y, p, p_full, months, comps, K_COMPARISONS, DRAWS, seed)
        sec = two_way_bootstrap_skill(y, p, p_base, months, comps, K_COMPARISONS, DRAWS,
                                      seed ^ 0x517CC1B727220A95)
        per_year = []
        for f in fold_scores:
            yy = ex.y[f.test]
            pp = f.probs[name]
            per_year.append({
                "year": f.year, "n": int(len(yy)), "positives": int(yy.sum()),
                "ll_learner": log_loss(yy, pp),
                "ll_logistic_full": log_loss(yy, ex.p_full_ref[f.test]),
                "ll_logistic_base": log_loss(yy, ex.p_base_ref[f.test]),
                "skill_vs_full": skill(log_loss(yy, pp), log_loss(yy, ex.p_full_ref[f.test])),
                "skill_vs_base": skill(log_loss(yy, pp), log_loss(yy, ex.p_base_ref[f.test])),
                "roc_auc": roc_auc(yy, pp),
                "ece": ece_and_reliability(yy, pp)[0],
                "seconds": f.seconds.get(name),
            })
        positive_years = sum(1 for r in per_year if r["skill_vs_full"] > 0)
        candidate = (prim.skill_ci_low is not None and prim.skill_ci_low > 0
                     and positive_years >= years_required and prim.ece <= CANDIDATE_MAX_ECE)
        _, rel = ece_and_reliability(y, p)
        res[name] = {
            "vs_logistic_full": prim.to_dict(),
            "vs_logistic_base": sec.to_dict(),
            "per_year": per_year,
            "positive_years": positive_years,
            "years_required": years_required,
            "candidate": bool(candidate),
            "reliability": [r.__dict__ for r in rel],
        }
    ref_full = {
        "ll": log_loss(y, p_full), "roc_auc": roc_auc(y, p_full),
        "ece": ece_and_reliability(y, p_full)[0], "brier": brier(y, p_full),
    }
    return {"learners": res, "logistic_full": ref_full,
            "logistic_base": {"ll": log_loss(y, p_base), "roc_auc": roc_auc(y, p_base)}}


def run(export_dirs, out_dir, learner_names=None, years=None, threads: int = 0) -> dict:
    learner_names = learner_names or L.ALL_LEARNERS
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    complete = set(learner_names) == set(L.ALL_LEARNERS) and years is None
    results = {"study": STUDY_ID, "spec_sha256": spec_sha256(), "k_comparisons": K_COMPARISONS,
               "draws": DRAWS, "started": time.strftime("%Y-%m-%dT%H:%M:%S"),
               "python": sys.version.split()[0], "complete_run": False, "targets": {}}
    try:
        import lightgbm, sklearn  # noqa: E401
        results["versions"] = {"lightgbm": lightgbm.__version__, "sklearn": sklearn.__version__,
                               "numpy": np.__version__}
    except ImportError:
        pass
    seen_targets = set()
    for d in export_dirs:
        ex = load_export(d)
        seen_targets.add(ex.target)
        fs = folds(ex)
        if years:
            fs = [f for f in fs if f.year in years]
        ref = check_reference(ex, folds(ex))
        log(f"{ex.target}: {len(ex)} cases, folds {[f.year for f in fs]}, reference check "
            f"{'OK' if ref['ok'] else 'FAILED: ' + '; '.join(ref['problems'])}")
        if not ref["ok"]:
            raise SystemExit(f"{ex.target}: the Python method does not reproduce the Rust run")
        t0 = time.time()
        scores = [run_fold(ex, f, learner_names, threads) for f in fs]
        ev = evaluate(ex, scores, learner_names, int(ex.meta["min_positive_folds"]))
        ev.update({
            "model_id": ex.meta["model_id"], "model_spec_sha256": ex.meta["spec_sha256"],
            "ledger_date": ex.meta.get("ledger_date"), "rows": len(ex),
            "features": ex.full_names, "reference_check": ref,
            "choices": {str(f.year): f.choices for f in scores},
            "seconds": round(time.time() - t0, 1),
        })
        results["targets"][ex.target] = ev
        _write_predictions(out_dir / f"{ex.target}.predictions.csv", ex, scores, learner_names)
        (out_dir / "results.json").write_text(json.dumps(results, indent=1, default=_json_default))
        for n in learner_names:
            r = ev["learners"][n]["vs_logistic_full"]
            log(f"{ex.target} {n}: skill vs logistic {r['ll_skill']:+.4f} "
                f"[{_f(r['skill_ci_low'])}, {_f(r['skill_ci_high'])}] "
                f"AUC {_f(r['roc_auc'], 4)} ECE {r['ece']:.4f} "
                f"candidate={ev['learners'][n]['candidate']}")
    results["complete_run"] = complete and seen_targets == {"next_buyer", "sale_follows_notice",
                                                            "bankruptcy"}
    results["finished"] = time.strftime("%Y-%m-%dT%H:%M:%S")
    (out_dir / "results.json").write_text(json.dumps(results, indent=1, default=_json_default))
    from .report import capacity_report
    (out_dir / "report.md").write_text(capacity_report(results), encoding="utf-8")
    return results


def _f(v: Optional[float], digits: int = 4) -> str:
    return "—" if v is None else (f"{v:+.{digits}f}" if digits == 4 else f"{v:.{digits}f}")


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


def _write_predictions(path: Path, ex: Export, scores, learner_names) -> None:
    """Per-case walk-forward probabilities (local only, never committed)."""
    import pandas as pd

    rows = []
    for f in scores:
        d = {"case_ref": ex.case_ref[f.test], "issuer_cik": ex.issuer_cik[f.test],
             "known_on": ex.known_on[f.test].astype(str), "year": f.year,
             "y": ex.y[f.test].astype(int), "p_logistic_base": ex.p_base_ref[f.test],
             "p_logistic_full": ex.p_full_ref[f.test]}
        for n in learner_names:
            d[f"p_{n}"] = f.probs[n]
        rows.append(pd.DataFrame(d))
    pd.concat(rows).to_csv(path, index=False)
