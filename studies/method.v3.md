# Study method `method@3`

**Status:** written 2026-12-05, after the joint codebase audit (`FINAL.md`) uncovered five measurement biases in `method@1` and `method@2`. Everything not changed here is inherited from `method@2` (`studies/method.v2.md`) and `method@1` (`studies/method.v1.md`). Prior `@1` and `@2` runs stay as run for comparison.

## Why a new version

Audit of the `method@2` studies on the dev database revealed five systematic biases pushing survivor and future-winner returns upward:

1. **Back-adjusted closes broke series acceptance and size bands.** Reverse-splitters failed `check_series` as `mismatch` (median 12-month return −31.8%), while pre-split buys had their market value multiplied by future reverse splits or divided by future forward splits, placing 10–12% of measured buys in the wrong size band.
2. **Hidden survivorship and artefactual `ended` counts.** Stooq's US file excludes delisted securities (placing ~87% of gone companies into `no_series`), while 186 of 192 `ended` cases were artefacts of 365 calendar days vs 252 trading days or sparse series.
3. **Mismatched stock vs SPY calendars.** Indexing horizons by per-symbol row number `en.n + h` caused 10.3% of measured buys to end on a different date from SPY (up to 949 days apart).
4. **Cluster-buy look-ahead.** Grouping cluster buys by final window buyer count (`people`) used buyers who filed after `known_on` (22–41% of `4`, `5_to_9`, and `10_plus` groups changed).
5. **Share-count and amendment look-ahead.** XBRL frames carried no `filed` date (and 81.5% of `us-gaap` size bands used comparative restatements filed 2+ years later), and `NOT EXISTS (supersedes_id)` used today's amendment graph rather than as-first-reported filings.

## Changes in `method@3`

1. **Price adjustment and split-invariant size (`price_adjustment` + `M̂(t)`):**
   - `check_series` builds piecewise-constant `reported_price / adjusted_close` segments from Form 4 P/S trades and persisted 13F median implied prices (`f13_implied_price`), recovering split-consistent series as `ok_adjusted` and excluding superseded rows.
   - Market value at entry `t` is computed as `M̂(t) = S₀ × P₀ × close(t) / close(t₀)` where `S₀` is the latest share count public by `t` (`known_on <= t` from `companyfacts`, or legacy `dei:`/`cover:` with `as_of <= t - 30` / `us-gaap:` with `as_of <= t - 100`) and `P₀` is the unadjusted price at `t₀` (`raw_close(t₀)` when available, else `factor(t₀) × close(t₀)` from `price_adjustment`). Future splits and dividends cancel identically.
2. **SPY-calendar horizons:**
   - Every horizon (`21`, `63`, `126`, `252`) uses SPY's exact target day `me.n + h`. The stock's return uses its last close on or before that target day, provided that close is no more than 5 SPY trading days stale; otherwise the horizon is not measured.
   - `old252` and `old63` are tested against SPY's trading calendar (`me.n + 252` / `me.n + 63` exists in `price_daily`), never calendar days.
3. **Explicit survivorship and delisting reporting:**
   - `no_series` is split into `not_in_file`, `series_mismatch`, `series_unchecked`, and `no_ticker` in `study_figure`, `report.md`, `figures.csv`, and the Studies page.
   - Each group reports `delisted`: the count of cases whose issuer filed Form 25 / 25-NSE / Form 15 or Form 8-K Item 3.01 / 1.03 within 365 days after `known_on`.
   - Any return result computed on a price source without delisted securities (such as Stooq) is explicitly labelled **`survivors only`** (`study_run.survivors_only = true`).
4. **As-first-reported filings:**
   - Insider buy populations set `known_on` from the earliest filing across all rows (including rows later superseded by an amendment) and sum dollar value only over rows accepted on that first day.
5. **Cumulative cluster-buy milestones (`insider.cluster_buy_by_buyers@3`):**
   - Cluster buys are studied at cumulative milestones (`ge_3`, `ge_4`, `ge_5`, `ge_10`), each entered strictly after the `k`-th distinct buyer's filing becomes public (`buyers_by_day`). Prior `@1` and `@2` cluster studies are flagged as affected by post-entry buyer look-ahead.
6. **Future-mutation invariance gate:**
   - `oe-store` database tests assert that inserting a later split, a superseding Form 4/A, a later cluster buyer, a late `us-gaap` share count, or a later registry link leaves every `known_on <= T` study group and model feature identical.
