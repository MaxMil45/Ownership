# Research program on Colab (started 2026-12-12)

The maintainer asked for a research playground on Google Colab (Colab CLI, about 199 compute units on 2026-12-12) and for the models to be pushed until nothing is left on the table. This file is the plan. It builds on ADR 0015 (studies) and ADR 0016 (models) and changes none of their rules.

## Limits that do not move

* **No predictions or recommendations for users.** Models answer narrow, calibrated questions about filings that follow filings; ADR 0016 §6-7 decide where an estimate may appear. "Predict stocks" means measuring how much any model can predict, honestly.
* **Pre-registration.** Every study spec in `research/specs/` is committed before its code or run. A changed spec is a new version.
* **Lockboxes.** `oe model-export` never writes a case on or after its model's lockbox start. The playground can only evaluate on walk-forward years. Anything it finds is a *candidate*; adopting one is a new model version with a fresh forward lockbox (ADR 0016 §4).
* **What leaves the computer.** Only SEC-derived exports (numbers, CIKs, accession-based case ids) go to the Colab runtime. Prices (Stooq, the user's terms) and House reports stay local until the maintainer decides otherwise. Results come back into `data/research/`, never committed. A written summary with aggregate figures only may go into `research/results/`, as with `models/results/`.
* **Compute.** CPU runtimes by default; a GPU only where a study needs one (sequence models, text, OCR). `research/colab/run.ps1` prints the balance before and after and always stops the session.

## Rounds

1. **Learner capacity** (`research.model_capacity@1`, DONE 2026-12-12, `research/results/model_capacity.v1.md`; superseded by **`research.model_capacity@2`**, DONE 2026-12-12 on Colab **NVIDIA L4 GPU**, 0.85 units spent, `research/results/model_capacity.v2.md`). `@2` fixed four audit defects in `@1` (stripped Stooq-derived `size_band_ord` from `next_buyer`, added matched baseline vs. full arms for every learner, purged & embargoed OOF isotonic calibration, and distinct GPU-accelerated learners: `logit_iso`, `lgbm_free`, `lgbm_mono`, `xgb`, `catboost`, PyTorch `PeriodicResNet`, and OOF-standardized `blend` with full Cox/Murphy/bootstrap-ECE/cluster/TreeSHAP diagnostics). Result: pure-SEC matched ownership/notice value-add is `+0.0827` (`sale_follows_notice`, `lgbm_free`) and `+0.0514` (`next_buyer`, `lgbm_free` / `blend` `+0.0509` / `lgbm_mono` `+0.0396` with Cox slope `1.00` and ECE `0.0106`), while `bankruptcy` remains power-limited (`blend` AUC `0.8558`, matched CI includes zero) and `sale_follows_notice` shows base-rate calibration drift (`Cox intercept +0.39..+0.48`) requiring recent-window recalibration in `@3`.
2. **Feature headroom** (next spec). Richer point-in-time pure-SEC features exported from the ledger: 13F and N-PORT holder changes, investor registry graph relationships, Form 144 seller history, 13D/G events, Item 408 plan events, company filing cadence. Answers: does the full cross-filing ledger leave skill on the table?
3. **GPU-native SEC models & new targets** (next specs, 198.54 Colab units remaining). Pre-2025 `SC 13D` text extraction (opens 10+ years of activist targets), event-sequence Transformers over full chronological company filing streams, and pooled distress (`company.distress@1`).
4. **Forward lockbox.** Freeze `model_method@3` (purged OOF calibration + recent-window recalibration), `insider.next_buyer@2` (pure SEC, no `size_band_ord`), and `insider.sale_follows_notice@3` on forward lockboxes starting `2026-11-01`, plus the live scorecard.
5. **Track 2** (needs the maintainer): event-to-return models require ADR 0003 + a delisting-aware price source (`survivors only` on Stooq).

## Playground

`research/` holds a Python package, `oe_research`, that mirrors `model_method@2` exactly (`check`), enforces pure-SEC preflight/sanitization (`preflight`, `sanitize`), runs `research.model_capacity@2` (`capacity-v2`) with purged OOF calibration, GPU learners (`XGBoost`, `CatBoost`, PyTorch `PeriodicResNet`, `LightGBM` + TreeSHAP), full diagnostics (`diagnostics.py`), and visual HTML scorecards (`scorecard.py`). `oe_research.playground.walk_forward` defaults to pure-SEC features + purged OOF calibration + logged exploration (`data/research/explorations.tsv`). `research/colab/run.ps1` runs preflight sanitization, uploads, runs on Colab CPU/GPU (`-Gpu L4|T4|G4|A100`), downloads and always stops.
