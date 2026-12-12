# Evaluation of the research (updated 2026-12-12 after `@2` audit and Colab GPU run)

An honest audit of the project's research: the evidence studies (`studies/`, ADR 0015), the pre-registered models (`models/`, ADR 0016), and the Colab research program (`research/`). Each issue states its evidence, cost, status, and fix. Severity: **high** = can change a conclusion or breach a project rule, **medium** = weakens a conclusion, **low** = friction or polish.

## Verdict in one paragraph

The project's guardrails — pre-registration before code, single-look lockboxes enforced in Rust, point-in-time invariance tests, two-way (month × company) bootstrap intervals, and honest reporting of negative results — are unusually strong. However, our deeper audit of the initial 2026-12-12 playground (`research.model_capacity@1`) caught **three high-severity defects that the first evaluation missed**: (1) `insider.next_buyer@1` secretly joins Stooq's survivors-only `price_daily` table for `size_band_ord`, leaking future survival (67.7% zero in 2016 → 38.8% in 2024) and violating the pure-SEC / no-prices-off-machine rule; (2) `@1` compared flexible learners on `x_full` only against *logistic* baselines (and confounded Platt vs. isotonic calibration on `next_buyer`), rather than matching `Learner(x_full)` against `Learner(x_base)`; and (3) out-of-fold calibration blocks (`calibration_blocks`) had zero purge/embargo gap. All three are now **fixed in `research/oe_research`** and verified end-to-end in **`research.model_capacity@2`** on a Google Colab **NVIDIA L4 GPU** (0.85 compute units spent; 198.54 remaining). The upgraded study establishes cleanly — using 100% pure SEC filings and matched baselines — that ownership/notice features carry real nonlinear signal on `sale_follows_notice` (`+0.0827` matched skill) and `next_buyer` (`+0.0514` matched skill, stronger *without* `size_band_ord`), while exposing base-rate calibration drift (`Cox intercept +0.39 to +0.48`) on `sale_follows_notice` and confirming `bankruptcy` remains power-limited.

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

### 7. Calibration rule fragility and base-rate drift on `sale_follows_notice` — **DIAGNOSED in `@2`, OPEN for `@3` spec**
* `@2`'s bootstrap ECE CIs show that 10-bin ECE has a width of `±0.010` to `±0.015` (e.g., `lgbm_free` on `sale_follows_notice`: `0.0197 [0.017, 0.030]`), and Cox intercepts of `+0.39` to `+0.48` prove base-rate drift from 2023 → 2025 is the primary driver.
* **Fix.** In `model_method@3` / `sale_follows_notice@3`, pre-register a **recent-window recalibration** (e.g., recalibrating on the latest 12 months before the test/live window) and report bootstrap ECE CI + Cox slope/intercept alongside point ECE.

### 8. `bankruptcy` lacks power and has label gaps — **CONFIRMED in `@2`, OPEN**
* Even with 4 distinct nonlinear families + GPU `PeriodicResNet` + `blend` (AUC `0.8558`, `insider_sellers_180d` #3 TreeSHAP feature at 12.5% with cross-year Spearman ρ `0.937`), matched ownership value-add has wide CIs (`blend +0.0243 [-0.0034, +0.0560]`) on 1,003 positives.
* **Fix.** Pool broader SEC distress labels (Item 1.03 + Item 3.01 delisting notices + Form 15 following going-concern / NT-10K flags) in a new `company.distress@1` spec.

### 9. Narrow feature sets (≤ 16 features) — **OPEN (Next major unlock: Round 2)**
* The database already holds rich SEC tables untouched by any model: 13F institutional holder changes (`f13_position`), N-PORT mutual fund holdings (`nport_holding`), investor registry graph relationships (`investor_relationship` — co-reporters, joint filers, 13D/G groups, fund families), Form 144 seller history beyond the notice model, 13D/G activist filings, Item 408 plan adoptions/terminations, and 8-K/NT filing cadence.
* **Fix.** Round 2 (`research.feature_headroom@1`): export point-in-time cross-filing features (passing the `future_mutation_invariance_gate` in Postgres!) and run matched-learner ablation on Colab GPU.

### 10. Data coverage limits & untapped GPU opportunities — **OPEN (Round 3)**
* Structured 13D/G XML starts `2024-12-23` (pre-2025 `SC 13D` are raw text); 2,462 scanned House PTR PDFs remain unread (subject to M4); Form 144 and Item 408 start in 2023.
* **Fix.** Use the remaining **198.54 Colab compute units** (~72 hours of L4 GPU) where GPUs deliver unique breakthroughs: (a) transformer/LLM extraction over pre-2025 `SC 13D` text filings (unlocking 10+ years of activist targets), (b) sequence/transformer models over full per-company filing event timelines (Form 4 + Form 144 + 8-K + 13D/G + 13F), and (c) multi-target joint/transfer learning across related SEC event targets.

## Low severity (resolved in this pass)

* **Python CI job** — **DONE** (`.github/workflows/ci.yml` `research` job; 17 pytest tests including parity, purged OOF, sanitization gate, diagnostics, scorecard).
* **Exploration log** — **DONE** (`playground.walk_forward` logs every call, including `matched_skill`, to `data/research/explorations.tsv`).
* **Colab GPU pipeline & provenance** — **DONE** (`run.ps1` enforces preflight sanitization, supports `-DryRun` and `-Gpu L4|T4|G4|A100`, tracks compute-unit spend, always terminates sessions; `results.json` logs GPU, CUDA, library versions, spec SHA-256; `scorecard.html` provides instant visual auditing).

## What results still need to be produced (Prioritized Roadmap)

1. **Freeze pure-SEC tree models for forward confirmation (`models/`):**
   - `model_method@3`: purged OOF calibration + optional 12-month recent-window recalibration + Cox slope/intercept & bootstrap ECE CI diagnostics.
   - `insider.next_buyer@2` (pure SEC — `size_band_ord` removed, matched tree baseline, `lgbm_mono` or `blend`, TreeSHAP receipts, forward lockbox from `2026-11-01`).
   - `insider.sale_follows_notice@3` (`lgbm_free` + 12-month recalibration for base-rate drift, forward lockbox from `2026-11-01`).
   - Build the live scorecard (`oe model-scorecard`) so forward cases accumulate and are monitored automatically (`No live edge` rule).
2. **Round 2 — Cross-filing feature headroom (`research.feature_headroom@1`, Colab L4):**
   - Export point-in-time features joining Form 3/4/5 + 13F/N-PORT institutional flow + `investor_relationship` graph centrality/co-buying network + Item 408 + Form 144 + 8-K/NT cadence (with Postgres invariance-gate test).
   - Measure matched-arm lift over the Round 1 pure-SEC winners across `next_buyer`, `sale_follows_notice`, and pooled `company.distress@1`.
3. **Round 3 — Unique GPU-native SEC research (Colab L4/A100, 198.54 units available):**
   - **Pre-2025 `SC 13D` text extraction** (GPU LLM/NER over SEC text filings) → unlocks 2015–2026 activist targets (`activist.passive_to_active`, `activist.proxy_contest_follows_13d`).
   - **Event-sequence Transformer** over full chronological company filing streams (Form 4 / 144 / 8-K / 13D / 13F tokens with time-delta embeddings) benchmarked against the tabular GBDT winners on identical purged walk-forward folds.
4. **Maintainer decisions blocking Track 2 & House OCR:**
   - **ADR 0003 + delisting-aware price source** (required before any Track 2 return study can ever graduate from `survivors only`).
   - **M4 / `company.bankruptcy@1` lockbox decision** (keep closed and retire in favor of pooled `company.distress@1`, or open once).
