"""Compact, aggregate-only summary of a saved `research.feature_headroom@1` run for the
web app's Research page (`oe serve` -> `GET /v1/research`).

It reads `results.json` only and writes figures already in it: pooled skills with their
intervals, per-year skills, reliability bins, calibration, gates and decisions, and the
SHAP shares of the inputs. Never a case, a prediction or a label.
"""

from __future__ import annotations

import json
from pathlib import Path

from . import headroom

SCHEMA = "oe.research_ui.v1"

# Plain-language names for the targets and feature sets, shown on the page.
TARGETS = {
    "next_buyer": {
        "question": "After an insider buys, will another insider at the same company buy within 30 days?",
        "short": "Another insider buys",
    },
    "sale_follows_notice": {
        "question": "After a Form 144 notice of a planned sale, does the seller report the sale on Form 4 within 30 days?",
        "short": "Planned sale is carried out",
    },
    "distress": {
        "question": "Does a company file for bankruptcy or get delisted within a year of a quarter end?",
        "short": "Company distress",
    },
}

ARMS = {
    "base": "Baseline (counts and season)",
    "r1_full": "Round 1 (filing details)",
    "r2_filings": "Round 1 + other SEC filings",
    "r2_f13": "Round 1 + 13F holdings",
    "r2_fin": "Round 1 + XBRL financials",
    "r2_all": "Round 1 + all three",
}

LEARNERS = {
    "lgbm_free": "LightGBM",
    "xgb": "XGBoost",
    "catboost": "CatBoost",
    "periodic_resnet": "Neural net",
    "blend": "Blend of all four",
}

ARM_ORDER = ["base", "r1_full", "r2_filings", "r2_f13", "r2_fin", "r2_all"]
LEARNER_ORDER = ["lgbm_free", "xgb", "catboost", "periodic_resnet", "blend"]
TARGET_ORDER = ["next_buyer", "sale_follows_notice", "distress"]


def _f(v):
    """A finite float or None."""
    if v is None:
        return None
    try:
        x = float(v)
    except (TypeError, ValueError):
        return None
    return x if x == x and x not in (float("inf"), float("-inf")) else None


def _interval(s: dict | None) -> dict | None:
    if not s:
        return None
    return {"skill": _f(s.get("ll_skill")), "low": _f(s.get("skill_ci_low")), "high": _f(s.get("skill_ci_high"))}


def _hypothesis(arm: str, learner: str) -> str:
    """Which registered comparison family a row belongs to (spec `feature_headroom.v1.md`)."""
    if arm in ("base", "r1_full"):
        return "reference"
    if learner == "lgbm_free":
        return "H1"
    return "H2"


def _row(arm: str, learner: str, ld: dict, with_detail: bool) -> dict:
    cox = ld.get("cox_calibration") or {}
    ece_ci = ld.get("ece_bootstrap_95") or {}
    row = {
        "arm": arm,
        "arm_label": ARMS.get(arm, arm),
        "learner": learner,
        "learner_label": LEARNERS.get(learner, learner),
        "hypothesis": _hypothesis(arm, learner),
        "vs_base": _interval(ld.get("vs_base")),
        "vs_r1": _interval(ld.get("vs_r1_full")) if arm != "r1_full" else None,
        "roc_auc": _f(ld.get("roc_auc")),
        "ece": _f(ld.get("ece")),
        "ece_low": _f(ece_ci.get("ci_low")),
        "ece_high": _f(ece_ci.get("ci_high")),
        "cox_intercept": _f(cox.get("intercept")),
        "cox_slope": _f(cox.get("slope")),
        "positive_years_vs_base": ld.get("positive_years_vs_base"),
        "positive_years_vs_r1": ld.get("positive_years_vs_r1"),
        "years_required": ld.get("years_required"),
        "graduates": bool(ld.get("graduates")),
    }
    if with_detail:
        row["per_year"] = [
            {
                "year": int(y["year"]),
                "cases": int(y["n"]),
                "positives": int(y["positives"]),
                "skill_vs_base": _f(y.get("skill_vs_base")),
                "skill_vs_r1": _f(y.get("skill_vs_r1")),
            }
            for y in ld.get("per_year", [])
        ]
        row["reliability"] = [
            {
                "bin": int(b["bin"]),
                "cases": int(b["count"]),
                "predicted": _f(b["mean_pred"]),
                "observed": _f(b["mean_obs"]),
            }
            for b in ld.get("reliability", [])
        ]
    return row


