# Research study `research.feature_headroom@1`

**Kind:** Round 2 point-in-time cross-filing feature headroom & pooled distress study on walk-forward data (ADR 0016 §4–5; `docs/plans/research-program.md` Round 2) · **Method:** Purged Blocked K-Fold Ensemble calibration (`K = 4`, bidirectional purge + per-block inner early stopping) · **Written:** 2026-12-12, committed before any Round 2 feature-extractor code or run.

## Question

Holding the Round 1 pure-SEC feature sets (`r1_full`: 15 features for `next_buyer`, 13 for `sale_follows_notice`, 16 for `distress`) strictly as benchmarks under the exact same folds, learner families, and purged calibration:

1. **Cross-filing headroom:** Do additional **100% pure-SEC, point-in-time** features already stored in the ledger — XBRL financials (`financial_fact`), 8-K/NT filing cadence & events (`issuer_filing_item`), proxy contests (`contest_filing`), raw append-only 13F institutional holder counts/flows (`f13_filing` + `f13_holding`, `NOT is_amendment`, `filed_on <= t`), richer Form 4 issuer/buyer history, and (for `sale_follows_notice`) Form 144 / Item 408 company context — add **>= +0.015** matched log-loss skill over the Round 1 benchmark?
2. **Pooled pure-SEC distress (`company.distress@1`):** Does pooling 8-K Item `1.03` (bankruptcy) + 8-K Item `3.01` (exchange delisting/non-compliance notice) unlock the statistical power (~10× more positive companies per year) that `company.bankruptcy@1` lacked, and do ownership + 13F + 8-K features beat the accounting baseline on fresh distress onset?
3. **Calibration fix:** Does **Purged Blocked K-Fold Ensemble calibration (`K = 4`, per-block inner early stopping)** eliminate the OOF round-count mismatch and logit-scale overconfidence diagnosed in `research.model_capacity@2`?

## Live Table Coverage & Point-in-Time Guarantees (Verified Before Spec)

Measured directly on the live PostgreSQL ledger (2026-12-12) strictly on pre-lockbox years:

| Raw table (append-only / earliest-filed) | Loaded span | Used on | Excluded derived table (never read) |
| --- | --- | --- | --- |
| `financial_fact` (earliest `filed <= t`) | `2009-04-15 .. 2026-12-04` (86–90% of Form 4 issuers every year 2016–2024) | All 3 targets | `price_daily`, `issuer_price_series`, `issuer_shares` |
| `issuer_filing_item` (`known_on <= t`) | `2012-01-03 .. 2026-12-07` (2.48M rows) | All 3 targets | — |
| `contest_filing` (`accepted_at <= t`) | `2006-02-27 .. 2026-12-04` (10.1k rows) | All 3 targets | — |
| `f13_filing` + `f13_holding` (`NOT is_amendment AND filed_on <= t`) | `2020-01-02 .. 2026-08-31` (250k filings, 4.5M–7.4M linked rows/yr, 6.3k–7.5k issuers/yr) | All 3 targets (`has_f13` flag for pre-2020) | `f13_position` (rebuilt as amended), `f13_manager` |
| `filing` + `insider_transaction` (as first reported, `accepted_at <= t`) | `2015-01-02 .. 2026-12-04` | All 3 targets | `investor_relationship` (all-time aggregate) |
| `form144_notice`, `trading_arrangement` (`accepted_at <= t`) | `2023-01-04+` / `2023-10-04+` | `sale_follows_notice` only (100% coverage in 2024–2025) | — |
| `nport_filing`, `schedule13_filing` | `2024-10+` | **Excluded from Round 2** (< 2 walk-forward years) | `nport_current` |

**Hard invariants (tested before export):**
* Zero price-derived features, zero Stooq tables, zero House PTR tables.
* Zero lockbox cases exported:
  * `next_buyer`: `known_on < 2025-01-01` (walk-forward `2019–2024`, 6 folds; horizon 30d, embargo 30d).
  * `sale_follows_notice`: `known_on < 2026-01-01` (walk-forward `2024–2025`, 2 folds; horizon 30d, embargo 30d).
  * `distress`: `known_on < 2024-01-01` (walk-forward `2019–2023`, 5 folds; horizon 365d, embargo 30d). Preserves the unopened `2024-01-01..2025-09-30` lockbox window completely untouched.
