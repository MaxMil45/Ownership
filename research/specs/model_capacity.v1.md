# Research study `research.model_capacity@1`

**Kind:** capacity ablation on walk-forward data (ADR 0016 §4, "alternative learners") · **Method:** `models/method.v2.md` (`model_method@2`), except the learner, as written below · **Written:** 2026-12-12, committed before any code or run that uses it.

## Question

The three Track 1 models fit an L2 logistic regression with at most 12 hand-made features. Is skill being left on the table because the learner is linear? On exactly the same cases, features, folds, purge, embargo and calibration, does a more flexible learner give a lower out-of-sample log loss than the pre-registered logistic model?

This is a question about the learner only. New features, new targets and new data sources are later studies with their own specs.

## Data

Exports written by `oe model-export <model>` from the local ledger (`research/README.md`):

| Target | Model whose cases and features are used | Walk-forward test years | Rows exported |
| --- | --- | --- | --- |
| `next_buyer` | `insider.next_buyer@1` | 2019-2024 | `known_on` before 2025-01-01 |
| `sale_follows_notice` | `insider.sale_follows_notice@2` | 2024-2025 | `known_on` before 2026-01-01 |
| `bankruptcy` | `company.bankruptcy@1` | 2019-2023 | `known_on` before 2024-01-01 |

**No lockbox case is ever exported**, opened or not: every export stops the day before its model's lockbox starts. The `company.bankruptcy@1` lockbox (2024-01-01..2025-09-30) is unopened and stays the maintainer's decision; nothing in this study can read it. Exports hold SEC-derived numbers only (no prices, no House reports), so they may be processed on a private Colab runtime; they are never committed or published.

Each export also carries the Rust walk-forward probabilities of the pre-registered logistic arms (`p_base_ref`, `p_full_ref`) for every walk-forward case, computed by `oe_model::evaluate_model` in the same run. These are the reference arms; nothing in Python refits them.

## Learners (k = 4 per target, 12 comparisons in all)

All learners see the model's **full** feature set, in the export's column order, and nothing else.

1. `lgbm_mono`: LightGBM gradient-boosted trees with a monotone constraint per feature taken from the spec's sign constraint (`non_negative` → +1, `non_positive` → -1, `any` → 0).
2. `lgbm_free`: the same without monotone constraints.
3. `mlp`: a feed-forward network (two hidden layers, ReLU, early stopping) on features z-scored inside the training slice.
4. `blend`: the mean of the raw logits of `lgbm_mono`, `lgbm_free` and `mlp`, z-scored per learner inside the training slice, then calibrated.

**Hyperparameters.** Fixed grids, not changed after the first run:

* `lgbm_mono`, `lgbm_free`: `num_leaves` ∈ {15, 63} × `min_child_samples` ∈ {50, 200}; fixed `learning_rate` 0.05, `feature_fraction` 0.9, `bagging_fraction` 0.8 (every round), `lambda_l2` 1.0, at most 2,000 rounds, early stopping after 100 rounds without improvement, `seed` 0, `deterministic` true.
* `mlp`: hidden layers ∈ {(64, 32), (128, 64)} × L2 penalty `alpha` ∈ {1e-4, 1e-2}; Adam, learning rate 1e-3, batch 512, at most 200 epochs, early stopping after 10 epochs without improvement, `random_state` 0 (scikit-learn `MLPClassifier`, one `partial_fit` per epoch).
* `blend`: none of its own; it uses the three learners as chosen.

Inside each training slice, the last 25% of cases in time order, after a gap of `horizon_days + embargo_days` days, are the inner validation set; the grid point with the lowest inner log loss is chosen, its boosting rounds or epochs fixed by early stopping on that inner set, and it is refitted on the whole training slice with that number of rounds or epochs. The test fold is never seen.

**Calibration.** As `model_method@2` §2: isotonic regression on out-of-fold raw scores from the training slice in time order, four equal blocks, blocks 2-4 each scored by the learner fitted (with the chosen hyperparameters) on the blocks before it; identity below 60 training cases or 200 out-of-fold cases.

**Folds.** As `model_method@1` §3: one test fold per walk-forward year; training cases are those with `known_on <= test_start - (horizon_days + embargo_days + 1)`.

## Measures

* **Primary (per target × learner):** `LL_skill = 1 - LL_learner / LL_logistic_full`, pooled over the walk-forward years, with the two-way (month × company) bootstrap of `model_method@1` §5, 1,000 draws, seeded by FNV-1a of `research.model_capacity@1|<target>|<learner>`, range adjusted for **k = 12** (alpha = 0.05 / 12).
* **Secondary (descriptive):** each learner against the reference baseline arm (`p_base_ref`), skill per year, ROC AUC, Brier skill, 10-bin ECE, and the reference logistic arms' own figures reproduced from the export (a check that the Python metrics equal the Rust ones).

## What counts as a candidate

A learner is a **candidate** for a target when (a) its adjusted range against the logistic full arm leaves out zero on the positive side, (b) its skill against the logistic full arm is positive in at least as many walk-forward years as the target's model requires for a pass (5/6, 2/2, 4/5), and (c) its pooled walk-forward ECE is at most 0.02.

A candidate is **not a finding** and is never shown in the app. These walk-forward years were already used to develop the logistic models, so this study can only nominate. Adopting a candidate means a new model version with its own spec, the candidate learner frozen with its grid, and a **fresh forward lockbox** that starts after every window already looked at: for `next_buyer` and `sale_follows_notice`, cases from 2026-11-01 on (judgeable once their 30-day windows have closed and been loaded); for `bankruptcy`, only after the maintainer's decision on the unopened `@1` lockbox.

## Expected before running

Small gains at most. The features are few and already shaped by hand (logs, clamps, flags), and the logistic arms are calibrated the same way, so trees should mostly find interactions such as role × size or recent flow × routine status. Best guess: `sale_follows_notice` gains the most (ROC AUC 0.88, many cases, sharp thresholds on plan age and planned sale date); `next_buyer` a little (+0.000 to +0.005); `bankruptcy` nothing reliable (few positives, wide ranges). A candidate in no target is a useful answer: then the remaining headroom lies in features and data, not the learner. Reported whatever the result.
