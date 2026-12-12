import json

from oe_research import uisummary


def _learner(skill_base, skill_r1, graduates=False):
    return {
        "roc_auc": 0.7,
        "ece": 0.015,
        "vs_base": {"ll_skill": skill_base, "skill_ci_low": skill_base - 0.01, "skill_ci_high": skill_base + 0.01},
        "vs_r1_full": {"ll_skill": skill_r1, "skill_ci_low": skill_r1 - 0.01, "skill_ci_high": skill_r1 + 0.01},
        "ece_bootstrap_95": {"ci_low": 0.01, "ci_high": 0.03},
        "cox_calibration": {"intercept": 0.05, "slope": 0.95},
        "positive_years_vs_base": 2,
        "positive_years_vs_r1": 2,
        "years_required": 2,
        "graduates": graduates,
        "per_year": [{"year": 2024, "n": 10, "positives": 4, "skill_vs_base": 0.1, "skill_vs_r1": 0.02}],
        "reliability": [{"bin": 1, "count": 10, "mean_pred": 0.4, "mean_obs": 0.4}],
    }


def _results():
    return {
        "study": "research.feature_headroom@1",
        "spec_sha256": "abc",
        "k_comparisons": 23,
        "hardware": {"gpu_name": "NVIDIA L4"},
        "targets": {
            "next_buyer": {
                "model_id": "insider.next_buyer@1",
                "rows": 100,
                "positives": 40,
                "decision": "GRADUATE r2_filings (lgbm_free, +0.0200 vs r1_full)",
                "graduating": [
                    {"arm": "r2_all", "learner": "xgb", "lift_vs_r1": 0.03},
                    {"arm": "r2_filings", "learner": "lgbm_free", "lift_vs_r1": 0.02},
                ],
                "arms": {
                    "base": {"n_features": 5, "learners": {"lgbm_free": _learner(0.0, 0.0)}},
                    "r1_full": {"n_features": 15, "learners": {"lgbm_free": _learner(0.05, 0.0)}},
                    "r2_filings": {"n_features": 25, "learners": {"lgbm_free": _learner(0.07, 0.02, True)}},
                    "r2_all": {"n_features": 40, "learners": {"xgb": _learner(0.08, 0.03, True)}},
                },
                "shap_lgbm_free": {"r2_all": {"mean_abs_shap": [
                    {"feature": "a", "share": 0.2}, {"feature": "b", "share": 0.5}]}},
            }
        },
    }


def test_summary_keeps_h1_candidate_apart_from_h2_and_holds_only_aggregates():
    s = uisummary.summarize(_results(), {"next_buyer": {"rows": 60, "positives": 25, "issuers": 7}})
    t = s["targets"][0]
    # The H1 candidate is the lgbm_free arm even though an H2 row has a larger lift.
    assert t["candidate_arm"] == "r2_filings"
    hyp = {(r["arm"], r["learner"]): r["hypothesis"] for r in t["rows"]}
    assert hyp[("r2_filings", "lgbm_free")] == "H1"
    assert hyp[("r2_all", "xgb")] == "H2"
    assert hyp[("base", "lgbm_free")] == "reference"
    # Scored rows are reported apart from export rows.
    assert (t["export_rows"], t["scored_rows"], t["issuers"]) == (100, 60, 7)
    # Drivers are sorted by share; per-year and reliability only for lgbm_free rows.
    assert [d["feature"] for d in t["drivers"]] == ["b", "a"]
    xgb = next(r for r in t["rows"] if r["learner"] == "xgb")
    assert "per_year" not in xgb and "reliability" not in xgb
    text = json.dumps(s, allow_nan=False)
    assert "case_ref" not in text and "predictions" not in text
    assert s["gates"]["min_lift"] == 0.015