* Every Round 2 extractor MUST pass a full-ledger **`up_to = None` multi-table mutation-invariance test** in PostgreSQL (`crates/oe-store/tests/postgres.rs`) verifying bit-for-bit invariance of all `<= T` features under future `13F-HR/A` amendments, future `financial_fact` rows, future 8-K/NT items, future proxy contests, future Form 144/Item 408 filings, future Form 4/A + Form 4 buys, and Tier-R `known_on = NULL` links.

## Targets, Feature Groups, and Matched Arms

### 1. `next_buyer` (6 folds: 2019–2024)
* `base` (5): pure-SEC Round 1 baseline (`prior_90d_other_buyers`, `same_day_other_buyers`, `prior_365d_other_buyers`, `month_sin`, `month_cos`).
* `r1_full` (15, **benchmark**): pure-SEC Round 1 full set (`size_band_ord` excluded).
* `r2_fin` (+7 = 22): `r1_full` + XBRL `financial_fact` (`log_assets`, `leverage`, `roa`, `cash_to_assets`, `negative_equity`, `net_loss`, `has_financials`).
* `r2_filings` (+10 = 25): `r1_full` + 8-K/NT/contest (`eight_k_90d_log`, `item_202_earnings_30d`, `item_502_leadership_180d`, `item_101_203_302_180d_log`, `late_notices_365d_log`, `proxy_contest_365d`) + richer Form 4 history (`issuer_unique_insiders_365d_log`, `issuer_sells_90d_log`, `buyer_prior_buys_365d_log`, `buyer_prior_sells_365d_log`).
* `r2_f13` (+5 = 20): `r1_full` + raw original 13F (`f13_holders_log`, `f13_holders_change`, `f13_value_log`, `f13_net_share_change`, `has_f13`).
* `r2_all` (+22 = 37): `r1_full` + all 3 Round 2 feature groups.

### 2. `sale_follows_notice` (2 folds: 2024–2025)
* `base` (5): pure-SEC Round 1 seller-history baseline.
* `r1_full` (13, **benchmark**): pure-SEC Round 1 full set.
* `r2_fin` (+7 = 20): `r1_full` + the 7 XBRL `financial_fact` features.
* `r2_filings` (+9 = 22): `r1_full` + the 6 8-K/NT/contest features + 3 notice-ecosystem features (`issuer_form144_90d_log`, `item408_adopted_365d`, `item408_terminated_365d`).
* `r2_f13` (+5 = 18): `r1_full` + the 5 raw original 13F features.
* `r2_all` (+21 = 34): `r1_full` + all 3 Round 2 feature groups.

### 3. `distress` (`company.distress@1`, 5 folds: 2019–2023)
* **Cases:** calendar quarter ends `2016-03-31 .. 2023-12-31` for issuers with a Form 3/4/5 in `(t - 365, t]` and an `Assets > 0` balance sheet in `[t - 550, t]`; excludes issuers with Item `1.03` in `[t - 1095, t]`, Item `3.01` in `(t - 365, t]`, or Form 15 in `(t - 365, t]`.
* **Target:** `y = 1` iff issuer reports 8-K Item `1.03` OR 8-K Item `3.01` in `(t, t + 365]`.
* `base` (10): pure-SEC accounting & filing-behaviour baseline (`log_assets`, `leverage`, `roa`, `cash_to_assets`, `negative_equity`, `net_loss`, `staleness`, `late_filing_notices`, `prior_listing_notice_3y`, `missing_financials`).
* `r1_full` (16, **benchmark**): `base` + the 6 Round 1 ownership features (`insider_sellers_180d`, `insider_buyers_180d`, `insider_filings_365d`, `insider_activity_change`, `new_insiders_180d`, `proxy_contest_365d`).
* `r2_filings` (+6 = 22): `r1_full` + richer 8-K & Form 4 dollar/role flow (`eight_k_90d_log`, `item_502_leadership_180d`, `item_203_302_180d_log`, `insider_buy_val_180d_log`, `insider_sell_val_180d_log`, `ceo_cfo_sells_180d`).
* `r2_f13` (+5 = 21): `r1_full` + the 5 raw original 13F features.
* `r2_all` (+11 = 27): `r1_full` + both Round 2 feature groups.

## Calibration & Learners (k = 23 Primary Comparisons)

