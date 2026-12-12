# Model `insider.sale_follows_notice@3`

**Track:** 1b (Event-to-event, 100% pure SEC filings) · **Method:** `model_method@3` (`models/method.v3.md`) · **Status:** Pre-registered · **Written:** 2026-12-12, before any artifact freeze or forward lockbox run of this version

## What changed from `@2`

1. **Matched Purged Blocked K-Fold LightGBM (`model_method@3`).** `@2` (`models/specs/insider.sale_follows_notice.v2.md`) used unpurged isotonic logistic regression and finished `not_shown` on its `2026-01-01..2026-10-31` lockbox (`LL_skill +0.073`, `ECE 0.0212 > 0.02`; window spent). `@3` uses `K = 4` bidirectionally purged LightGBM ensembles with per-block inner early stopping on BOTH matched arms (`oe.tree_ensemble.v1` frozen artifact, std-only Rust scorer), which cut walk-forward `Cox intercept` from `+0.389` to `+0.096` (`ECE 0.0173`).
2. **Graduated `r2_filings` pure-SEC cross-filing features (+9 features, 22 total).** Selected by pre-registered Round 2 study `research.feature_headroom@1` (`research/results/feature_headroom.v1.md`, `+0.0551 [+0.0389, +0.0749]` over `r1_full`, `+0.1342` vs `base`, ROC AUC `0.9065`, `2/2` years, `ECE 0.0173`, `Cox (+0.096, 0.90)`, independently reproduced locally within `±0.0005`; all 5 learner families graduated on `r2_all`). Raw 13F (`r2_f13`) and XBRL (`r2_fin`) did not graduate and are excluded.
3. **Fresh forward single-look lockbox (`2026-11-01` through `2027-10-31`).** `@3`'s frozen artifact trains strictly on `known_on <= 2026-09-01` (enforcing the 30-day horizon + 30-day embargo gap before `2026-11-01`).

## Population & Target

Identical to `insider.sale_follows_notice@1/@2`:
* Original Form 144 notices (`form_type = '144'`, `144/A` excluded), zero price tables.
* Seller identity: `filing.filer_cik` of the notice; `known_on` = US Eastern acceptance date.
* Primary target (`k = 1`): `y = 1` iff a non-derivative Form 4 open-market sale (`code = 'S'`, `acquired_disposed = 'D'`) by the seller at the issuer with `transaction_date >= known_on` is first reported in `[known_on, known_on + 30]`. Deregistered issuers stay `y = 0`.

## Baseline arm (`base_arm`, 5 pure-SEC features)

1. `seller_prior_logit`
2. `seller_prior_notices_log`
3. `seller_form4_rows_365d_log`
4. `month_sin`
5. `month_cos`

## Full arm (`full_arm`, 22 pure-SEC features = 5 base + 8 Round 1 + 9 `r2_filings`)

Round 1 Form 144 notice features (known on `known_on`):
6. `log_notice_value`
7. `log_pct_outstanding`
8. `is_officer`
9. `is_director`
10. `is_ten_pct`
11. `has_plan`
12. `plan_age_log`
13. `sale_lag_days`

Round 2 `r2_filings` cross-filing & notice-ecosystem features (all strictly `< known_on` from append-only `issuer_filing_item`, `contest_filing`, `form144_notice`, and `trading_arrangement`; verified under `up_to = None` PostgreSQL mutation-invariance test):
14. `eight_k_90d_log` — `ln(1 + 8-K filings in [known_on - 90, known_on - 1])`
15. `item_202_earnings_30d` — `1` if an 8-K Item `2.02` became public in `[known_on - 30, known_on - 1]`
16. `item_502_leadership_180d` — `ln(1 + 8-K Item 5.02 filings in [known_on - 180, known_on - 1])`
17. `item_101_203_302_180d_log` — `ln(1 + 8-K Items 1.01/2.03/3.02 in [known_on - 180, known_on - 1])`
18. `late_notices_365d_log` — `ln(1 + NT 10-K/10-Q late notices in [known_on - 365, known_on - 1])`
19. `proxy_contest_365d` — `1` if issuer had a proxy contest filing in `[known_on - 365, known_on - 1]`
20. `issuer_form144_90d_log` — `ln(1 + prior original Form 144 notices at this issuer in [known_on - 90, known_on - 1])`
21. `item408_adopted_365d` — `ln(1 + Item 408 Rule 10b5-1 plan adoptions at this issuer in [known_on - 365, known_on - 1])`
22. `item408_terminated_365d` — `ln(1 + Item 408 plan terminations at this issuer in [known_on - 365, known_on - 1])`

## Splits, Forward Lockbox, and Pass / Kill Criteria

* **Walk-forward evidence (already established in `research.feature_headroom@1`):** 2024–2025 (2/2 positive years, matched `LL_skill = +0.1342 [+0.1006, +0.1659]`, ROC AUC `0.9065`, `ECE = 0.0173`, `Cox intercept = +0.096`).
* **Frozen training cutoff:** `known_on <= 2026-09-01` (61 days before `2026-11-01`).
* **Single-look forward lockbox:** `2026-11-01` through `2027-10-31` (`k = 1`). Opened once only after `2027-11-30` (when every lockbox case's 30-day label window has closed), or on explicit maintainer command once the window has resolved.
* **Pass:** lockbox `LL_skill >= 0.02`, two-way `(month × company)` bootstrap 95% CI lower bound `> 0`, 1/company-day weighted lockbox `LL_skill > 0`, lockbox `ECE <= 0.02`, and lockbox `|Cox intercept| <= 0.20`.
* **Kill:** lockbox `LL_skill < 0.01`, OR two-way 95% CI includes `0`, OR lockbox `ECE > 0.03`.
* **Not shown:** otherwise, or while the forward lockbox remains closed.

## Expected before running

On the fresh `2026-11-01..2027-10-31` forward lockbox, matched `LL_skill` should land near `+0.08` to `+0.13` with ROC AUC near `0.90` and `ECE <= 0.02` now that Purged Blocked K-Fold calibration eliminates the expanding-block logit-scale mismatch. Main risk: secular change in the share of non-Section-16 Form 144 filers or Rule 144 reporting rules across 2027 could shift the base rate. Reported in full regardless of outcome.
