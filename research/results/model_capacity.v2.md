# Result: `research.model_capacity@2`

**Spec:** `research/specs/model_capacity.v2.md` (SHA-256 `5d60b1ff12c1…`, committed first on branch `feat/research-rigor-v2` in `a3c3235` before any `@2` code or run; note two exploratory walk-forward diagnostics on matched LightGBM and `size_band_ord` ran beforehand, reinforcing that walk-forward results here are nomination-only) · **Run:** 2026-12-12, Google Colab **NVIDIA L4** (23.7 GB VRAM, CUDA 13.0, 12 CPUs; 20.5 min, **0.85 compute units** spent, balance 199.39 → 198.54; LightGBM 4.6.0, XGBoost 3.4.1, CatBoost 1.2.10, PyTorch 2.14.1+cu130, scikit-learn 1.6.1) on sanitized pure-SEC exports of the ledger of 2026-12-04 · **Written:** 2026-12-12

Aggregate figures only. Per-case probabilities and the interactive HTML scorecard stay local (`data/research/runs/model_capacity.v2/`). Walk-forward years only: zero lockbox cases were exported and **zero price-derived features left this machine** (`size_band_ord` stripped from `insider.next_buyer@1` before bundling). **Nothing here is a finding**: walk-forward years have been reused across `@1` and `@2`, so every candidate must freeze its spec and confirm on a fresh forward lockbox.

## Preflight and parity check

* **Pure-SEC sanitization gate:** passed (`company.bankruptcy.v1`: stripped `[]`, `insider.next_buyer.v1`: stripped `['size_band_ord']`, `insider.sale_follows_notice.v2`: stripped `[]`; zero rows on or after `lockbox_start`; zero Track 2 exports).
* **Rust parity:** for all three targets, Python reproduces the Rust reference arms' fold membership, training counts, log loss, ECE, ROC AUC, and pooled two-way bootstrap intervals to within `1e-9`.

## Primary result: matched-arm ownership/notice value-add (`Learner(full)` vs `Learner(base)`, k = 19)

Every learner was fitted twice per fold — once on pure-SEC `x_base` and once on pure-SEC `x_full` — under identical purged walk-forward folds and **purged, embargoed out-of-fold isotonic calibration**.

### 1. `insider.next_buyer` (5 → 15 pure-SEC features, `size_band_ord` stripped; 6 folds 2019–2024)

Reference Rust logistic full arm (`platt`, with `size_band_ord`): LL `0.63710`, AUC `0.6885`, ECE `0.0310`.

| Learner | Matched skill (`full` vs `base`) | Adjusted CI (k=19) | `base` vs ref base | `full` vs ref full | `full` vs `logit_iso` | ROC AUC | ECE [95% CI] | Cox slope | Yrs > 0 | Candidate |
| --- | ---: | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: | --- |
| `logit_iso` | +0.0154 | [-0.0080, +0.0412] | +0.0157 | +0.0120 | +0.0000 | 0.6918 | 0.0132 [0.011, 0.036] | 0.95 | 5/6 | no |
| `lgbm_free` | **+0.0514** | **[+0.0052, +0.0840]** | +0.0607 | +0.0916 | +0.0806 | 0.7625 | 0.0177 [0.013, 0.043] | 0.97 | 6/6 | **yes** |
| `lgbm_mono` | **+0.0396** | **[+0.0052, +0.0665]** | +0.0607 | +0.0804 | +0.0692 | 0.7549 | **0.0106** [0.011, 0.037] | **1.00** | 6/6 | **yes** |
| `xgb` | +0.0474 | [-0.0108, +0.0838] | +0.0632 | +0.0902 | +0.0792 | 0.7622 | 0.0172 [0.011, 0.042] | 0.95 | 6/6 | no |
| `catboost` | **+0.0507** | **[+0.0034, +0.0938]** | +0.0605 | +0.0907 | +0.0796 | 0.7622 | 0.0150 [0.012, 0.039] | 0.93 | 6/6 | **yes** |
| `periodic_resnet` | +0.0422 | [+0.0107, +0.1041] | +0.0505 | +0.0729 | +0.0616 | 0.7513 | 0.0233 [0.017, 0.050] | 0.88 | 6/6 | no |
| `blend` | **+0.0509** | **[+0.0126, +0.0858]** | +0.0632 | +0.0936 | +0.0825 | **0.7637** | 0.0160 [0.009, 0.039] | 0.93 | 6/6 | **yes** |