* **Purged Blocked K-Fold Ensemble Calibration (`K = 4`):**
  1. Inside each fold's training slice `tr`, select hyperparameters once on the outer purged `inner_split(ktr, gap_days)`.
  2. Partition `tr` into `K = 4` equal chronological blocks `[lo, hi)`. For each block `k`, train on `tr_k = {i in tr : ktr[i] <= ktr[lo] - (gap_days + 1) OR ktr[i] >= ktr[hi - 1] + (gap_days + 1)}` (strict bidirectional purge + embargo). Early-stop each fold model `k` on its **own** purged inner validation split (`share = 0.20` of `tr_k`), refit on `tr_k` for those rounds, score OOF block `[lo, hi)`, and predict raw test logits.
  3. Fit the isotonic calibrator (`model_method@2` PAVA + minimum block size `max(50, n // 100)`) on all valid OOF logits across the `K` blocks; at test time, apply the calibrator to the **mean raw logit** of the `K` fold models. This matches OOF and test logit scale and eliminates block-size round mismatch.
* **Learners & Primary Comparisons (`k = 23` total, Bonferroni `alpha = 0.05 / 23`):**
  * **H1 (Feature-group ablation with `lgbm_free`, each `r2_*` arm vs. `r1_full` benchmark):** 4 arms (`next_buyer`) + 4 arms (`sale_follows_notice`) + 3 arms (`distress`) = **11** comparisons.
  * **H2 (Multi-family GPU benchmark on `r2_all` vs. `r1_full` benchmark):** `xgb` (CUDA), `catboost` (GPU), `periodic_resnet` (PyTorch GPU), and purged-OOF-standardized `blend` across all 3 targets = **12** comparisons.
  * Secondary (reported for every arm × learner): matched skill vs. `base`, ROC AUC, 10-bin ECE + two-way bootstrap 95% CI, Cox calibration intercept & slope, Murphy Brier decomposition, 1/company-day & leave-top-10-companies robustness, and cross-year TreeSHAP stability (`lgbm_free`).

## Adoption & Stopping Rules

A Round 2 arm (`r2_*` or `r2_all`) **graduates over the Round 1 benchmark (`r1_full`)** for a target iff:
1. `LL_skill(r2 vs r1_full) >= +0.015` with Bonferroni-adjusted (`k = 23`) two-way bootstrap CI lower bound strictly `> 0`;
2. Positive `LL_skill(r2 vs r1_full)` in at least the target's required walk-forward years (`5/6` for `next_buyer`, `2/2` for `sale_follows_notice`, `4/5` for `distress`);
3. Pooled walk-forward `ECE <= 0.02` AND `|Cox intercept| <= 0.20`;
4. Matched skill vs. `base` is positive with adjusted CI `> 0`, surviving 1/company-day weighting and leave-top-10-companies-out.

**Stopping rule:** On any target where `r2_all` fails to clear `+0.015` over `r1_full`, stop adding tabular features for that target and freeze the simpler pure-SEC `r1_full` benchmark (with Purged Blocked K-Fold calibration) for forward confirmation. Never tune on any lockbox window (`2025+` `next_buyer`, `2026+` `sale_follows_notice`, `2024+` `distress`/`bankruptcy`).

## Expected before running

1. **`next_buyer`:** Moderate lift (`+0.015` to `+0.035` over `r1_full`) from `r2_filings` (post-earnings Form 8-K Item `2.02` window openings + buyer's own prior buy/sell history + issuer roster breadth) and `r2_fin` (pure-SEC `log_assets` replacing dropped `size_band_ord` cleanly without survivorship shift); `r2_f13` smaller because quarterly 13F lags 45 days.
2. **`sale_follows_notice`:** Small-to-moderate lift (`+0.005` to `+0.020`) from `issuer_form144_90d_log` and `r2_fin`, with `ECE <= 0.018` and `|Cox intercept| <= 0.15` under Purged Blocked K-Fold calibration.
3. **`distress` (`company.distress@1`):** With ~10× more positive companies than `bankruptcy@1`, ownership + 8-K + 13F features (`r2_all`) have real power to clear zero over the accounting baseline (`+0.02` to `+0.05` matched skill), especially from `insider_sellers_180d`, `item_502_leadership_180d`, `item_203_302_180d_log`, and declining 13F holder counts (`f13_holders_change`).

Reported in full regardless of outcome.
