# Research playground

Python tools for model research on a Google Colab GPU runtime or locally. The plan and its limits are in `docs/plans/research-program.md`. The rules of ADR 0015/0016 apply: specs in `research/specs/` are committed before they run, no lockbox case is ever exported, no price-derived feature leaves this computer, and nothing here produces a recommendation.

* `specs/`: pre-registered research studies (`<name>.v<N>.md`).
* `oe_research/`: the package. Mirrors `model_method@2` for exact Rust parity (`check`), adds purged & embargoed OOF calibration (`purged_calibration_blocks`), pure-SEC preflight/sanitization (`preflight`, `sanitize`), GPU learners (`LightGBM` + TreeSHAP, `XGBoost`, `CatBoost`, PyTorch `PeriodicResNet`, purged-OOF `blend`), publication-grade diagnostics (`diagnostics.py`: Cox slope/intercept, Murphy Brier decomposition, bootstrap ECE CIs, cluster & leave-top-10 robustness, cross-year SHAP stability), and visual HTML scorecards (`scorecard.py`).
* `colab/run.ps1`: preflight + sanitize (strips `price_derived` columns), bundle, run on Colab CPU/GPU (`-Gpu L4|T4|G4|A100`, `-DryRun`), download, always stop.
* `results/`: written summaries with aggregate figures only (no per-case scores).

Exports and run outputs live in `data/research/` (local, never committed). Full audit and prioritized next results: `EVALUATION.md`.

```
# once
python -m venv research/.venv; research/.venv/Scripts/python -m pip install -r research/requirements.txt
# export (needs the database)
oe model-export --all
# preflight & parity check locally
cd research
.venv/Scripts/python -m oe_research preflight --exports ../data/research/exports --allow-price-derived
.venv/Scripts/python -m oe_research check --exports ../data/research/exports
# run capacity-v2 on Google Colab L4 GPU (PowerShell, from the repo root; auto-strips price-derived columns)
.\research\colab\run.ps1 -OutName model_capacity.v2 -Gpu L4 -Arguments 'capacity-v2 --exports {EXPORTS} --out {OUT}'
```

Exploration (walk-forward years only, pure-SEC + purged OOF calibration by default, logged to `data/research/explorations.tsv`):

```python
from oe_research import playground as pg
from sklearn.ensemble import HistGradientBoostingClassifier
ex = pg.load("../data/research/exports/insider.next_buyer.v1")
print(pg.walk_forward(ex, lambda: HistGradientBoostingClassifier(), label="hgb", matched_base=True).summary())
```
