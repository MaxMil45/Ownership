# Research result `research.feature_headroom@1`

**Spec:** [`research/specs/feature_headroom.v1.md`](../specs/feature_headroom.v1.md) (SHA-256 `3bbda9faaf1e…`, committed first on `feat/research-rigor-v2` in `6d35d1e` before any Round 2 feature-extractor code or run) · **Run date:** 2026-12-12 · **Hardware:** Google Colab **NVIDIA L4** (23.7 GB VRAM, CUDA 13.0, 12 CPUs; `2.22` compute units spent, 50.3 min; balance `198.54 → 196.32`) · **Method:** Purged Blocked K-Fold Ensemble calibration (`K = 4`, bidirectional purge + per-block inner early stopping) · **Comparisons:** `k = 23` primary comparisons (Bonferroni `α = 0.05 / 23`, 1,000 two-way month × company bootstrap draws) · **Data:** 100% pure SEC filings (`oe model-export --round2`; zero price tables, zero derived mutable tables, zero lockbox rows; 41/41 PostgreSQL tests incl. `round2_cross_filing_features_are_invariant_under_up_to_none`; exact `0.000e+00` feature parity on Round 1 benchmark columns) · **Complete run:** **yes**.

> Walk-forward years only (`next_buyer` 2019–2024, `sale_follows_notice` 2024–2025, `distress` 2019–2023). No lockbox case was exported (`company.bankruptcy@1`'s `2024-01-01..2025-09-30` lockbox remains unopened). Every graduating arm below is a **walk-forward candidate**, never a finding: confirmation requires freezing versioned specs and scoring a fresh forward lockbox from `2026-11-01`.

## Headline Decisions (Per Pre-Registered Adoption & Stopping Rules)

| Target | Walk-forward cases (pos) | Pre-registered decision | Best arm (`lgbm_free`) | Lift vs `r1_full` [k=23 CI] | Skill vs `base` [k=23 CI] | ROC AUC | ECE | Cox (int, slope) | Yrs > `r1_full` |
| --- | ---: | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `sale_follows_notice` | 96,828 (73,896) | **GRADUATE `r2_filings`** | `r2_filings` (22 feats) | **+0.0551** `[+0.0389, +0.0749]` | **+0.1342** `[+0.1006, +0.1659]` | **0.9065** | 0.0173 | `+0.096`, `0.90` | **2/2** |
| `next_buyer` | 190,731 (88,263) | **GRADUATE `r2_filings`** | `r2_filings` (25 feats) | **+0.0157** `[+0.0044, +0.0344]` | **+0.0653** `[+0.0214, +0.1014]` | **0.7717** | 0.0147 | `-0.068`, `0.96` | **6/6** |
| `distress` (`company.distress@1`) | 143,427 (15,543) | **NO CANDIDATE** (calibration gate failed) | `r2_filings` (22 feats) | +0.0052 `[+0.0010, +0.0101]` | **+0.0160** `[+0.0084, +0.0233]` | 0.7397 | 0.0235 | `+0.803`, `1.31` | 4/5 |

**Three main findings:**
1. **Cross-filing SEC event cadence (`r2_filings`) graduates on BOTH active targets.** Adding uninterrupted pure-SEC 8-K/NT/contest counts + richer Form 4 / Form 144 / Item 408 context (`r2_filings`) cleared every pre-registered gate (`>= +0.015` over `r1_full`, Bonferroni `k = 23` CI > 0, required positive years, `ECE <= 0.02`, `|Cox intercept| <= 0.20`, and 1/company-day & leave-top-10-companies robustness): **+0.0551** over `r1_full` on `sale_follows_notice` (AUC `0.8967 → 0.9065`) and **+0.0157** over `r1_full` in **6 of 6 years** on `next_buyer` (AUC `0.7623 → 0.7717`).
2. **Purged Blocked K-Fold Ensemble (`K = 4`, per-block inner early stopping) completely eliminated the `sale_follows_notice` calibration drift.** Compared to `model_capacity@2`'s expanding-block OOF calibration (`Cox intercept +0.389`, `ECE 0.0197`), Purged Blocked K-Fold Ensemble dropped `sale_follows_notice` `r1_full` to `Cox intercept +0.106`, `ECE 0.0162`, and `r2_filings` to `Cox intercept +0.096`, `ECE 0.0173` — and **all 5 learner families** (`lgbm_free`, `xgb`, `catboost`, `periodic_resnet`, `blend`) passed `ECE <= 0.0171` and `|Cox intercept| <= 0.104` on `r2_all`.
3. **Why `r2_f13` hurt on walk-forward boundary years, and why `distress` failed calibration despite real discrimination:**
   * Raw original 13F (`f13_filing`/`f13_holding`) starts in **2020-01**. On `next_buyer` fold 2021 (`train <= 2020-10-31`) and `distress` fold 2022 (`train <= 2020-12-01`), only a small fraction of training rows have `has_f13 = 1` (all from COVID 2020) while ~85–90% of test rows have `has_f13 = 1`, inducing a covariate-shift drop (`next_buyer` 2021 `r2_all -0.0228`; `distress` 2022 `r2_all -0.0062`). Once 13F has multi-year history in training (`distress` 2023), `r2_all` jumped `+0.0310` over `r1_full` (`+0.0405` vs `base`). Until 13F spans the full training history (or is tested in a 2021+ regime study), `r2_filings` is strictly cleaner and more stable.
   * Pooling 8-K Items `1.03 + 3.01` (`company.distress@1`, 15,543 positives) unlocked strong statistical power: `r1_full` beat the accounting baseline in **5/5 years** (`+0.0109 [+0.0061, +0.0166]`) and `r2_filings` lifted further to **`+0.0160 [+0.0084, +0.0233]`** (5/5 vs base, 4/5 vs `r1_full`, `insider_sell_val_180d_log` #3 and `insider_buy_val_180d_log` #4 TreeSHAP). However, the 365-day label horizon enforces a 13-month purge gap across a 2× macro base-rate swing (`7.8%` in 2020 COVID moratorium → `15.5%` in 2022 rate-hike wave), pushing `Cox intercept` to `+0.77..+0.80` and `ECE` to `0.022–0.024`. `company.distress@1` therefore stays in research until macro base-rate calibration is addressed; it is **not** frozen yet.

## Independent Local Reproduction (`lightgbm 4.7.0` Windows CPU vs Colab `4.6.0` Linux)

Re-running the two graduating arms (`base`, `r1_full`, `r2_filings` with `lgbm_free`) locally on 20 CPU cores (198 s) reproduced both graduation decisions within `±0.0005`:

| Target (`r2_filings`, `lgbm_free`) | Colab (`lgbm 4.6.0`) vs `r1_full` | Local (`lgbm 4.7.0`) vs `r1_full` | Colab / Local ROC AUC | Colab / Local ECE | Colab / Local Cox int | Graduates |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `next_buyer` | `+0.0157 [+0.0044, +0.0344]` | `+0.0152 [+0.0035, +0.0371]` | `0.7717 / 0.7721` | `0.0147 / 0.0152` | `-0.068 / -0.069` | **YES / YES** |
| `sale_follows_notice` | `+0.0551 [+0.0389, +0.0749]` | `+0.0547 [+0.0387, +0.0747]` | `0.9065 / 0.9065` | `0.0173 / 0.0173` | `+0.096 / +0.096` | **YES / YES** |

---

## 1. `sale_follows_notice` (96,828 cases, 73,896 pos; folds 2024–2025; lockbox < `2026-01-01`)

### H1: Feature-group ablation (`lgbm_free`)

| Arm | Feats | Skill vs `r1_full` | Adjusted range (k=23) | Skill vs `base` | ROC AUC | ECE [95% CI] | Cox int | Cox slope | Yrs > r1 | Graduates |
| --- | ---: | ---: | --- | ---: | ---: | --- | ---: | ---: | ---: | --- |
| `base` | 5 | -0.0914 | `[-0.1294, -0.0547]` | +0.0000 | 0.8635 | 0.0288 `[0.021, 0.040]` | +0.135 | 0.95 | 0/2 vs base | no |
| `r1_full` | 13 | +0.0000 | `[+0.0000, +0.0000]` | +0.0838 | 0.8967 | 0.0162 `[0.011, 0.025]` | +0.106 | 0.89 | 2/2 vs base | no |
| `r2_fin` | 20 | +0.0119 | `[-0.0001, +0.0233]` | +0.0947 | 0.8979 | 0.0159 `[0.010, 0.024]` | +0.065 | 0.92 | 2/2 | no |
| `r2_filings` | 22 | **+0.0551** | **`[+0.0389, +0.0749]`** | **+0.1342** | **0.9065** | 0.0173 `[0.013, 0.025]` | +0.096 | 0.90 | **2/2** | **YES** |
| `r2_f13` | 18 | -0.0041 | `[-0.0149, +0.0073]` | +0.0800 | 0.8951 | 0.0173 `[0.012, 0.026]` | +0.065 | 0.91 | 1/2 | no |
| `r2_all` | 34 | +0.0473 | `[+0.0255, +0.0675]` | +0.1271 | 0.9040 | 0.0159 `[0.011, 0.025]` | +0.087 | 0.90 | **2/2** | **YES** |

* **Robustness (`r2_filings` vs `r1_full`):** unit-weighted `+0.0551`, 1/company-day `+0.0586`, leave-top-10-companies `+0.0565`. Per-year lift vs `r1_full`: 2024 `+0.0500`, 2025 `+0.0609`.
* **H2 Multi-family GPU benchmark (`r2_all` vs `r1_full`):** ALL 5 families graduated: `lgbm_free` `+0.0473 [+0.0255, +0.0675]`, `catboost` `+0.0471 [+0.0253, +0.0697]`, `blend` `+0.0455 [+0.0256, +0.0658]` (AUC `0.9048`), `xgb` `+0.0451 [+0.0259, +0.0701]` (`Cox int +0.017`), `periodic_resnet` `+0.0363 [+0.0147, +0.0591]` (`ECE 0.0111`).
* **Top TreeSHAP (`r2_all`, cross-year Spearman ρ = `0.881`):** `seller_form4_rows_365d_log` (25.6%), `seller_prior_logit` (14.6%), `plan_age_log` (9.1%), **`eight_k_90d_log` (6.4%)**, `is_officer` (6.0%), `seller_prior_notices_log` (6.0%), `is_director` (4.9%), **`item_502_leadership_180d` (4.2%)**, `log_pct_outstanding` (3.5%), `log_assets` (2.1%), **`item_202_earnings_30d` (2.0%)**.

---

## 2. `next_buyer` (190,731 cases, 88,263 pos; folds 2019–2024; lockbox < `2025-01-01`)

### H1: Feature-group ablation (`lgbm_free`)

| Arm | Feats | Skill vs `r1_full` | Adjusted range (k=23) | Skill vs `base` | ROC AUC | ECE [95% CI] | Cox int | Cox slope | Yrs > r1 | Graduates |
| --- | ---: | ---: | --- | ---: | ---: | --- | ---: | ---: | ---: | --- |
| `base` | 5 | -0.0531 | `[-0.0996, +0.0125]` | +0.0000 | 0.7230 | 0.0210 `[0.015, 0.044]` | -0.006 | 0.93 | 0/6 vs base | no |
| `r1_full` | 15 | +0.0000 | `[+0.0000, +0.0000]` | +0.0504 | 0.7623 | 0.0123 `[0.009, 0.038]` | -0.051 | 0.92 | 6/6 vs base | no |
| `r2_fin` | 22 | +0.0116 | `[-0.0060, +0.0412]` | +0.0614 | 0.7672 | 0.0107 `[0.009, 0.036]` | -0.029 | 0.95 | 5/6 | no |
| `r2_filings` | 25 | **+0.0157** | **`[+0.0044, +0.0344]`** | **+0.0653** | **0.7717** | 0.0147 `[0.011, 0.039]` | -0.068 | 0.96 | **6/6** | **YES** |
| `r2_f13` | 20 | -0.0060 | `[-0.0201, +0.0060]` | +0.0447 | 0.7586 | 0.0150 `[0.010, 0.041]` | -0.082 | 0.93 | 2/6 | no |
| `r2_all` | 37 | +0.0227 | `[-0.0012, +0.0629]` | +0.0720 | 0.7746 | 0.0155 `[0.011, 0.038]` | -0.057 | 0.98 | 5/6 | no |

* **Robustness (`r2_filings` vs `r1_full`):** unit-weighted `+0.0157`, 1/company-day `+0.0145`, leave-top-10-companies `+0.0123`, singleton-day `+0.0149`. Per-year lift vs `r1_full`: 2019 `+0.0059`, 2020 `+0.0171`, 2021 `+0.0045`, 2022 `+0.0336`, 2023 `+0.0165`, 2024 `+0.0126` (**6/6 positive**).
* **H2 Multi-family GPU benchmark (`r2_all` vs `r1_full`):** `lgbm_free` `+0.0227 [-0.0012, +0.0629]`, `xgb` `+0.0180 [-0.0098, +0.0723]`, `blend` `+0.0163 [-0.0039, +0.0424]`, `catboost` `+0.0139 [-0.0027, +0.0331]`, `periodic_resnet` `+0.0000 [-0.0212, +0.0443]` — all pulled slightly across zero by `r2_f13`'s 2021 regime-onset dip (`-0.0228`).
* **Top TreeSHAP (`r2_all`, cross-year Spearman ρ mean `0.878`, min `0.749`):** `prior_90d_other_buyers` (23.1%), `same_day_other_buyers` (13.1%), `net_insider_flow_180d` (11.4%), `prior_365d_other_buyers` (7.6%), **`item_202_earnings_30d` (7.4%, #5 overall!)**, `filing_delay_days` (3.8%), **`buyer_prior_buys_365d_log` (3.0%)**, `roa` (2.5%), `log1p_dollar_value` (2.4%).

---

## 3. `distress` (`company.distress@1`, 143,427 cases, 15,543 pos; folds 2019–2023; lockbox < `2024-01-01`)

### H1: Feature-group ablation (`lgbm_free`)

| Arm | Feats | Skill vs `r1_full` | Adjusted range (k=23) | Skill vs `base` | ROC AUC | ECE [95% CI] | Cox int | Cox slope | Yrs > r1 | Graduates |
| --- | ---: | ---: | --- | ---: | ---: | --- | ---: | ---: | ---: | --- |
| `base` | 10 | -0.0110 | `[-0.0162, -0.0054]` | +0.0000 | 0.7197 | 0.0231 `[0.015, 0.037]` | +0.790 | 1.29 | 0/5 vs base | no |
| `r1_full` | 16 | +0.0000 | `[+0.0000, +0.0000]` | **+0.0109** | 0.7336 | 0.0223 `[0.014, 0.034]` | +0.772 | 1.30 | 5/5 vs base | no |
| `r2_filings` | 22 | **+0.0052** | **`[+0.0010, +0.0101]`** | **+0.0160** | 0.7397 | 0.0235 `[0.014, 0.034]` | +0.803 | 1.31 | 4/5 | no |
| `r2_f13` | 21 | +0.0007 | `[-0.0064, +0.0096]` | +0.0116 | 0.7358 | 0.0223 `[0.014, 0.034]` | +0.771 | 1.28 | 1/5 | no |
| `r2_all` | 27 | +0.0059 | `[-0.0048, +0.0154]` | +0.0167 | 0.7412 | 0.0232 `[0.014, 0.036]` | +0.792 | 1.29 | 3/5 | no |

* **Per-year `distress` positive rate & calibration breakdown:** 2019 `10.1%` (`ECE 0.0157`), 2020 `7.8%` (`ECE 0.0199`), 2021 `11.9%` (`ECE 0.0181`), 2022 `15.5%` (`ECE 0.0547` — rate-hike wave vs 2016–2020 training cutoff), 2023 `12.4%` (`ECE 0.0329`, where `r2_all` jumped `+0.0310` over `r1_full` once 13F history was present in training).
* **Top TreeSHAP (`r2_all`, cross-year Spearman ρ mean `0.828`, min `0.709`):** `log_assets` (19.1%), `roa` (16.8%), **`insider_sell_val_180d_log` (8.4%, #3)**, **`insider_buy_val_180d_log` (7.4%, #4)**, `leverage` (5.2%), `prior_listing_notice_3y` (5.1%), **`eight_k_90d_log` (5.0%)**, `insider_sellers_180d` (4.7%).

## Next Step Enabled by Round 2

Freeze the two graduating pure-SEC `r2_filings` LightGBM models (`insider.next_buyer@2`, 25 pure-SEC features; `insider.sale_follows_notice@3`, 22 pure-SEC features) under **`model_method@3`** (Purged Blocked K-Fold Ensemble `K = 4`) as versioned, checksummed frozen tree artifacts scored by a small std-only Rust scorer in `oe-model` (with fixed-fixture Python/Rust parity tests), and start forward lockbox confirmation from `2026-11-01` via standalone `oe model-scorecard`. Keep `company.distress@1` in research until macro base-rate calibration is designed.
