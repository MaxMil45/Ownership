# Research playground

Python tools for model research on a Google Colab runtime or locally. The plan and its limits are in `docs/plans/research-program.md`. The rules of ADR 0015/0016 apply: specs in `research/specs/` are committed before they run, no lockbox case is ever exported, and nothing here produces a recommendation.

* `specs/`: pre-registered research studies (`<name>.v<N>.md`).
* `oe_research/`: the package. It mirrors `model_method@2` (folds, purge, embargo, isotonic calibration, metrics, two-way bootstrap) so Python results compare like for like with `oe model-train`.
* `colab/run.ps1`: export, upload, run on Colab, download, stop.
* `results/`: written summaries with aggregate figures only (no per-case scores).

Exports and run outputs live in `data/research/` (local, never committed).
