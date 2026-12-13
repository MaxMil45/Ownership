# Evaluation of the research (updated 2026-12-12 after Round 2 `research.feature_headroom@1` on Colab L4)

An honest audit of the project's research: the evidence studies (`studies/`, ADR 0015), the pre-registered models (`models/`, ADR 0016), and the Colab research program (`research/`). Each issue states its evidence, cost, status, and fix. Severity: **high** = can change a conclusion or breach a project rule, **medium** = weakens a conclusion, **low** = friction or polish.

## Verdict in one paragraph

The project's guardrails — pre-registration before code, single-look lockboxes enforced in Rust, point-in-time invariance tests, two-way (month × company) bootstrap intervals, and honest reporting of negative results — are unusually strong. On branch `feat/research-rigor-v2`, we fixed every high-severity audit defect from `@1` (stripped Stooq `size_band_ord`, matched baseline vs. full arms, purged OOF calibration, fixed Tier-R `known_on = NULL` retroactive entity-link leak, fixed live-scorecard calibrated baseline & rolling-12m decay check, hardened `up_to = None` multi-table PostgreSQL invariance tests), and ran two complete pre-registered studies on Google Colab **NVIDIA L4 GPU**: **`research.model_capacity@2`** (`0.85` units) and **`research.feature_headroom@1`** (`2.22` units; `196.32` remaining). Round 2 solved the `sale_follows_notice` calibration drift via **Purged Blocked K-Fold Ensemble (`K = 4`, per-block inner early stopping)** (`Cox intercept +0.389 → +0.096`, `ECE 0.0173`) and **graduated pure-SEC `r2_filings` on both active targets** (`sale_follows_notice` **`+0.0551`** over `r1_full` / `+0.1342` vs `base`, AUC `0.9065`, 2/2 yrs; `next_buyer` **`+0.0157`** over `r1_full` / `+0.0653` vs `base`, AUC `0.7717`, 6/6 yrs — both independently reproduced locally within `±0.0005`). Pooling 8-K Items `1.03 + 3.01` (`company.distress@1`, 15,543 pos) unlocked real ownership discrimination (`+0.0160 [+0.0084, +0.0233]` vs accounting baseline, 5/5 yrs) but failed calibration (`ECE 0.0235`, `Cox int +0.803`) due to the 2020→2022 macro base-rate shift across the 13-month purge gap. The primary remaining bottleneck is freezing `model_method@3` + `insider.next_buyer@2` / `insider.sale_follows_notice@3` (checksummed frozen tree artifact + std-only Rust scorer) to begin forward lockbox confirmation from `2026-11-01`.

| Area | Grade (before → now) | Why |
| --- | --- | --- |
| Point-in-time honesty & privacy gates | A- → **A** | Caught & stripped Stooq `size_band_ord` from Colab uploads (`oe_research sanitize` + `modelexport` `price_derived` flag); added purged & embargoed OOF calibration (`purged_calibration_blocks`). Rust `oe-model` OOF calibration still uses unpurged blocks for `@1`/`@2` backward compatibility. |
| Pre-registration & multiple comparisons | A- → **A** | `@2` spec committed first on branch `feat/research-rigor-v2` (`a3c3235`); eliminated duplicate `lgbm_mono` comparisons (`k = 19` exact matched comparisons); honest expectations written pre-run. |
| Statistical rigor & modelling ambition | C → **A-** | Matched-learner baselines (`Learner(full)` vs `Learner(base)`), Platt-vs-isotonic decomposition (`logit_iso`), 4 genuinely distinct model families on Colab L4 GPU (`LightGBM`, `XGBoost`, `CatBoost`, PyTorch `PeriodicResNet`), purged-OOF `blend`, Cox slope/intercept, Murphy Brier decomposition, bootstrap ECE CIs, cluster/top-10 concentration checks, and cross-year TreeSHAP stability. Still limited to ≤ 16 features until Round 2. |
| Confirmation pipeline | C+ → **C+** | Still the main bottleneck: `next_buyer` and `sale_follows_notice` lockboxes are spent; forward lockboxes from `2026-11-01` are not yet frozen in Rust, and the live scorecard is not yet built. |
| Price-based research (studies, Track 2) | D+ → **D+** | Unchanged: Stooq is survivors-only, ADR 0003 licence is undecided; no price finding is possible until a delisting-aware source is adopted. |
| Reproducibility & CI | B → **A-** | Python CI job (`research`) active with 17 tests (parity, golden isotonic, purged OOF, sanitization gate, diagnostics, scorecard); full hardware/version/SHA provenance logged in `results.json`. Cross-machine GPU/GBDT late-digit variance remains expected. |
| Uniqueness & usefulness of questions | C+ → **B** | Ownership-specific diagnostics (TreeSHAP receipts with cross-year Spearman stability, singleton/company-day/top-10 robustness, Cox drift audit) and Periodic-Embedding neural networks make the research framework distinctive. Targets are still narrow until Round 2 (rich cross-filing features) and Round 3 (new SEC targets + pre-2025 `SC 13D` text). |

