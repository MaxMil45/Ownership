# Research playground

Python tools for model research on a Google Colab runtime or locally. The plan and its limits are in `docs/plans/research-program.md`. The rules of ADR 0015/0016 apply: specs in `research/specs/` are committed before they run, no lockbox case is ever exported, and nothing here produces a recommendation.

* `specs/`: pre-registered research studies (`<name>.v<N>.md`).
* `oe_research/`: the package. It mirrors `model_method@2` (folds, purge, embargo, isotonic calibration, metrics, two-way bootstrap) so Python results compare like for like with `oe model-train`.
* `colab/run.ps1`: export, upload, run on Colab, download, stop.
* `results/`: written summaries with aggregate figures only (no per-case scores).

Exports and run outputs live in `data/research/` (local, never committed). What is wrong with the research so far: `EVALUATION.md`.

```
# once
python -m venv research/.venv; research/.venv/Scripts/python -m pip install -r research/requirements.txt
# export (needs the database)
oe model-export --all
# locally
cd research; .venv/Scripts/python -m oe_research check --exports ../data/research/exports
.venv/Scripts/python -m oe_research capacity --exports ../data/research/exports --out ../data/research/runs/model_capacity.v1
# on Colab (PowerShell, from the repo root)
.\research\colab\run.ps1 -OutName capacity -Arguments 'capacity --exports {EXPORTS} --out {OUT}'
```

Exploration (walk-forward years only, logged to `data/research/explorations.tsv`):

```python
from oe_research import playground as pg
from sklearn.ensemble import HistGradientBoostingClassifier
ex = pg.load("../data/research/exports/insider.next_buyer.v1")
print(pg.walk_forward(ex, lambda: HistGradientBoostingClassifier(), label="hgb").summary())
```
