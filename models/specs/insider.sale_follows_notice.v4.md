# Model `insider.sale_follows_notice@4`

**Track:** 1b (Event-to-event, 100% pure SEC filings) · **Method:** `model_method@4` (`models/method.v4.md`) · **Status:** Pre-registered · **Written:** 2026-12-13, before any artifact freeze or forward run of this version

## What changed from `@3`

`@3` (`models/specs/insider.sale_follows_notice.v3.md`) is retired without a lockbox look: its forward check could not give a valid confirmation (window started before the freeze, predictions not logged, no completeness lag, an early-open route; see `models/method.v4.md`). `@4` keeps `@3`'s population, target, features, learner and calibration exactly, and changes only:

1. **Method `model_method@4`:** freeze registration committed before the window, append-only hash-chained prediction log with a 14-day log deadline, 14-day completeness lag, ledger coverage check (Form 4 and Form 144 every business day), single look with no early route.
2. **New forward window `2027-01-01` through `2027-12-31`**, after the freeze.
3. **Training cutoff `known_on <= 2026-10-31`** (`lockbox_start - 61` days: 30-day horizon + 30-day embargo + 1).

## Population & Target

Identical to `insider.sale_follows_notice@1/@2/@3`:
* Original Form 144 notices (`form_type = '144'`, `144/A` excluded), zero price tables.
* Seller identity: `filing.filer_cik` of the notice; `known_on` = US Eastern acceptance date. Case reference: the notice's accession number.
* Primary target (`k = 1`): `y = 1` iff a non-derivative Form 4 open-market sale (`code = 'S'`, `acquired_disposed = 'D'`) by the seller at the issuer with `transaction_date >= known_on` is first reported in `[known_on, known_on + 30]`. Deregistered issuers stay `y = 0`.

## Baseline arm (`base_arm`, 5 pure-SEC features)

Identical to `@3`: `seller_prior_logit`, `seller_prior_notices_log`, `seller_form4_rows_365d_log`, `month_sin`, `month_cos`.

## Full arm (`full_arm`, 22 pure-SEC features)

Identical to `@3`, in this order:
`seller_prior_logit`, `seller_prior_notices_log`, `seller_form4_rows_365d_log`, `month_sin`, `month_cos`, `log_notice_value`, `log_pct_outstanding`, `is_officer`, `is_director`, `is_ten_pct`, `has_plan`, `plan_age_log`, `sale_lag_days`, `eight_k_90d_log`, `item_202_earnings_30d`, `item_502_leadership_180d`, `item_101_203_302_180d_log`, `late_notices_365d_log`, `proxy_contest_365d`, `issuer_form144_90d_log`, `item408_adopted_365d`, `item408_terminated_365d` (definitions in `models/specs/insider.sale_follows_notice.v3.md`).

## Splits, Forward Lockbox, and Pass / Kill Criteria

* **Walk-forward evidence (already established in `research.feature_headroom@1`):** 2024–2025 (2/2 positive years, matched `LL_skill = +0.1342`, ROC AUC `0.9065`, `ECE = 0.0173`, `Cox intercept = +0.096`). Not rerun for this version.
* **Frozen training cutoff:** `known_on <= 2026-10-31`. Freeze registration committed before `2027-01-01`.
* **Single-look forward lockbox:** `2027-01-01` through `2027-12-31` (`k = 1`). Opened once, only when `ledger_date >= 2028-02-13` (`2027-12-31 + 30 + 14`) and the `model_method@4` coverage check passes. No early opening.
* **Pass:** lockbox `LL_skill >= 0.02`, two-way `(month × company)` bootstrap 95% CI lower bound `> 0`, 1/company-day weighted lockbox `LL_skill > 0`, lockbox `ECE <= 0.02`, lockbox `|Cox intercept| <= 0.20`, and the `model_method@4` log coverage rule met.
* **Kill:** lockbox `LL_skill < 0.01`, OR two-way 95% CI includes `0`, OR lockbox `ECE > 0.03` (log coverage met).
* **Not shown:** otherwise, including a failed log coverage rule.

## Expected before running

Matched `LL_skill` near `+0.08` to `+0.13`, ROC AUC near `0.90`, `ECE <= 0.02`. Main risk: a change in the share of non-Section-16 Form 144 filers or in Rule 144 reporting during 2027 shifting the base rate. Reported in full regardless of outcome.