## High severity

### 1. Hidden Stooq survivorship leakage & data-policy breach in `insider.next_buyer@1` — **FIXED in `research/`, OPEN in Rust `@1`**
* **Evidence.** `crates/oe-store/src/models.rs` (lines 761–786) computes `size_band_ord` (`b3`/`f3`) by joining Stooq's survivors-only `issuer_price_series` and `price_daily` tables, despite `models/specs/insider.next_buyer.v1.md` stating "no price dependency and zero price-source survivorship bias". In the export, 50.6% of rows have `size_band_ord = 0`, falling monotonically from **67.7% in 2016 → 50.7% in 2019 → 38.8% in 2024** (delisted companies drop out of Stooq). Worse, `oe model-export` exported it and the initial Colab smoke test uploaded it.
* **Cost.** Violated the pure-SEC rule and actually *hurt* tree generalization via non-stationary missingness drift. Dropping `size_band_ord` *increased* `LGBM(full)` matched skill from `+0.0448` to `+0.0514` (`blend` vs `p_full_ref` `+0.0936`, AUC `0.7637`).
* **Fix.** `oe model-export` now tags `price_derived: true` in `meta.json` and warns; `oe_research sanitize` and `research/colab/run.ps1` automatically strip all `price_derived` columns and verify preflight before any upload (`research.model_capacity@2` ran 100% pure SEC). Any future `insider.next_buyer@2` in Rust must remove `size_band_ord` (or replace it with a pure-SEC size proxy from `companyfacts` `Assets` / `shares_outstanding_fact`).

### 2. Unmatched baseline arm & Platt-vs-Isotonic confound in `@1` — **FIXED in `@2`**
* **Evidence.** `research.model_capacity@1` compared `Tree(x_full)` only against `Logistic(x_full)` and `Logistic(x_base)`, and applied isotonic calibration (`model_method@2`) to Python learners while `insider.next_buyer@1`'s reference arm used Platt scaling (`model_method@1`, ECE `0.0310`).
* **Cost.** Overstated ownership value-add on `next_buyer` (`+0.091` headline vs. true matched-learner ownership value-add of `+0.0514`, with `+0.0607` coming from nonlinear baseline persistence and `+0.0120` from Platt → isotonic calibration) and hid that `sale_follows_notice` actually has the *stronger* matched ownership/notice signal (`+0.0827`).
* **Fix.** Done in `research.model_capacity@2`: every learner is fitted on both `x_base` and `x_full`, `logit_iso` isolates calibration from nonlinearity, and `playground.walk_forward` now supports `matched_base=True`.

### 3. Unpurged out-of-fold calibration blocks — **FIXED in `research/`, OPEN in Rust `model_method@3`**
* **Evidence.** Both `oe-model` (`walkforward.rs`) and `@1` (`calibration_blocks`) trained OOF calibration sub-models on `xtr[:cut]` and scored `xtr[cut:end]` with zero purge or embargo gap. For `next_buyer` and `sale_follows_notice`, `cut - 1` and `cut` can be the same company on the same day; for `bankruptcy` (365-day horizon), adjacent quarters overlap by 270 days.
* **Cost.** Optimistic OOF calibration scores masked calibration drift on `sale_follows_notice` in `@1` (ECE looked `0.013–0.018`). Under purged OOF calibration in `@2`, Cox diagnostics immediately exposed the real base-rate drift (`Cox intercept +0.39 to +0.48`, ECE `0.025–0.030` on `xgb`/`catboost`/`periodic_resnet`/`blend`) — explaining why `sale_follows_notice@2` failed its 2026 lockbox on ECE (`0.0212 > 0.02`).
* **Fix.** `purged_calibration_blocks(known_on, gap_days)` is now the default in `capacity_v2.py` and `playground.py`. Adopt it in Rust as `model_method@3` when freezing the next model versions.

### 4. Walk-forward years have been reused; confirmation is blocked on time — **OPEN**
* **Evidence.** 2019–2024 (`next_buyer`) and 2024–2025 (`sale_follows_notice`) have now been evaluated across `@1`, `@2`, and exploratory diagnostics. Both prior lockboxes are spent, so fresh confirmation requires cases from `2026-11-01` onward (30-day label windows + SEC daily indexes after `2026-12-04`).
* **Cost.** Walk-forward estimates remain nominations, not findings; no model can reach `Pass` until mid-2027 unless forward versions are frozen promptly.
* **Fix.** Freeze `insider.next_buyer@2` and `insider.sale_follows_notice@3` specs now so their forward lockbox accumulates immediately, build the live scorecard, and consider a pre-registered sequential alpha-spending look schedule before seeing any forward data.

