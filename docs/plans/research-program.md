# Research program on Colab (started 2026-12-12)

The maintainer asked for a research playground on Google Colab (Colab CLI, about 199 compute units on 2026-12-12) and for the models to be pushed until nothing is left on the table. This file is the plan. It builds on ADR 0015 (studies) and ADR 0016 (models) and changes none of their rules.

## Limits that do not move

* **No predictions or recommendations for users.** Models answer narrow, calibrated questions about filings that follow filings; ADR 0016 §6-7 decide where an estimate may appear. "Predict stocks" means measuring how much any model can predict, honestly.
* **Pre-registration.** Every study spec in `research/specs/` is committed before its code or run. A changed spec is a new version.
* **Lockboxes.** `oe model-export` never writes a case on or after its model's lockbox start. The playground can only evaluate on walk-forward years. Anything it finds is a *candidate*; adopting one is a new model version with a fresh forward lockbox (ADR 0016 §4).
* **What leaves the computer.** Only SEC-derived exports (numbers, CIKs, accession-based case ids) go to the Colab runtime. Prices (Stooq, the user's terms) and House reports stay local until the maintainer decides otherwise. Results come back into `data/research/`, never committed. A written summary with aggregate figures only may go into `research/results/`, as with `models/results/`.
* **Compute.** CPU runtimes by default; a GPU only where a study needs one (sequence models, text, OCR). `research/colab/run.ps1` prints the balance before and after and always stops the session.

## Rounds

1. **Learner capacity** (`research.model_capacity@1`, spec written 2026-12-12; DONE 2026-12-12, `research/results/model_capacity.v1.md`: trees are candidates for `next_buyer` and `sale_follows_notice`). Gradient-boosted trees (with and without monotone constraints), a neural network and a blend against the pre-registered logistic arms, on the three Track 1 targets, same cases, features, folds and calibration. Answers: does the learner leave skill on the table?
2. **Feature headroom** (next spec). Richer point-in-time features exported from the ledger: 13F and N-PORT holder changes, the insider's full trading record, company filing behaviour, registry relationships. Answers: does the data leave skill on the table?
3. **More targets** (next specs). Other filings-to-filings questions from the ledger (a 13G holder turning activist, a plan termination followed by sales, a first-time buyer's second buy, a fund opening a position after insiders buy). Each with its own baseline.
4. **Forward lockbox.** Candidates from rounds 1-3 become new model versions whose lockbox starts 2026-11-01 (30-day targets: judgeable once those windows have closed and been loaded).
5. **Track 2** (needs the maintainer): event-to-return models need prices on the runtime and stay `survivors only` on Stooq.

## Playground

`research/` holds a Python package, `oe_research`, that mirrors `model_method@2` exactly: folds, purge, embargo, isotonic calibration, metrics and the seeded two-way bootstrap (unit tests check it against numbers from `oe-model`). `python -m oe_research check` and `capacity` run the parity check and round 1; `oe_research.playground.walk_forward` gives free exploration on walk-forward years only, stamped *exploratory* and logged to `data/research/explorations.tsv`. Round 1 ran locally in 6.6 minutes (20 cores); Colab CPU runtimes have 2 cores, so credits are for GPU work (EVALUATION.md item 14). `research/colab/run.ps1` exports, uploads, runs on Colab, downloads and stops.
