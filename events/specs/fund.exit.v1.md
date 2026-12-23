# `fund.exit@1`

**Status:** replaced by [`fund.exit@2`](fund.exit.v2.md) (2026-12-23) · **Code:** `crates/oe-events/src/fund_position.rs` · **Store:** `crates/oe-store/src/f13_events.rs` · **Alerts:** `crates/oe-alerts/src/convert.rs`

## Question it answers

Did a Form 13F institutional manager stop reporting a material equity stake that it held in the immediately preceding quarter?

## Definition

An event fires for a `(filer_cik, issuer_cik, period)` when:

1. **Consecutive quarters filed:** the manager filed an actual `13F HOLDINGS REPORT` or `13F COMBINATION REPORT` (not `13F NOTICE`) for both `period` and `prev_period` (exactly 3 months earlier).
2. **Position no longer reported:** the manager held `> 0` linked common shares of `issuer_cik` in `prev_period` and `0` in `period`, with `shares_suspect = false` in both quarters.
3. **Plausible amounts:** `value_before <= $1T` and `value_before / shares_before <= $2,000,000`.
4. **Materiality:** `value_before >= $25,000,000` (`min_value_usd`) **and** at least one of:
   - `portfolio_pct >= 1.0%` of the manager's total valid equity 13F portfolio in `prev_period`; or
   - `value_before >= $250,000,000` (`min_large_value_usd`); or
   - `!multi_class` and `pct_of_company >= 2.0%` of the company's shares outstanding in `prev_period`.
5. **Company-level guard:** the company still has at least one 13F holder in `period` (`company_holders_after > 0`, suppressing acquisitions and delistings), and when `company_holders_before >= 5`, fewer than `30%` of its prior holders exited in `period` (suppressing CIK changes, mergers, and ticker/link disruptions).
6. **Filer-restructuring guard:** same as `fund.new_position@1` (included managers unchanged, portfolio value and linked position count within ±50%).

## Point-in-time `known_on` and receipts

- `known_on` is `max(curr_base.filed_on, prev_pos.filed_on)`, so a restatement of the prior quarter filed after the current quarter does not create look-ahead bias.
- Receipts cite both the current quarter's base 13F filing (proving the manager reported for `period` without the holding) and the previous quarter's 13F filing (plus any `NEW HOLDINGS` amendment that carried the prior holding).
- Alert key: `fund.exit@1|<filer_cik>|<issuer_cik>|<period>`.

## Known limitations

- **Confidential treatment:** a manager may request SEC confidential treatment to omit an active position from its public 13F filing, making it appear absent until a later `NEW HOLDINGS` amendment. Because this cannot be detected at filing time, headlines and details say **"no longer reports"** rather than "sold".
- All other limitations of `fund.new_position@1` (45-day filing lag, long-only Section 13(f) equities, filer-restructuring suppression, quarterly load freshness) apply here as well.