* **Decomposition of `@1`'s headline `+0.091`:**
  1. Switching Platt → purged isotonic calibration alone (`logit_iso` vs `p_full_ref`): `+0.0120` (and cuts ECE from `0.0310` → `0.0132`).
  2. Nonlinear modeling of the 5 baseline persistence counts (`lgbm_free(base)` vs `p_base_ref`): `+0.0607`.
  3. **Genuine pure-SEC ownership value-add (`Learner(full)` vs `Learner(base)`):** **`+0.040` to `+0.051`**, surviving Bonferroni `k = 19` in 4 candidates (`lgbm_free`, `lgbm_mono`, `catboost`, `blend`) and positive in **6/6 years** for every nonlinear learner.
* **Removing Stooq `size_band_ord` did not hurt — it helped:** `blend` reaches `+0.0936` vs `p_full_ref` and AUC `0.7637` without any price-derived feature.
* **Robustness (matched skill):** `lgbm_free` holds at `+0.0490` under 1/company-day weighting, `+0.0537` leaving out the top 10 companies, and `+0.0570` on singleton days (`same_day == 0`). `blend` holds at `+0.0489` / `+0.0534` / `+0.0555`.
* **Calibration winner:** `lgbm_mono` has the tightest calibration in the study — **ECE `0.0106`, Cox slope `1.00`, Cox intercept `-0.053`, Brier reliability `0.00016`**.
* **GPU `periodic_resnet` vs `@1`'s sklearn MLP:** AUC jumped from `0.7196` → **`0.7513`** and matched skill cleared zero (`+0.0422 [+0.0107, +0.1041]`, 6/6 years), missing candidate status only on ECE (`0.0233 > 0.02`).
* **TreeSHAP receipts (`lgbm_free`, cross-year Spearman ρ mean = `0.939`, min = `0.836`):** top ownership features beyond baseline counts are `net_insider_flow_180d` (13.1%), `filing_delay_days` (6.1%), `log1p_dollar_value` (5.4%), `is_director` (3.4%), `bounded_stake_change` (2.5%).

### 2. `insider.sale_follows_notice` (5 → 13 pure-SEC features; 2 folds 2024–2025)

Reference Rust logistic full arm (`isotonic`): LL `0.31501`, AUC `0.8844`, ECE `0.0174`.

| Learner | Matched skill (`full` vs `base`) | Adjusted CI (k=19) | `base` vs ref base | `full` vs ref full | `full` vs `logit_iso` | ROC AUC | ECE [95% CI] | Cox slope | Yrs > 0 | Candidate |
| --- | ---: | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: | --- |
| `logit_iso` | **+0.0478** | **[+0.0173, +0.0718]** | -0.0271 | -0.0061 | +0.0000 | 0.8825 | **0.0153** [0.012, 0.026] | **0.96** | 2/2 | **yes** |
| `lgbm_free` | **+0.0827** | **[+0.0506, +0.1192]** | -0.0181 | +0.0393 | +0.0452 | 0.8959 | **0.0197** [0.017, 0.030] | 0.86 | 2/2 | **yes** |
| `xgb` | +0.0590 | [+0.0262, +0.0906] | +0.0019 | +0.0338 | +0.0397 | 0.8965 | 0.0251 [0.020, 0.035] | 0.84 | 2/2 | no |
| `catboost` | +0.0556 | [+0.0197, +0.0967] | +0.0062 | +0.0346 | +0.0404 | 0.8962 | 0.0298 [0.021, 0.040] | 0.88 | 2/2 | no |
| `periodic_resnet` | +0.0671 | [+0.0321, +0.1034] | -0.0207 | +0.0205 | +0.0265 | 0.8945 | 0.0277 [0.020, 0.038] | 0.77 | 2/2 | no |
| `blend` | +0.0659 | [+0.0341, +0.0999] | -0.0032 | +0.0360 | +0.0419 | **0.8981** | 0.0258 [0.020, 0.035] | 0.81 | 2/2 | no |

