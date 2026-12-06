# Model `insider.sale_follows_notice@2`

**Track:** 1b (Event-to-event, filings only) · **Method:** `model_method@2` (`models/method.v2.md`) · **Status:** Pre-registered · **Written:** 2026-12-06, before any code or run of this version

## What changed from `@1`

Only the calibration: isotonic regression on out-of-fold logits (`model_method@2`) instead of Platt scaling. Question, population, target, the five baseline features, the eight notice features, folds, lockbox window, `k` and the pass / kill thresholds are those of `models/specs/insider.sale_follows_notice.v1.md`, which applies as written for everything this file does not change.

Why: `@1`'s walk-forward run (2026-12-06, lockbox closed) had positive log-loss skill in both years (pooled `LL_skill` +0.048, adjusted range [+0.031, +0.064]) but a pooled walk-forward ECE of 0.031 (2024: 0.030, 2025: 0.034), above the 0.02 the pass rule asks of the lockbox, with an S-shaped reliability curve that two-parameter Platt scaling cannot follow (`method.v2.md`, "Why").

## The lockbox of `@1`

`@1`'s lockbox (2026-01-01 to 2026-10-31) was never opened. Its walk-forward calibration already failed the 0.02 rule in both years, so a look would almost surely have ended `not_shown` and spent the window for nothing. `@1` is retired without a lockbox look. Because the window has never been looked at by any version, `@2` uses it, as ADR 0016 §4 allows for an unopened lockbox.

## When the lockbox is opened (decided before the run)

The maintainer decided on 2026-12-06 that the lockbox is opened once, by the program's run right after the walk-forward run, **if and only if** the walk-forward run of `@2` shows:

1. positive `LL_skill` in both walk-forward years (2024 and 2025), and
2. pooled walk-forward ECE `<= 0.02`.

If either fails, the lockbox stays closed, `@2` ends `not_shown`, and the window stays unspent for a later version. Nothing else about the walk-forward result (the size of the skill, AUC, the weights) may change this decision, and no feature, λ or calibrator setting is adjusted between the walk-forward run and the lockbox look.

## Pass / Kill (unchanged from `@1`)

* **Pass:** lockbox `LL_skill >= 0.02`, Bonferroni two-way CI lower bound `> 0`, positive `LL_skill` in both walk-forward years, lockbox `ECE <= 0.02`.
* **Kill:** lockbox `LL_skill < 0.01`, OR the adjusted CI includes `0`, OR positive in at most 1 of the 2 years.
* **Not shown:** otherwise, or while the lockbox has not been opened.

## Expected before running

Isotonic calibration should bring the walk-forward ECE under 0.02 (it fits the S-shape by construction on training data; whether it holds out of sample is the question). The log-loss skill should stay close to `@1`'s, since the ranking does not change. On the lockbox, a pass is possible but not expected: the 2026 cases have the longest seller histories, which helps the baseline as much as the model, and calibration may drift with the base rate (2024: 75.9% positive, 2025: 77.3%). Reported whatever the result.

## Exclusions and caveats

Those of `@1`, unchanged. In addition: isotonic calibration is a step function smoothed between block means; with few training cases in a probability range it is coarse there. The block minimum (`max(50, n / 100)`) limits that.
