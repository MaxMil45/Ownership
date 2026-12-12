# Research study `research.model_capacity@2`

**Kind:** matched-learner capacity, ownership value-add, and calibration-rigor study on walk-forward data (ADR 0016 §4–5) · **Method:** purged-OOF isotonic calibration extending `model_method@2` (`models/method.v2.md`), as specified below · **Written:** 2026-12-12, committed before any code or run that uses it.

## Why `@2` replaces `@1`

An audit of `research.model_capacity@1` (`research/EVALUATION.md`) uncovered four methodological defects that prevented `@1` from answering the core ADR 0016 §5 question cleanly:

1. **Price-derived survivorship leakage in `insider.next_buyer@1`.** `crates/oe-store/src/models.rs` computes `size_band_ord` (`b3`/`f3`) by joining Stooq's survivors-only `price_daily` table. In the exported data, 50.6% of rows are `size_band_ord = 0` ("unknown"), falling monotonically from 67.7% in 2016 to 38.8% in 2024 as companies that later delisted drop out of Stooq. That violates both the pure-SEC claim of Track 1 and the policy that no price-derived data leaves the local machine for Colab. In `@2`, any `price_derived` column (`size_band_ord` on `next_buyer`) is stripped before upload and excluded from both `x_base` and `x_full`.
2. **Unmatched baseline arm.** `@1` compared flexible learners on `x_full` against *logistic* reference arms (`p_full_ref`, `p_base_ref`), never fitting the same flexible learner on `x_base`. Under ADR 0016 §5, the scientific question is whether ownership/notice filings add skill *over an equally capable baseline* (`Learner(x_full)` vs `Learner(x_base)`), not whether nonlinear trees beat a linear baseline.
3. **Platt-vs-Isotonic confound on `next_buyer`.** `insider.next_buyer@1` uses Platt scaling (`model_method@1`, ECE 0.031), whereas `@1` gave every Python learner isotonic calibration (`model_method@2`), confounding calibration with learner capacity.
4. **Unpurged out-of-fold calibration, biased blend scaling, wasted comparisons, and a weak neural baseline.**
   - `calibration_blocks(n)` trained sub-models on `xtr[:c]` and scored `xtr[c:e]` with zero purge/embargo gap (leaking same-day clusters and overlapping 365-day bankruptcy windows into calibration).
   - `@1`'s `blend` standardized raw logits using in-sample `train_raw` mean/std instead of out-of-fold statistics.
   - `lgbm_mono` duplicated `lgbm_free` on `sale_follows_notice` and `bankruptcy` (which have no sign constraints), wasting 2 of 12 comparisons.
   - Scikit-learn `partial_fit` MLP is not a competitive tabular neural network.

## Question

Using **100% pure SEC filings** (zero price-derived features), **purged and embargoed out-of-fold isotonic calibration**, and **matched baseline vs. full arms** for every learner:

1. **Primary (ownership/notice value-add):** For each target and each distinct learner family, does adding the ownership/notice features (`x_full`) beat the **same learner** fitted on the persistence/accounting baseline (`x_base`) out of sample?
2. **Secondary (decomposition):** How much of `@1`'s apparent gain came from (a) isotonic vs. Platt calibration (`logit_iso` vs. `p_full_ref`), (b) nonlinear modeling of baseline features (`Learner(x_base)` vs. `logit_iso(x_base)`), and (c) genuine ownership/notice signal (`Learner(x_full)` vs. `Learner(x_base)`)?
3. **Inductive bias:** Across four genuinely distinct model families — leaf-wise GBDT (LightGBM), depth-wise GBDT (XGBoost), symmetric/oblivious GBDT (CatBoost), and a GPU-trained Periodic-Embedding Residual Tabular Network (`PeriodicResNet`, Gorishniy et al., NeurIPS 2022) — plus their purged-OOF-standardized ensemble (`blend`), which family generalizes best and calibrates most reliably?

## Data

Exports written by `oe model-export --all` from the local ledger, subject to a mandatory preflight gate (`oe_research preflight`) before any local or Colab run:

| Target | Source model | Walk-forward test years | Lockbox boundary (excluded) | Pure-SEC feature counts (base → full) |
| --- | --- | --- | --- | --- |
| `next_buyer` | `insider.next_buyer@1` | 2019–2024 (6 folds) | `< 2025-01-01` | 5 → 15 (`size_band_ord` stripped) |
| `sale_follows_notice` | `insider.sale_follows_notice@2` | 2024–2025 (2 folds) | `< 2026-01-01` | 5 → 13 (already pure SEC) |
| `bankruptcy` | `company.bankruptcy@1` | 2019–2023 (5 folds) | `< 2024-01-01` | 10 → 16 (already pure SEC) |

