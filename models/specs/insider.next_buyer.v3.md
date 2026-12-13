# Model `insider.next_buyer@3`

**Track:** 1 (Event-to-event, 100% pure SEC filings) · **Method:** `model_method@4` (`models/method.v4.md`) · **Status:** Pre-registered · **Written:** 2026-12-13, before any artifact freeze or forward run of this version

## What changed from `@2`

`@2` (`models/specs/insider.next_buyer.v2.md`) is retired without a lockbox look: its forward check could not give a valid confirmation (window started before the freeze, predictions not logged, no completeness lag, an early-open route; see `models/method.v4.md`). `@3` keeps `@2`'s population, target, features, learner and calibration exactly, and changes only:

1. **Method `model_method@4`:** freeze registration committed before the window, append-only hash-chained prediction log with a 14-day log deadline, 14-day completeness lag, ledger coverage check, single look with no early route.
2. **New forward window `2027-01-01` through `2027-12-31`**, after the freeze.
3. **Training cutoff `known_on <= 2026-10-31`** (`lockbox_start - 61` days: 30-day horizon + 30-day embargo + 1).

## Population & Target

Identical to `insider.next_buyer@1/@2`:
* Non-derivative open-market Form 4 purchases (`code = 'P'`, `acquired_disposed IS DISTINCT FROM 'D'`, `transaction_date <= acc_day`, `transaction_date >= acc_day - 365`), aggregated as first reported per `(issuer_cik, canonical_buyer, transaction_date)` on `known_on`.
* Canonical buyer identity: `investor_link.investor_id` strictly with `known_on IS NOT NULL AND known_on <= case.known_on`, falling back to `'cik:' || owner_cik`.
* Case reference: `issuer_cik|owner_cik|transaction_date|P`.
* Primary target (`k = 1`): `y = 1` iff at least one other distinct canonical insider at the same `issuer_cik` has a first-reported open-market purchase becoming public in `(known_on, known_on + 30]`. Deregistered issuers stay `y = 0`.

## Baseline arm (`base_arm`, 5 pure-SEC features)

Identical to `@2`: `prior_90d_other_buyers`, `same_day_other_buyers`, `prior_365d_other_buyers`, `month_sin`, `month_cos`.

## Full arm (`full_arm`, 25 pure-SEC features)

Identical to `@2`, in this order:
`prior_90d_other_buyers`, `same_day_other_buyers`, `prior_365d_other_buyers`, `month_sin`, `month_cos`, `is_ceo_or_cfo`, `is_director`, `is_ten_pct`, `log1p_dollar_value`, `bounded_stake_change`, `filing_delay_days`, `routine_opportunistic`, `routine_regular`, `is_10b5_1`, `net_insider_flow_180d`, `eight_k_90d_log`, `item_202_earnings_30d`, `item_502_leadership_180d`, `item_101_203_302_180d_log`, `late_notices_365d_log`, `proxy_contest_365d`, `issuer_unique_insiders_365d_log`, `issuer_sells_90d_log`, `buyer_prior_buys_365d_log`, `buyer_prior_sells_365d_log` (definitions in `models/specs/insider.next_buyer.v2.md`).

## Splits, Forward Lockbox, and Pass / Kill Criteria

* **Walk-forward evidence (already established in `research.feature_headroom@1`):** 2019–2024 (6/6 positive years, matched `LL_skill = +0.0653`, `ECE = 0.0147`, `Cox intercept = -0.068`). Not rerun for this version.
* **Frozen training cutoff:** `known_on <= 2026-10-31`. Freeze registration committed before `2027-01-01`.
* **Single-look forward lockbox:** `2027-01-01` through `2027-12-31` (`k = 1`). Opened once, only when `ledger_date >= 2028-02-13` (`2027-12-31 + 30 + 14`) and the `model_method@4` coverage check passes. No early opening.
* **Pass:** lockbox `LL_skill >= 0.02`, two-way `(month × company)` bootstrap 95% CI lower bound `> 0`, 1/company-day weighted lockbox `LL_skill > 0`, lockbox `ECE <= 0.02`, lockbox `|Cox intercept| <= 0.20`, and the `model_method@4` log coverage rule met.
* **Kill:** lockbox `LL_skill < 0.01`, OR two-way 95% CI includes `0`, OR lockbox `ECE > 0.03` (log coverage met).
* **Not shown:** otherwise, including a failed log coverage rule.

## Expected before running

Matched `LL_skill` near `+0.04` to `+0.07` with `ECE <= 0.02` (walk-forward `+0.065` less selection optimism). Main risk: a shift in aggregate insider buying across 2027 moving the Cox intercept beyond `±0.20`. Reported in full regardless of outcome.
