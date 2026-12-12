"""A small end-to-end run of research.model_capacity@1 on a synthetic export."""

import json

import numpy as np
from sklearn.linear_model import LogisticRegression

from oe_research import capacity, playground
from oe_research.data import load_export

from test_method import write_export


def test_reference_check_passes_on_a_consistent_export(tmp_path):
    ex = load_export(write_export(tmp_path))
    from oe_research.data import folds
    r = capacity.check_reference(ex, folds(ex))
    assert r["ok"], r["problems"]


def test_trees_find_the_interaction_the_reference_arm_lacks(tmp_path):
    d = write_export(tmp_path, n=6000)
    out = tmp_path / "run"
    res = capacity.run([d], out, ["lgbm_mono", "lgbm_free", "blend"], years=[2022, 2023], threads=1)
    t = res["targets"]["next_buyer"]
    assert t["reference_check"]["ok"]
    for name in ("lgbm_mono", "lgbm_free", "blend"):
        assert t["learners"][name]["vs_logistic_full"]["ll_skill"] > 0
    assert res["complete_run"] is False  # partial runs never count as the study
    assert (out / "report.md").read_text(encoding="utf-8").startswith("# research.model_capacity@1")
    assert (out / "next_buyer.predictions.csv").exists()
    json.loads((out / "results.json").read_text())


def test_mlp_runs(tmp_path):
    d = write_export(tmp_path, n=2500)
    res = capacity.run([d], tmp_path / "mlp", ["mlp"], years=[2023])
    assert "mlp" in res["targets"]["next_buyer"]["learners"]


def test_playground_compares_any_estimator_with_the_reference(tmp_path):
    ex = load_export(write_export(tmp_path))
    log = tmp_path / "explorations.tsv"
    r = playground.walk_forward(ex, lambda: LogisticRegression(), label="sk_logit", draws=50,
                                log_path=log)
    lines = log.read_text(encoding="utf-8").splitlines()
    assert len(lines) == 2 and "\tsk_logit\t" in lines[1]
    assert r.summary().startswith("EXPLORATORY next_buyer sk_logit")
    # A plain logistic on the full features sees x1 too, but not the interaction: close to 0.
    assert abs(r.vs_full.ll_skill) < 0.05
    assert len(r.per_year) == 5
    assert np.isfinite(r.vs_base.ll_skill)
