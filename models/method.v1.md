# Method `model_method@1`

**Governs:** Pre-registered research models under ADR 0016.

## 1. Point-in-time honesty (`as_of`)

Every feature for a case becoming public on `known_on = t` MUST be computed solely from data publicly known on or before `t`:

* **As-first-reported filings:** Use earliest accepted filings (`(accepted_at AT TIME ZONE 'America/New_York')::date <= t`), including rows later superseded by amendments; never read post-`t` amendments.
* **Canonical identities:** Resolve `owner_cik` to `investor_id` using `investor_link.known_on <= t` (falling back to `owner_cik` when unlinked at `t`).
* **Size & prices (Track 2 / size band):** Use unadjusted point-in-time market cap `M̂(t) = S₀ × factor(t₀) × close(t)` and trailing price features strictly `<= t`.
* **Invariance gate:** Every model's feature extractor MUST pass the `future_mutation_invariance_gate` test under all five future mutations (amendment after `t`, reverse split after `t`, companyfacts share count filed after `t`, post-entry cluster buyer, and future delisting/missing price).

## 2. Model family

* **Estimator:** L2-regularised logistic regression fitted by **coordinate descent** on z-scored features (mean/std computed strictly inside each training fold), with optional sign constraints (`non_negative`, `non_positive`, `any`) enforced by projecting each coordinate update onto the feasible half-line (`w_j = max(0, w_j)` or `min(0, w_j)`).
* **Regularisation:** `λ` is selected on a log-spaced grid inside each training fold by temporal inner validation (never peeking at the test fold or lockbox).
* **Calibration:** Out-of-fold Platt scaling (2-parameter logistic regression on out-of-fold raw logits) fitted strictly on training folds.
* **Receipts:** Every scored case emits per-feature log-odds contributions (`w_j * z_j`) so any estimate can be audited back to the filing facts.

## 3. Validation, purging, embargo, and single-look lockbox

* **Expanding walk-forward folds:** One test fold per calendar year in the spec's walk-forward range.
* **Label-window purge:** Exclude any training case whose label window overlaps the test fold (`train.known_on + horizon_days >= test_start`).
* **Embargo:** Exclude any training case within an additional 21 trading days (~30 calendar days) before `test_start` (`train.known_on + horizon_days + 30 > test_start`).
* **Single-look lockbox:** The lockbox window is held out until the spec is frozen and walk-forward checks pass. Once opened (`--open-lockbox`), `model_run.lockbox_opened = true` is recorded and the lockbox CANNOT be re-opened for the same `model_id`. Phase 3 feature/source additions are ablated on walk-forward OOS and promoted only on a fresh forward lockbox (new `model_id` / version).

## 4. Labels and deregistration handling

* **Track 1 (unconditional):** `y = 1` iff the target public event occurs in `(known_on, known_on + horizon_days]`, else `y = 0`. Companies that file Form 15 or Form 25 during the window remain `y = 0` (no subsequent Form 4 buy occurred); the count of cases with a Form 15/25 deregistration during the window is reported separately as a diagnostic, never dropped from calibration.
* **Track 2 (`survivors only` on Stooq):** Cases without a valid future price series are counted in split `no_series` categories and delisting counts, and all Track 2 outputs on Stooq are permanently labelled **`survivors only`**. Track 2 cannot be promoted as a finding without a delisted-aware price source and Shumway (1997) `−30% / 0% / −100%` delisting-return sensitivity checks.

## 5. Metrics, baseline, and uncertainty

Every model is scored against its pre-registered **simple baseline** fitted on the exact same folds:

* **Log loss:** `LL = -(1/N) Σ [ y_i ln(p_i) + (1 - y_i) ln(1 - p_i) ]` (with `p_i` clipped to `[1e-6, 1 - 1e-6]`).
* **Relative log-loss skill:** `LL_skill = 1 - LL_model / LL_baseline` (positive = model beats baseline; reported alongside raw `ΔLL = LL_baseline - LL_model` in nats).
* **Brier score & skill:** `Brier = (1/N) Σ (p_i - y_i)²`, `BSS = 1 - Brier_model / Brier_baseline`.
* **ROC AUC:** Rank-based area under the ROC curve.
* **Calibration (ECE & reliability curve):** 10 equal-count probability bins; `ECE = Σ (n_b / N) |mean_y_b - mean_p_b|`.
* **Two-way bootstrap CI:** 1,000 deterministic bootstrap draws resampling months and companies jointly (`month × company`, seeded by FNV-1a of `model_id`), Bonferroni-adjusted across the spec's `k` primary comparisons.

## 6. Pass / Not-shown / Kill rules & Live scorecard

* **Pass:** Lockbox `LL_skill >= pass_min_skill` (default `0.02`) with Bonferroni-adjusted two-way CI lower bound `> 0`, positive `LL_skill` in at least `min_positive_folds` walk-forward years (default `5/6` for Track 1), and lockbox `ECE <= 0.02`.
* **Kill:** Lockbox `LL_skill < kill_below_skill` (default `0.01`), OR adjusted CI includes `0`, OR positive in `<= 3/6` walk-forward years.
* **Not shown:** Walk-forward only (lockbox not opened), OR between Kill and Pass thresholds, OR calibration `ECE > 0.02`, OR Track 2 on Stooq (`survivors only`).
* **Live scorecard (`No live edge`):** Once live scoring runs, if rolling 12-month live log loss is worse than the baseline for 2 consecutive quarters OR rolling 12-month ECE exceeds `0.06`, the model is automatically flagged **`No live edge`** and hidden from detail pages.
