# Model `insider.next_buyer@1`

**Track:** 1 (Event-to-event) · **Method:** `model_method@1` (`models/method.v1.md`) · **Status:** Pre-registered MVP · **Written:** 2026-12-05

## Question

After an insider's open-market Form 4 purchase becomes public on `known_on`, what is the calibrated probability that at least one **other** distinct insider at the same company will make an open-market purchase that becomes public in `(known_on, known_on + 30]` calendar days?

## Population

* Source: `insider_transaction` joined to `filing` (NOT `outcome` — no price dependency and zero price-source survivorship bias).
* Filter: non-derivative open-market purchase (`code = 'P'`, `acquired_disposed IS DISTINCT FROM 'D'`, `transaction_date <= acc_day`, `transaction_date >= acc_day - 365`), aggregated as first reported per `(issuer_cik, canonical_buyer, transaction_date)` on the earliest acceptance day `known_on`.
* Canonical buyer identity: `investor_link.investor_id` with `known_on <= case.known_on`, falling back to `'cik:' || owner_cik`.
* Range: `2016-01-01` through `2026-10-31` (cases require 30 days of observable ledger history after `known_on` for label resolution).

## Target

* **Primary (`k = 1`):** `y = 1` iff at least 1 other distinct canonical insider at the same `issuer_cik` has a first-reported open-market purchase becoming public strictly in `(known_on, known_on + 30]`.
* **Unconditional label:** Cases where the issuer files Form 15 or Form 25 during `(known_on, known_on + 30]` remain `y = 0` and are counted in a separate deregistration diagnostic.
* **Secondary (descriptive only, not in gate):** `≥ 2` other distinct insiders within 14 calendar days.

## Persistence baseline (5 features)

1. `prior_90d_other_buyers` — distinct other insiders who bought in `[known_on - 90, known_on - 1]` (strictly before `known_on`).
2. `same_day_other_buyers` — distinct other insiders whose buy became public on `known_on` itself (separated from prior-90d per audit).
3. `prior_365d_other_buyers` — distinct other insiders who bought in `[known_on - 365, known_on - 1]`.
4. `log_size_band` — ordinal size band from point-in-time `M̂(t)` (0 = unknown, 1 = micro, 2 = small, 3 = mid, 4 = large).
5. `month_sin_cos` — calendar seasonality (`sin(2π·m/12)`, `cos(2π·m/12)`).

## Full model (≤ 12 features, with sign constraints)

Includes the persistence controls plus:
1. `is_ceo_or_cfo` (`non_negative`) — buyer is CEO or CFO on the first-reported filing.
2. `is_director` (`any`) — buyer is a director (not CEO/CFO).
3. `is_ten_pct` (`any`) — buyer is a 10% owner.
4. `log1p_dollar_value` (`non_negative`) — `ln(1 + dollar_value)` from first-reported filing day.
5. `bounded_stake_change` (`non_negative`) — `clamp(shares / shares_after, 0, 1)` when `shares_after > 0`, else `0`.
6. `filing_delay_days` (`non_positive`) — `clamp(known_on - transaction_date, 0, 30)` in days.
7. `routine_opportunistic` (`non_negative`) — `1` if buyer had ≥ 3 prior-year purchases in different calendar months (opportunistic); `0` otherwise.
8. `routine_regular` (`non_positive`) — `1` if buyer bought in the same calendar month in each of the prior 3 years (Cohen-Malloy-Pomorski routine); `0` otherwise.
9. `is_10b5_1` (`non_positive`) — `1` if filing marked under a Rule 10b5-1 plan.
10. `net_insider_flow_180d` (`non_negative`) — `tanh((buys_180d - sells_180d) / 5.0)` strictly in `[known_on - 180, known_on - 1]`.

## Splits and Pass/Kill criteria

* **Walk-forward test years:** `2019, 2020, 2021, 2022, 2023, 2024` (6 folds; purged by 30-day label window + 30-day embargo).
* **Single-look lockbox:** `2025-01-01` through `2026-10-31`.
* **Pass:** Lockbox `LL_skill >= 0.02`, Bonferroni two-way CI lower bound `> 0`, positive `LL_skill` in `>= 5/6` walk-forward years, lockbox `ECE <= 0.02`.
* **Kill:** Lockbox `LL_skill < 0.01`, OR CI includes `0`, OR positive in `<= 3/6` walk-forward years.
* **Not shown:** Otherwise (or when lockbox has not yet been opened).

## Expected before running

Modest positive skill over the persistence baseline driven by CEO/CFO conviction, stake size, and recent insider flow, well calibrated on lockbox. Reported whatever the result.