### 5. Price-based research cannot produce a finding by design — **OPEN (Maintainer ADR 0003 / M4)**
* **Evidence.** Stooq is survivors-only (707/6,065 series fail price checks, 1,262 unchecked); ADR 0003 licence is open; 8 studies produced zero findings surviving company resampling.
* **Cost.** Track 2 ("what happened to the stock after…") cannot produce a valid finding.
* **Fix.** Maintainer decision on ADR 0003 and a delisting-aware price source (licensed CRSP/Tiingo/Polygon-delisted, or a verified Form 25/15 + last-trade reconstruction).

## Medium severity

### 6. Spec & learner flaws in `@1` — **FIXED in `@2`**
* Eliminated redundant `lgbm_mono` runs on unconstrained targets (`k = 19` non-redundant comparisons).
* Fixed `blend` standardization to use strictly **out-of-fold (`oof_raw`)** mean/std instead of in-sample `train_raw`.
* Replaced weak scikit-learn `partial_fit` MLP with PyTorch GPU **`PeriodicResNet`** (Gorishniy et al., NeurIPS 2022) — AUC jumped `0.7196 → 0.7513` on `next_buyer` and reached `0.8945` on `sale_follows_notice` (matching GBDTs on ranking).
* Added **CatBoost** (oblivious trees) and **XGBoost** (depth-wise `hist` GPU) for genuine architectural diversity.

### 7. Calibration rule fragility and base-rate drift on `sale_follows_notice` — **FIXED in Round 2 (`Purged Blocked K-Fold Ensemble K = 4`)**
* Replacing expanding-block OOF calibration with **Purged Blocked K-Fold Ensemble (`K = 4`, bidirectional purge + per-block inner early stopping, mean test logit)** eliminated the OOF/test logit-scale mismatch on `sale_follows_notice`: `Cox intercept` dropped from `+0.389` to **`+0.096`** (`r2_filings`, `ECE 0.0173`, `Cox slope 0.90`), and all 5 learner families cleared `ECE <= 0.0171` and `|Cox intercept| <= 0.104`. Adopt this exact scheme as `model_method@3`.

