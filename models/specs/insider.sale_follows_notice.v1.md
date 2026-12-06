# Model `insider.sale_follows_notice@1`

**Track:** 1b (Event-to-event, filings only) · **Method:** `model_method@1` (`models/method.v1.md`) · **Status:** Pre-registered · **Written:** 2026-12-06, before any fitting

## Question

When a Form 144 notice of proposed sale becomes public on `known_on`, what is the calibrated probability that a Form 4 reporting an open-market sale (code `S`) by the **same person at the same company**, made on or after the notice day, becomes public within the next 30 calendar days?

A Form 144 says a sale is planned; it does not say it happened. Many sellers are not Section 16 insiders (they never file a Form 4), and some notices are never used. The model asks how well the notice itself, on top of the seller's own history of notices, tells the two apart. It is a question about what filings follow filings. It says nothing about prices.

## Population

* Source: `form144_notice` joined to `filing` (`form_type = '144'`, originals only; `144/A` are not cases). No price data, no `outcome`, no `issuer_price_series`: no price-source survivorship.
* Seller identity: `filing.filer_cik` of the notice (the seller). A Form 4 belongs to the seller when `insider_transaction.owner_cik` equals it and `issuer_cik` equals the notice's issuer.
* `known_on`: US Eastern acceptance date of the notice.
* Range: `2023-01-04` (first structured Form 144 in the ledger) through `2026-10-31` (a case needs 30 days of observable ledger after `known_on` to resolve its label).

## Target

* **Primary:** `y = 1` iff a non-derivative Form 4 row with code `S`, acquired/disposed `D`, by the seller at the issuer, with `transaction_date >= known_on`, has its **first-reported** acceptance day (the earliest accepted filing that carries that `(issuer, owner, transaction_date, code)`; later amendments do not move it) in `[known_on, known_on + 30]`. Otherwise `y = 0`.
* Companies that deregister inside the window stay `y = 0`; the number of such cases is reported as a diagnostic, never dropped (`model_method@1` §4).
* **Secondary (descriptive only, not in the gate):** the same label at 90 days, reported for cases whose 90-day window ended before the ledger end.

## Seller-history baseline (5 features)

A seller's own notice-to-sale record, and nothing from the notice's contents:

1. `seller_prior_logit`: `ln(q / (1 - q))` with `q = (hits + 2) / (n + 4)`, where `n` counts the seller's earlier notices for this issuer whose 30-day label window had ended before this `known_on` (`prior.known_on + 30 < known_on`) and `hits` those with `y = 1`.
2. `seller_prior_notices_log`: `ln(1 + n)`.
3. `seller_form4_rows_365d_log`: `ln(1 + rows)` of the seller's Form 4 rows at this issuer first reported in `[known_on - 365, known_on - 1]` (any code; rows as first reported).
4. `month_sin`, 5. `month_cos`: calendar seasonality of `known_on`.

## Full model (baseline plus at most 8 notice features, no sign constraints)

From the notice itself (all known on `known_on`):

1. `log_notice_value`: `ln(1 + sum of aggregate market value)` over the notice's securities.
2. `log_pct_outstanding`: `ln(1 + 1000 * clamp(sum units / max units outstanding, 0, 1))`; `0` when the outstanding count is missing.
3. `is_officer`: `relationships` has `Officer` or `Former Officer`.
4. `is_director`: `Director` or `Former Director`.
5. `is_ten_pct`: `10% Stockholder`.
6. `has_plan`: the notice names at least one Rule 10b5-1 plan adoption date.
7. `plan_age_log`: `ln(1 + days from the latest adoption date to known_on)` clamped to `[0, 3650]` days; `0` without a plan.
8. `sale_lag_days`: days from `known_on` to the earliest approximate sale date, clamped to `[0, 30]`; `0` when missing.

(`sold_past_3_months` is reported as a descriptive count only; it is optional in the form and not in the model.)

## Splits and Pass/Kill criteria

* **Walk-forward test years:** `2024, 2025` (2 folds; training starts `2023-01-04`; purged by the 30-day label window plus a 30-day embargo). There is only one year of earlier history, so the first year's cases carry little seller history.
* **Single-look lockbox:** `2026-01-01` through `2026-10-31`.
* **k:** 1 comparison (the 30-day label).
* **Pass:** lockbox `LL_skill >= 0.02`, Bonferroni two-way CI lower bound `> 0`, positive `LL_skill` in both walk-forward years, lockbox `ECE <= 0.02`.
* **Kill:** lockbox `LL_skill < 0.01`, OR the adjusted CI includes `0`, OR positive in at most 1 of the 2 years.
* **Not shown:** otherwise, or while the lockbox has not been opened.

## Expected before running

Most of the signal sits in the baseline: whether the seller is an insider who files Form 4s at all. The notice's contents (a plan, the size, how soon the sale is planned) should add a small improvement at most. A pass is not expected; a kill or `not_shown` is the likely result. Reported whatever the result.

## Exclusions and caveats

* Sellers who are not Section 16 insiders can never produce a Form 4: those cases are `y = 0` by construction, and the baseline's job is to know them.
* A seller's notices repeat for the same sale series; cases of one seller are not independent. The bootstrap resamples months and companies, which does not cover a seller who files at many companies.
* A sale reported on a Form 4 under a different filer number (a trust, a family entity) does not match the seller's number and counts as `y = 0`.
* Form 144s exist in the ledger from 2023 only (structured filings), so the history is short.
