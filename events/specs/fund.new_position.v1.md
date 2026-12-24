# `fund.new_position@1`

**Status:** replaced by [`fund.new_position@2`](fund.new_position.v2.md) (2026-12-23) · **Code:** `crates/oe-events/src/fund_position.rs` · **Store:** `crates/oe-store/src/f13_events.rs` · **Alerts:** `crates/oe-alerts/src/convert.rs`

## Question it answers

Did a Form 13F institutional manager report a new, material equity stake in a company that it did not report in the immediately preceding quarter?

## Background

Institutional investment managers with at least $100 million in Section 13(f) securities report their quarter-end long holdings within 45 days of each quarter end on Form 13F (`13F-HR` or `13F-HR/A`). Positions are aggregated per `(manager, quarter, company)` across common-share rows (`put_call IS NULL`, `share_type = 'SH'`), never by `security_key`, so a manager changing a share-class spelling (`COM` vs `COMMON STOCK`) does not create a fake exit and entry.

## Definition

An event fires for a `(filer_cik, issuer_cik, period)` when:

1. **Consecutive quarters filed:** the manager filed an actual `13F HOLDINGS REPORT` or `13F COMBINATION REPORT` (not `13F NOTICE`) for both `period` and the immediately preceding calendar quarter `prev_period` (exactly 3 months earlier).
2. **New holding:** the manager held `0` linked common shares of `issuer_cik` in `prev_period` and `> 0` shares in `period`, with `shares_suspect = false` in both quarters.
3. **Plausible amounts:** `value_after <= $1T` and `value_after / shares_after <= $2,000,000` (`oe_core::MAX_PLAUSIBLE_PRICE`).
4. **Materiality:** `value_after >= $25,000,000` (`min_value_usd`) **and** at least one of:
   - `portfolio_pct >= 1.0%` of the manager's total valid equity 13F portfolio in `period`; or
   - `value_after >= $250,000,000` (`min_large_value_usd`); or
   - `!multi_class` and `pct_of_company >= 2.0%` of the company's shares outstanding in `period`.
5. **Company-level guard:** the company had at least one 13F holder in `prev_period` (`company_holders_before > 0`), and when `company_holders_after >= 5`, fewer than `30%` of its holders are new in `period` (suppresses IPOs, spin-offs, CIK changes, and newly linked companies).
6. **Filer-restructuring guard:** the manager's included `other_managers` list (`f13_other_manager`) did not change between `prev_period` and `period`, its total valid equity 13F portfolio value did not move by more than `50%`, and (when `positions_before >= 10`) its linked position count did not move by more than `50%`.

## Point-in-time `known_on` and receipts

- `known_on` is the latest `filed_on` across the current quarter's base report and the position's rows (including any `NEW HOLDINGS` amendment or restatement), preventing look-ahead bias (ADR 0002).
- The primary receipt is the current quarter's 13F filing under the manager's CIK, plus any `NEW HOLDINGS` amendment accession that added the holding.
- Alert key: `fund.new_position@1|<filer_cik>|<issuer_cik>|<period>`. A restatement that turns a new position into a big change produces a distinct rule key (`fund.big_change@1|...`).

## Parameters

| Parameter | v1 default |
| --- | --- |
| `min_value_usd` | `$25,000,000` |
| `min_large_value_usd` | `$250,000,000` |
| `min_portfolio_pct` | `1.0%` |
| `min_company_pct` | `2.0%` (single-class issuers only) |
| `COMPANY_CHURN_LIMIT` | `30%` (`MIN_HOLDERS_FOR_CHURN = 5`) |
| `FILER_RESTRUCTURE_RATIO` | `50%` (`MIN_POSITIONS_FOR_COUNT_CHECK = 10`) |

Changing any default requires a new rule version (`@2`).

## Known limitations

- **45-day filing lag:** 13F reports reflect quarter-end holdings and are filed up to 45 days after quarter end; quarterly SEC bulk data sets are published after the filing deadline. Headlines state both the quarter end (`as of YYYY-MM-DD`) and filing date (`filed YYYY-MM-DD`).
- **Long Section 13(f) equities only:** short positions, cash, bonds, options (`PUT`/`CALL`), and non-13(f) foreign shares are not included.
- **Filer restructuring:** managers that legitimately double in size in one quarter (e.g., big inflows) are suppressed along with combination-report restructurings.
- **Profile page count difference:** the fund profile turnover card (`crates/oe-store/src/profile.rs`) counts positions by `security_key`, while `fund.*@1` events group by `issuer_cik`.
- **Alert freshness:** quarterly 13F data sets arrive weeks after `filed_on`, so `oe alerts --db` anchors `fund.*` freshness to the data set's `loaded_at` date for filings whose `known_on` is within the last 150 days (preventing historical backfills from flooding alerts while allowing newly loaded quarters to alert once). Replays with explicit `--today` or `--max-age` use `known_on` directly.
