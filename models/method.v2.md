# Method `model_method@2`

**Governs:** Pre-registered research models under ADR 0016. **Written:** 2026-12-06, before any code or run that uses it.

`model_method@2` is `model_method@1` (`models/method.v1.md`) with one change, in §2 Calibration. Every other section (point-in-time rules, estimator, λ grid, walk-forward folds, purge, embargo, single-look lockbox, labels, metrics, bootstrap, pass / not-shown / kill rules, live scorecard) is unchanged and applies as written in `method.v1.md`.

## Why

`insider.sale_follows_notice@1` (walk-forward run 2026-12-06, lockbox closed) has a pooled walk-forward expected calibration error of 0.031 (0.030 in 2024, 0.034 in 2025), above the 0.02 the pass rule requires. The reliability curve is S-shaped: predictions between 0.56 and 0.75 are too low (mean 0.67 against 0.78 observed), predictions above 0.93 too high (0.984 against 0.958). A two-parameter Platt scaling `sigmoid(a·z + b)` is monotone and linear in the logit and cannot bend both ends at once. The ranking (ROC AUC 0.88) and the log-loss skill are not the problem; the calibration map is.

## §2 Calibration (replaces the `method.v1.md` line)

* **Calibrator:** isotonic regression on the out-of-fold raw logits, fitted strictly on training data, with the same out-of-fold scheme as `@1` (the training slice in time order, four equal blocks, each of blocks 2-4 scored by a model fitted on the blocks before it with the training slice's λ).
* **Fit:** pool-adjacent-violators on the out-of-fold logits sorted ascending (ties kept together), unit weights, giving non-decreasing block means of `y`. Adjacent blocks are then merged, lowest first, until every block holds at least `max(50, n / 100)` out-of-fold cases (`n` = out-of-fold cases), so no block rests on a handful of cases. A block's probability is `(positives + 0.5) / (cases + 1)`, so it is never 0 or 1.
* **Apply:** a raw logit gets the block probability of the block whose logit range contains it; between the mean logits of two neighbouring blocks the probability is interpolated linearly in the logit; below the first and above the last block's mean logit it is that block's probability. The map is non-decreasing, so the ranking of cases (ROC AUC) is unchanged except for ties.
* **Small samples:** with fewer than 60 training cases, or fewer than 200 out-of-fold cases, or out-of-fold cases of one class only, the calibrator is the identity (`p = sigmoid(z)`), as `@1` falls back to `a = 1, b = 0`.
* **Both arms:** the baseline model and the full model are calibrated the same way, so the log-loss comparison stays like for like.
* **Receipts:** per-feature contributions `w_j · z_j` are unchanged (they explain the raw logit); the report adds the calibrator's blocks (mean logit, cases, probability).

A spec says which method it uses. Specs on `model_method@1` keep Platt scaling.