**Hard privacy & leakage invariants:**
* Zero cases with `known_on >= lockbox_start` are ever exported or bundled.
* Any feature marked `price_derived` (including `size_band_ord` on `insider.next_buyer@1`) is dropped from the Colab bundle prior to zipping and excluded from `x_base` and `x_full`.
* No Track 2 (`survivors_only`) model, price file, or House report ever enters the bundle.

## Learners (k = 19 primary matched-arm comparisons across 3 targets)

Every learner is fitted **twice** per fold — once on `x_base` and once on `x_full` — using the identical fold, purged inner validation split, and purged OOF isotonic calibrator:

1. `logit_iso` (all 3 targets): L2-regularized logistic regression on training-slice standardized features (`C` ∈ {1e-3, 1e-2, 1e-1, 1.0, 10.0}) with purged OOF isotonic calibration. Isolates calibration from nonlinearity.
2. `lgbm_free` (all 3 targets): LightGBM leaf-wise GBDT, unconstrained. Grid: `num_leaves` ∈ {15, 63} × `min_child_samples` ∈ {50, 200}; fixed `learning_rate=0.05`, `feature_fraction=0.9`, `bagging_fraction=0.8`, `bagging_freq=1`, `lambda_l2=1.0`, max 2,000 rounds, patience 100, `seed=0`, `deterministic=True`.
3. `lgbm_mono` (**`next_buyer` only**, where non-trivial sign constraints exist): identical to `lgbm_free` with spec sign constraints (`non_negative` → +1, `non_positive` → -1, `any` → 0; `monotone_constraints_method="advanced"`).
4. `xgb` (all 3 targets): XGBoost depth-wise GBDT (`tree_method="hist"`, GPU when available). Grid: `max_depth` ∈ {4, 6} × `min_child_weight` ∈ {20, 100}; fixed `learning_rate=0.05`, `subsample=0.8`, `colsample_bytree=0.9`, `reg_lambda=2.0`, max 2,000 rounds, patience 100, `seed=0`.
5. `catboost` (all 3 targets): CatBoost symmetric/oblivious GBDT (GPU when available). Grid: `depth` ∈ {4, 6} × `l2_leaf_reg` ∈ {3.0, 15.0}; fixed `learning_rate=0.05`, max 2,000 iterations, patience 100, `random_seed=0`.
6. `periodic_resnet` (all 3 targets): PyTorch GPU Tabular ResNet with learnable Periodic Numerical Embeddings (`sin(2π·c·x)`, `cos(2π·c·x)` projected via linear + SiLU; Gorishniy et al., NeurIPS 2022), 2 residual blocks (`LayerNorm → Linear → SiLU → Dropout → Linear`), AdamW (`lr=1e-3`, cosine schedule), batch size 1,024, max 40 epochs, early stopping patience 6 on purged inner validation. Input preprocessing strictly fit on the training slice: signed `log1p` (`sign(x)·ln(1 + |x|)`) + z-score clipped to `[-10, 10]` so heavy-tailed counts do not destabilize gradients. Grid: `width` ∈ {128, 256} × `dropout` ∈ {0.1, 0.25} (`n_frequencies=16`, `weight_decay=1e-4`, `seed=0`).
7. `blend` (all 3 targets): Equal-weight average of the raw logits of the nonlinear base learners (`lgbm_free`, `xgb`, `catboost`, `periodic_resnet`, plus `lgbm_mono` on `next_buyer`), where each learner's raw logits are standardized using its **out-of-fold (`oof_raw`) mean and std** (never in-sample `train_raw`), then calibrated with purged OOF isotonic regression.

Total primary comparisons: 7 (`next_buyer`) + 6 (`sale_follows_notice`) + 6 (`bankruptcy`) = **k = 19**.

## Purged Validation and Purged Out-of-Fold Calibration