def _drivers(shap: dict, arm: str, top: int = 12) -> list[dict]:
    rows = ((shap or {}).get(arm) or {}).get("mean_abs_shap") or []
    out = [{"feature": r["feature"], "share": _f(r.get("share"))} for r in rows]
    out.sort(key=lambda r: -(r["share"] or 0.0))
    return out[:top]


def summarize(results: dict, scored: dict[str, dict] | None = None) -> dict:
    """Turn one `results.json` (already loaded) into the page's summary."""
    targets = []
    for name in TARGET_ORDER:
        t = results.get("targets", {}).get(name)
        if not t:
            continue
        rows = []
        for arm in ARM_ORDER:
            ad = t["arms"].get(arm)
            if not ad:
                continue
            for lr in LEARNER_ORDER:
                ld = ad["learners"].get(lr)
                if ld is None:
                    continue
                rows.append(_row(arm, lr, ld, with_detail=(lr == "lgbm_free")))
                rows[-1]["features"] = ad.get("n_features")
        graduating = t.get("graduating") or []
        h1 = [g for g in graduating if g["learner"] == "lgbm_free"]
        candidate = max(h1, key=lambda g: g["lift_vs_r1"])["arm"] if h1 else None
        extra = (scored or {}).get(name) or {}
        targets.append({
            "target": name,
            "question": TARGETS.get(name, {}).get("question", name),
            "short": TARGETS.get(name, {}).get("short", name),
            "model_id": t.get("model_id"),
            "export_rows": t.get("rows"),
            "export_positives": t.get("positives"),
            "scored_rows": extra.get("rows"),
            "scored_positives": extra.get("positives"),
            "issuers": extra.get("issuers"),
            "first_year": min((y["year"] for r in rows if r.get("per_year") for y in r["per_year"]), default=None),
            "last_year": max((y["year"] for r in rows if r.get("per_year") for y in r["per_year"]), default=None),
            "decision": t.get("decision"),
            "candidate_arm": candidate,
            "rows": rows,
            "drivers_arm": "r2_all",
            "drivers": _drivers(t.get("shap_lgbm_free"), "r2_all"),
        })
    return {
        "schema": SCHEMA,
        "study": results.get("study"),
        "spec_sha256": results.get("spec_sha256"),
        "k_comparisons": results.get("k_comparisons"),
        "draws": results.get("draws"),
        "started": results.get("started"),
        "finished": results.get("finished"),
        "hardware": (results.get("hardware") or {}).get("gpu_name") or "CPU",
        "gates": {
            "min_lift": headroom.ADOPT_MIN_LIFT,
            "max_ece": headroom.ADOPT_MAX_ECE,
            "max_cox_abs_intercept": headroom.ADOPT_MAX_COX_ABS_INTERCEPT,
        },
        "targets": targets,
    }


def scored_counts(run_dir: Path) -> dict[str, dict]:
    """Rows, positives and issuers actually scored in walk-forward folds, from the saved
    prediction files (only the counts leave this function)."""
    import csv

    out = {}
    for name in TARGET_ORDER:
        p = run_dir / f"{name}.predictions.csv"
        if not p.exists():
            continue
        rows = positives = 0
        issuers = set()
        with p.open(newline="", encoding="utf-8") as fh:
            r = csv.DictReader(fh)
            for rec in r:
                rows += 1
                positives += rec.get("y") in ("1", "1.0", "True", "true")
                issuers.add(rec.get("issuer_cik"))
        out[name] = {"rows": rows, "positives": positives, "issuers": len(issuers)}
    return out


def write_summary(run_dir: str | Path, out: str | Path) -> dict:
    run_dir = Path(run_dir)
    results = json.loads((run_dir / "results.json").read_text(encoding="utf-8"))
    summary = summarize(results, scored_counts(run_dir))
    out = Path(out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(summary, separators=(",", ":"), allow_nan=False), encoding="utf-8")
    return summary