### 8. `bankruptcy` lacks power; pooled `distress` unlocks power but hits macro base-rate shift — **TESTED in Round 2, OPEN**
* Pooling 8-K Items `1.03 + 3.01` (`company.distress@1`, 143,427 cases, 15,543 pos) gave ~14× more positives and proved real ownership + 8-K discrimination (`r2_filings +0.0160 [+0.0084, +0.0233]` vs accounting baseline, 5/5 years, `insider_sell_val_180d_log` #3 and `insider_buy_val_180d_log` #4 TreeSHAP). However, the 365-day horizon creates a 13-month purge gap across a 2× macro base-rate swing (`7.8%` in 2020 → `15.5%` in 2022), pushing `ECE` to `0.0235` and `Cox intercept` to `+0.803`. Keep `company.distress@1` in research (and keep `company.bankruptcy@1`'s lockbox unopened) until macro base-rate calibration is designed.

### 9. Narrow feature sets (≤ 16 features) — **SOLVED in Round 2 (`research.feature_headroom@1`)**
* Pure-SEC cross-filing extractor (`crates/oe-store/src/model_features.rs`, `oe model-export --round2`, 41/41 Postgres tests incl. multi-table `up_to = None` invariance) tested `r2_fin` (XBRL `financial_fact`), `r2_filings` (8-K/NT/contest + richer Form 4 / Form 144 / Item 408), and `r2_f13` (raw original 13F).
* **`r2_filings` graduated on BOTH targets:** `sale_follows_notice` **`+0.0551 [+0.0389, +0.0749]`** over `r1_full` (2/2 yrs, AUC `0.9065`, all 5 learner families graduated on `r2_all`) and `next_buyer` **`+0.0157 [+0.0044, +0.0344]`** over `r1_full` (6/6 yrs, AUC `0.7717`, `item_202_earnings_30d` #5 TreeSHAP at 7.4%).
* Raw original 13F (`r2_f13`, starts 2020-01) caused a covariate-shift dip on pre-2020→2021/2022 boundary folds (`next_buyer` 2021 `-0.0228`; `distress` 2022 `-0.0062`) before lifting strongly in 2023 (`distress` `+0.0310`). Do not bundle 13F into models trained from 2015/2016; freeze the cleaner `r2_filings` specs.

### 10. Data coverage limits & untapped GPU opportunities — **OPEN (Round 3)**
* Structured 13D/G XML starts `2024-12-23` (pre-2025 `SC 13D` are raw text); 2,462 scanned House PTR PDFs remain unread (subject to M4); Form 144 and Item 408 start in 2023.
* **Fix.** Use the remaining **198.54 Colab compute units** (~72 hours of L4 GPU) where GPUs deliver unique breakthroughs: (a) transformer/LLM extraction over pre-2025 `SC 13D` text filings (unlocking 10+ years of activist targets), (b) sequence/transformer models over full per-company filing event timelines (Form 4 + Form 144 + 8-K + 13D/G + 13F), and (c) multi-target joint/transfer learning across related SEC event targets.

## Low severity (resolved in this pass)

* **Python CI job** — **DONE** (`.github/workflows/ci.yml` `research` job; 17 pytest tests including parity, purged OOF, sanitization gate, diagnostics, scorecard).
* **Exploration log** — **DONE** (`playground.walk_forward` logs every call, including `matched_skill`, to `data/research/explorations.tsv`).
* **Colab GPU pipeline & provenance** — **DONE** (`run.ps1` enforces preflight sanitization, supports `-DryRun` and `-Gpu L4|T4|G4|A100`, tracks compute-unit spend, always terminates sessions; `results.json` logs GPU, CUDA, library versions, spec SHA-256; `scorecard.html` provides instant visual auditing).

## What results still need to be produced (Prioritized Roadmap)

1. **Forward confirmation v2 — REGISTERED (2026-12-13, `model_method@4`, ADR 0016 addendum 5):** the v1 check below was invalid (window before the freeze, no prediction log, no completeness lag, early-open route) and is retired without a look. `insider.next_buyer@3` and `insider.sale_follows_notice@4` (same features) were frozen and registered 2026-12-13 for `2027-01-01..2027-12-31`; predictions are logged once in an append-only hash-chained table; the window opens once when the ledger reaches `2028-02-13`.
   *Superseded v1 (2026-12-12):*
   - Versioned, checksummed `oe.tree_ensemble.v1` schema + std-only Rust scorer in `oe-model` (`crates/oe-model/src/tree.rs`) verified to `< 1e-12` on fixed Python/Rust score fixtures (numeric, `NaN`, `Zero`, `None`, categorical, isotonic calibration) and a separate exact TreeSHAP parity fixture (`crates/oe-model/tests/tree_parity.rs`).
   - Pre-registered `models/method.v3.md`, `models/specs/insider.next_buyer.v2.md` (25 pure-SEC `r2_filings` features), and `models/specs/insider.sale_follows_notice.v3.md` (22 pure-SEC `r2_filings` features); both frozen locally (`trained_through=2026-09-01`) and verified live via zero-peeking `oe model-scorecard` (`next_buyer@2`: 2,659 cases; `sale_follows_notice@3`: 3,987 cases as of `2026-12-04`; early-open guard blocks accidental peeking before `2027-11-30`).
2. **Round 3 — Staged GPU-native SEC research (Colab L4/A100, `196.32` units remaining):**
   - Stage 3a history `@2` — **DONE 2026-12-13, accepted** (`research/results/sc13d_history.v2.md`): R2 rules, blind audit 60 passed, 12,874 filings loaded (12,824 ok).
   - Stage 3a — **DONE 2026-12-13** (`research.sc13d_text@1`, `research/results/sc13d_text.v1.md`): std-only rules extractor E1 passed every gate on the 50-filing test gold (largest percent, event date, fires, Item 4 group all 50/50, Wilson lower bound 0.929); E2 (Colab LLM) not needed. Caveats: the AI assistant wrote both gold and extractor (upper bound), `fires` trivially met (no test filing under 5%), maintainer spot-check of >= 15 gold rows ran after, not before, scoring. The text history step `research.sc13d_history@1` then failed its blind 30-filing audit on Item 4 group (27/30 < 28; `research/results/sc13d_history.v1.md`), confirming the pilot's score was optimistic; no history table may be used until an `@2` passes a fresh audit.
   - Stage 3b — **DONE 2026-12-13** (`research.sequence_transformer@1`, `research/results/sequence_transformer.v1.md`): no sequence arm graduated. `seq_only` -0.074 (next_buyer) and -0.280 (sale_follows_notice) vs the frozen `r2_filings` LightGBM; `seq_plus_tab` -0.009 and -0.023, intervals include zero. `sale_follows_notice` benchmark did not reproduce on one fold (reported, not valid under the spec). Sequence models stop; the LightGBM stays frozen.
3. **Maintainer decisions blocking Track 2 & House OCR:**
   - **ADR 0003 + delisting-aware price source** (required before any Track 2 return study can graduate from `survivors only`); keep `company.bankruptcy@1`'s lockbox unopened.
   - **M4 / `company.bankruptcy@1` lockbox decision** (keep closed and retire in favor of pooled `company.distress@1`, or open once).