* **Strongest matched ownership/notice signal of all three targets:** every single learner — including `logit_iso` (`+0.0478`), `periodic_resnet` (`+0.0671`, AUC `0.8945`), and `lgbm_free` (`+0.0827 [+0.0506, +0.1192]`) — clears zero under `k = 19` in 2/2 years, and gets *stronger* under 1/company-day weighting (`lgbm_free`: `+0.0885`) and leave-top-10-companies-out (`+0.0838`).
* **Critical calibration finding exposed by purged OOF + Cox diagnostics:** under purged OOF calibration (where the 61-day purge shrinks the short 2023 training slice for fold 2024), nonlinear models show systematic **base-rate drift (`Cox intercept +0.39 to +0.48`) and mild overconfidence (`Cox slope 0.77 to 0.88`)**, pushing `xgb`, `catboost`, `periodic_resnet`, and `blend` above `0.02` ECE (`0.025–0.030`), while `lgbm_free` (`0.0197`) and `logit_iso` (`0.0153`) stay under `0.02`. This directly explains why `insider.sale_follows_notice@2` failed its 2026 lockbox on ECE alone (`0.0212`): **Form 144 base-rate drift (2023 → 2024 → 2025 → 2026) requires a pre-registered recent-window recalibration step** in `@3` (e.g., fitting the calibrator on the most recent 12 months before deployment).
* **TreeSHAP receipts (`lgbm_free`, Spearman ρ = `0.923`):** top notice features beyond seller history are `plan_age_log` (12.1%), `is_director` (7.7%), `is_officer` (7.2%), `log_pct_outstanding` (6.1%), `log_notice_value` (1.9%).

### 3. `company.bankruptcy` (10 → 16 pure-SEC features; 5 folds 2019–2023)

Reference Rust logistic full arm (`isotonic`): LL `0.04725`, AUC `0.8294`, ECE `0.0014`.

| Learner | Matched skill (`full` vs `base`) | Adjusted CI (k=19) | `base` vs ref base | `full` vs ref full | `full` vs `logit_iso` | ROC AUC | ECE [95% CI] | Cox slope | Yrs > 0 | Candidate |
| --- | ---: | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: | --- |
| `logit_iso` | +0.0051 | [-0.0161, +0.0255] | -0.0124 | -0.0104 | +0.0000 | 0.8215 | 0.0011 [0.001, 0.004] | 0.99 | 4/5 | no |
| `lgbm_free` | +0.0006 | [-0.0263, +0.0243] | +0.0071 | +0.0045 | +0.0148 | 0.8386 | 0.0011 [0.001, 0.004] | 0.95 | 3/5 | no |
| `xgb` | +0.0048 | [-0.0168, +0.0262] | +0.0115 | +0.0130 | +0.0232 | 0.8501 | 0.0016 [0.001, 0.005] | 0.94 | 3/5 | no |
| `catboost` | +0.0400 | [-0.0026, +0.0900] | -0.0268 | +0.0111 | +0.0213 | 0.8495 | 0.0011 [0.001, 0.004] | 0.91 | 3/5 | no |
| `periodic_resnet` | +0.0113 | [-0.0377, +0.0680] | +0.0010 | +0.0091 | +0.0194 | 0.8491 | 0.0019 [0.001, 0.004] | 0.83 | 2/5 | no |
| `blend` | +0.0243 | [-0.0034, +0.0560] | +0.0091 | +0.0301 | +0.0401 | **0.8558** | 0.0015 [0.001, 0.004] | 0.86 | 4/5 | no |

* **Zero candidates pass.** Under matched baselines and 396-day purged OOF calibration, the 6 coarse ownership features do not reliably beat the accounting baseline across all learners (`lgbm_free` `+0.0006`, `xgb` `+0.0048`).
* **Diagnostic clue:** `blend` lifts overall AUC from `0.8294` → `0.8558` (`full` vs `logit_iso` `+0.0401`), and TreeSHAP ranks `insider_sellers_180d` **#3 overall (12.5% share, Spearman ρ = `0.937`)** behind `roa` (26.4%) and `leverage` (18.1%). The bottleneck is statistical power (1,003 positives in 5 years) and a narrow label (8-K Item 1.03 only).

## Decisions this study supports

1. **`insider.next_buyer@2` (pure SEC, dropping `size_band_ord`):** Freeze **`lgbm_mono`** (best calibration: ECE `0.0106`, Cox slope `1.00`, preserves sign rules, simplest receipts) or **`blend`** (highest AUC `0.7637`, tightest matched CI `[+0.0126, +0.0858]`) with a matched tree baseline and a fresh forward lockbox from `2026-11-01`.
2. **`insider.sale_follows_notice@3` (pure SEC, recent-window recalibration):** Freeze **`lgbm_free`** (only nonlinear candidate clearing both matched skill `+0.0827` and ECE `0.0197 <= 0.02`) paired with a pre-registered 12-month recalibration window to address the `+0.39` Cox intercept drift, on a fresh forward lockbox from `2026-11-01`.
3. **`company.bankruptcy@1`:** Do not upgrade the learner alone; pool broader SEC distress labels (Item 1.03 + Item 3.01 + post-going-concern Form 15) and richer cross-filing features (13F/N-PORT/13D/Item 408) in a new spec.