* **Outer folds:** identical to `model_method@1` §3: one test fold per walk-forward year; training cases satisfy `known_on <= test_start - (horizon_days + embargo_days + 1)`.
* **Inner validation (hyperparameter + early-stopping selection):** inside the training slice (time-ordered), the last 25% of cases form `val`, and `fit` keeps only cases with `known_on <= val_start - (horizon_days + embargo_days + 1)`.
* **Purged OOF calibration:** split the training slice into 4 equal chronological blocks (`b0, b1, b2, b3`). For each calibration block `k ∈ {1, 2, 3}` covering `[cut, end)`, the sub-model trains **only** on training cases with `known_on <= known_on[cut] - (horizon_days + embargo_days + 1)` (skipping a block if fewer than 100 purged training rows remain). This guarantees zero overlapping label windows or same-day company leakage between calibration training and calibration scoring.
* **Isotonic calibrator:** identical pool-adjacent-violators + minimum block size `max(50, n // 100)` + Laplace smoothing `(positives + 0.5) / (cases + 1)` as `model_method@2` §2.

## Measures and Diagnostic Battery

* **Primary (per target × learner, k = 19):** Matched-arm ownership/notice value-add `LL_skill_matched = 1 - LL(Learner(x_full)) / LL(Learner(x_base))`, pooled over walk-forward years, with the deterministic two-way (month × company) bootstrap of `model_method@1` §5 (1,000 draws, seeded by FNV-1a of `research.model_capacity@2|<target>|<learner>|matched`), Bonferroni-adjusted for **k = 19** (`alpha = 0.05 / 19`).
* **Secondary (descriptive):**
  - `LL_skill` of `Learner(x_full)` vs `p_full_ref` (direct comparison to `@1` and Rust reference), and `Learner(x_base)` vs `p_base_ref` (baseline capacity gain).
  - `LL_skill` of `Learner(x_full)` vs `logit_iso(x_full)` (pure learner capacity controlling for calibration).
  - ROC AUC, Brier skill, and **Murphy/Brier decomposition** (Uncertainty, Resolution, Reliability).
  - **Calibration diagnostics:** 10-bin ECE with two-way bootstrap 95% CI, plus **Cox calibration intercept and slope** (`y ~ a + b·logit(p)`).
  - **Cluster & concentration robustness:** company-day inverse-weighted (`1 / day_size`) matched skill, singleton-day (`same_day == 0`) matched skill (for `next_buyer`), and leave-top-10-companies-out matched skill.
  - **Feature attribution receipts:** exact TreeSHAP (`pred_contrib=True` on `lgbm_free`) mean `|SHAP|` per feature across walk-forward test folds plus cross-year Spearman rank stability of top features.
  - **Regime drift:** per-year base rate vs. mean predicted probability and per-year matched skill.

## What counts as a candidate

A learner is a **candidate** for a new pure-SEC model version when:
1. Its Bonferroni-adjusted (`k = 19`) two-way bootstrap range for **matched-arm skill** (`Learner(x_full)` vs `Learner(x_base)`) is strictly above zero;
2. Its matched-arm skill is positive in at least as many walk-forward years as the target's pass rule requires (`5/6` for `next_buyer`, `2/2` for `sale_follows_notice`, `4/5` for `bankruptcy`);
3. Its pooled walk-forward ECE is at most `0.02` (with bootstrap 95% CI reported alongside).

A candidate is **not a finding** and never enters the app directly: walk-forward years have been reused across `@1` and `@2`, so any adopted candidate must freeze its spec and confirm on a fresh forward lockbox (from `2026-11-01` for `next_buyer` and `sale_follows_notice`; after the maintainer's decision on `@1`'s unopened lockbox for `bankruptcy`).

## Expected before running

1. **`sale_follows_notice` should emerge as the strongest, cleanest ownership/notice signal.** Under matched learners, notice features (`log_notice_value`, `has_plan`, `plan_age_log`, `sale_lag_days`) should beat the matched seller-history baseline by roughly `+0.05` to `+0.07` log-loss skill across both years with low ECE.
2. **`next_buyer` matched-arm skill will be substantially smaller than `@1`'s headline `+0.09`, but still clearly positive** (roughly `+0.03` to `+0.055`), because roughly half of `@1`'s gain came from nonlinear persistence (`x_base`) and isotonic calibration (`model_method@2` vs `@1`), while removing Stooq `size_band_ord` removes a non-stationary survivorship artefact.
3. **`bankruptcy` will remain null on matched ownership value-add** (roughly `0.00` to `+0.015`, range including zero), even with stronger learners and purged calibration, confirming that 6 coarse Form 3/4/5 counts add little to balance-sheet distress indicators.
4. **`periodic_resnet` on GPU should narrow the gap with GBDTs dramatically compared to `@1`'s weak scikit-learn MLP**, and `blend` across diverse tree + neural architectures should match or slightly beat the best single learner with tighter calibration.

Reported in full regardless of outcome.
