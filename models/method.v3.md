# Method `model_method@3`

**Governs:** Pre-registered research models under ADR 0016 using frozen tree ensembles and Purged Blocked K-Fold calibration. **Written:** 2026-12-12, before any code, artifact freeze, or forward lockbox run that uses it.

`model_method@3` builds on `model_method@1` (`models/method.v1.md`) and `model_method@2` (`models/method.v2.md`). Every point-in-time rule, purge/embargo rule, single-look lockbox rule, unconditional label rule, proper scoring metric (`LL_skill`, Brier skill, ROC AUC, 10-bin ECE), two-way `(month × company)` bootstrap, and live scorecard decay rule applies as written unless replaced below.

## Why

Two pre-registered studies (`research.model_capacity@2` and `research.feature_headroom@1`) established on 100% pure SEC filings that:
1. Straight-line logistic regression left substantial predictive power unused on heavy-tailed ownership counts, and comparing flexible trees only against logistic baselines confounded learner capacity with feature value-add.
2. Expanding-block out-of-fold calibration (`model_method@2`) suffered a logit-scale mismatch when refitting on 100% of training data (`sale_follows_notice` Cox intercept `+0.389`), whereas **Purged Blocked K-Fold Ensemble calibration (`K = 4`, bidirectional purge + per-block inner early stopping)** reduced `sale_follows_notice` Cox intercept to `+0.096` (`ECE 0.0173`) and kept `next_buyer` at `Cox intercept -0.068` (`ECE 0.0147`).

## §1 Estimator & Runtime Separation (replaces `method.v1.md` §1)

* **Learner family:** Leaf-wise gradient-boosted decision trees (`LightGBM`, binary log-loss objective, `learning_rate = 0.05`, `subsample = 0.8`, `colsample_bytree = 0.9`, `reg_lambda = 2.0`, seed `0`). Hyperparameters are chosen once per training slice on the outer purged validation split (`share = 0.25`, gap = `horizon_days + embargo_days + 1`) over the fixed 4-point grid `num_leaves ∈ {15, 63} × min_child_samples ∈ {50, 200}` (early-stopping patience `100`, max `2000` rounds).
* **Matched arms:** Both `base_arm` (baseline features) and `full_arm` (full features) are fitted with the exact same learner family, grid, and calibration procedure, so `LL_skill(full vs base)` measures pure feature value-add.
* **Training outside Rust, std-only Rust scoring (ADR 0001):** Training runs in Python (`research/oe_research`) and exports both matched arms into one deterministic, SHA-256 checksummed **`oe.tree_ensemble.v1`** artifact. Local scoring (`oe model-scorecard`) uses a pure standard-library Rust scorer in `oe-model` (`oe_model::tree::TreeArtifact`) with zero external dependencies.
* **Verification gates before scoring:** Before scoring any case, Rust verifies:
  1. Schema header (`oe.tree_ensemble.v1`) and FIPS 180-4 SHA-256 digest of the canonical JSON payload;
  2. Exact `model_id` and `spec_sha256` match against the committed spec;
  3. Purge/embargo boundary: `trained_through <= lockbox_start - (horizon_days + embargo_days + 1)`;
  4. Exact ordered `feature_names` match on both `base_arm` and `full_arm`.
* **Cross-language parity:** Fixed fixtures (`crates/oe-model/tests/tree_parity.rs`) independently verify Python/Rust parity (`< 1e-12`) for (a) raw logits and calibrated probabilities across numeric, missing (`NaN`, `Zero`, `None`), categorical, and threshold-boundary inputs, and (b) exact Path-Dependent TreeSHAP contributions as a separate test requirement.

## §2 Calibration (replaces `method.v2.md` §2)

* **Purged Blocked K-Fold Ensemble (`K = 4`):**
  1. Partition the chronologically sorted training slice into `K = 4` equal blocks `[lo, hi)`.
  2. For each block `k`, retain strictly bidirectionally purged/embargoed training indices:
     `tr_k = {i : known_on[i] <= known_on[lo] - (gap_days + 1) OR known_on[i] >= known_on[hi - 1] + (gap_days + 1)}`
     where `gap_days = horizon_days + embargo_days`.
  3. Early-stop member `k` on `tr_k`'s own purged inner validation split (`share = 0.20`, patience `100`, max `2000`), refit member `k` on `tr_k` for those rounds, and score out-of-fold block `[lo, hi)`.
  4. Fit `IsotonicCalibrator` (`model_method@2` PAVA, minimum block size `max(50, n / 100)`, Laplace `+0.5 / +1`) on all valid out-of-fold logits.
  5. At scoring time, compute the **mean raw logit** across the `K` frozen members and apply the isotonic calibrator: `p = calibrator.apply(mean_k(raw_logit_k(x)))`.
* **Additional diagnostics:** Every evaluation reports 10-bin ECE, Cox calibration intercept & slope (`logit(y) ~ intercept + slope * logit(p)`), and 1/company-day weighted skill alongside unit-weighted `LL_skill` and two-way `(month × company)` bootstrap CIs.

## §3 Forward Lockbox & Live Scorecard

* For a model with a forward lockbox `[lockbox_start, lockbox_end]`, the frozen artifact is trained strictly on pre-lockbox cases (`known_on <= lockbox_start - (gap_days + 1)`) and never updated during the lockbox window.
* `oe model-scorecard` inspects resolved forward cases (`known_on + horizon_days <= ledger_date`):
  * **Before lockbox opening (`--open-lockbox` not passed):** reports ONLY operational readiness (artifact checksum/spec verification, case counts, resolved vs. pending label counts, and window completion date) — **never** prints lockbox skill, AUC, or ECE so the single-look guarantee is preserved.
  * **Single-look opening (`--open-lockbox`):** allowed once per `(model_name, lockbox_start, lockbox_end)` window across all versions of that model (enforced in PostgreSQL `model_run`), computes and records the formal Pass / Kill / Not shown verdict and all lockbox metrics.
  * **Post-confirmation live decay monitoring:** once a model has opened its lockbox and passed, `oe model-scorecard` monitors rolling 365-day post-lockbox cases against the frozen calibrated baseline (`No live edge` rule: two consecutive quarters `LL_skill <= 0` OR rolling 365-day `ECE > 0.03` with `>= 200` cases).
