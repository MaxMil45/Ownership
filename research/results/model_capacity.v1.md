# Result: `research.model_capacity@1`

**Spec:** `research/specs/model_capacity.v1.md` (SHA-256 `9fba002697ba…`, pushed in `794d19b` before any code) · **Run:** 2026-12-12, local (20 cores, 6.6 min; LightGBM 4.7.0, scikit-learn 1.10.0, NumPy 2.5.5) on exports of the ledger of 2026-12-04 · **Written:** 2026-12-12

Aggregate figures only. Per-case probabilities stay local (`data/research/runs/model_capacity.v1/`). Walk-forward years only: no lockbox case was exported, so **nothing here is a finding**. A candidate is a reason to write a new model version with a fresh forward lockbox.

## Check before the result

For all three targets the Python method reproduces the Rust walk-forward run: identical fold membership and training counts, log loss, ECE and ROC AUC of both logistic arms per year within 1e-9, and the pooled two-way bootstrap range to the last digit (`next_buyer` [+0.0047, +0.0306], `sale_follows_notice` [+0.0127, +0.0447], `bankruptcy` [-0.0087, +0.0147]). The isotonic calibrator gives the same blocks in both languages (shared golden test). The same check passed on a Colab runtime.

## Result (skill against the pre-registered logistic full arm, k = 12)

| Target | Learner | Skill | Adjusted range | ROC AUC (logistic) | ECE | Years > 0 | Candidate |
| --- | --- | ---: | --- | --- | ---: | ---: | --- |
| `next_buyer` | `lgbm_mono` | +0.083 | [+0.035, +0.125] | 0.757 (0.689) | 0.008 | 6/6 | **yes** |
| | `lgbm_free` | +0.091 | [+0.023, +0.123] | 0.763 | 0.013 | 6/6 | **yes** |
| | `mlp` | +0.039 | [-0.010, +0.080] | 0.720 | 0.013 | 6/6 | no |
| | `blend` | +0.089 | [+0.035, +0.142] | 0.760 | 0.011 | 6/6 | **yes** |
| `sale_follows_notice` | `lgbm_mono` = `lgbm_free` | +0.054 | [+0.025, +0.080] | 0.897 (0.884) | 0.013 | 2/2 | **yes** |
| | `mlp` | +0.034 | [+0.003, +0.060] | 0.897 | 0.018 | 2/2 | **yes** |
| | `blend` | +0.059 | [+0.036, +0.081] | 0.900 | 0.014 | 2/2 | **yes** |
| `bankruptcy` | `lgbm_mono` = `lgbm_free` | +0.023 | [-0.024, +0.068] | 0.851 (0.829) | 0.001 | 4/5 | no |
| | `mlp` | +0.021 | [-0.029, +0.058] | 0.851 | 0.001 | 3/5 | no |
| | `blend` | +0.030 | [-0.020, +0.074] | 0.856 | 0.001 | 4/5 | no |

`lgbm_mono` and `lgbm_free` are the same model for `sale_follows_notice` and `bankruptcy`: those specs constrain no sign, so there was nothing to make monotone (see `research/EVALUATION.md`).

## What it means

* **The learner was leaving a lot on the table for `next_buyer`.** Trees cut the walk-forward log loss by 8-9% against the logistic model, positive in every year (+0.065 to +0.122), and are better calibrated (ECE 0.008-0.013 against 0.031). For scale: the logistic model added +0.019 over its baseline; trees add about five times that again. Trees on the six *baseline* features alone already beat the full logistic model by about +0.05 (exploratory check): the buyer counts are heavy-tailed (median 1, 99th percentile 59), and a linear term in a raw count cannot follow that.
* **Not an artefact of big same-day clusters.** On cases with no other buyer that day, `lgbm_mono` still gains +0.082 (adjusted range [+0.048, +0.120]); weighting each company-day once gives +0.074 to +0.087 (exploratory checks on the study's own predictions).
* **`sale_follows_notice` gains +0.05 to +0.06**, both years, calibrated within the 0.02 rule. Its `@2` logistic model missed the pass rule on calibration alone (lockbox ECE 0.0212); trees are both more accurate and better calibrated on walk-forward.
* **`bankruptcy`: positive in 4 of 5 years, but the ranges include zero.** About 1,000 positives in the walk-forward years are too few to tell +0.02 from nothing.
* **The MLP is the weakest learner everywhere.** That says more about the scikit-learn `partial_fit` network (stopped after 1-21 epochs) than about neural networks.

## Next

1. A new model version per candidate target, `insider.next_buyer@2` and `insider.sale_follows_notice@3`: spec first, learner frozen as here (`lgbm_mono` is the simplest candidate that keeps the sign rules; `blend` scores a little higher but has three moving parts), receipts from per-feature contributions (TreeSHAP), and a forward lockbox from 2026-11-01. It can be judged only once those cases' 30-day windows have closed and been loaded.
2. Rounds 2 and 3 of `docs/plans/research-program.md` (features, more targets) with trees as the default learner.
