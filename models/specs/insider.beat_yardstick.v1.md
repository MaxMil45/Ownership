# Model `insider.beat_yardstick@1`

**Track:** 2 (Event-to-return — **survivors only on Stooq**) · **Method:** `model_method@1` (`models/method.v1.md`) · **Status:** Draft (freeze after `method@3` rerun) · **Written:** 2026-12-05

## Question

After an insider's open-market purchase becomes public on `known_on`, what is the calibrated probability that the stock's 252-SPY-day return exceeds the `method@3` matched size-and-month yardstick median (`x_252 > cell_median`)?

## Survivorship caveat

On Stooq prices, every result from this model is **`survivors only`** and **cannot be promoted to `pass` or shown on detail pages** until evaluated on a delisted-aware price source with Shumway (1997) `−30% / 0% / −100%` delisting-return sensitivity checks.

## Population

* Source: as-first-reported open-market Form 4 buys (`known_on >= 2016-01-01`) joined to `outcome` (`status IN ('ok', 'ok_adjusted')`) and `method@3` matched yardstick cells (`M̂(t)` size band × month).
* Primary horizon: 252 SPY trading days (secondary: 63 SPY trading days; Bonferroni `k = 2`).

## No-ownership baseline (6 features)

1. `log_mhat_size` — `ln(1 + M̂(t))` strictly at `known_on`.
2. `ret_21d` — trailing 21-trading-day stock return ending on or before `known_on`.
3. `ret_63d` — trailing 63-trading-day stock return ending on or before `known_on`.
4. `ret_252d` — trailing 252-trading-day stock return ending on or before `known_on`.
5. `vol_60d` — trailing 60-day daily return standard deviation ending on or before `known_on`.
6. `missing_day_share_60d` — fraction of SPY trading days in the prior 60 days without a price bar (illiquidity proxy).

## Full model

No-ownership baseline plus the same ownership features as `insider.next_buyer@1` (role, dollar value, bounded stake change, filing delay, routine state, 10b5-1 state, prior-90d/same-day buyers, net 180d flow).

## Splits and Pass/Kill criteria

* **Walk-forward test years:** `2019, 2020, 2021, 2022, 2023` (5 folds; purged by 365-day label window + 30-day embargo).
* **Single-look lockbox:** `2024-01-01` through `2025-11-21` (last date with a full 252-SPY-day outcome window before price end).
* **Gate:** Same `LL_skill >= 0.02`, Bonferroni (`k = 2`) two-way CI `> 0`, positive in `>= 4/5` folds, `ECE <= 0.02` — AND requires a non-survivors-only price source before status can be `pass` (otherwise capped at `not_shown`).

## Expected before running

Likely indistinguishable from zero once reverse-splitters, size-band bugs, and survivorship bias are accounted for. Reported whatever the result.
