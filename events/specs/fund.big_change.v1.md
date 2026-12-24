# `fund.big_change@1`

**Status:** replaced by [`fund.big_change@2`](fund.big_change.v2.md) (2026-12-23) · **Code:** `crates/oe-events/src/fund_position.rs` · **Store:** `crates/oe-store/src/f13_events.rs` · **Alerts:** `crates/oe-alerts/src/convert.rs`

## Question it answers

Did a Form 13F institutional manager increase an existing equity stake by at least 50% or cut it by at least 50% between consecutive quarters (adjusted for stock splits)?

## Definition

An event fires for a `(filer_cik, issuer_cik, period)` when:

1. **Consecutive quarters held:** the manager held `> 0` linked common shares of `issuer_cik` in both `prev_period` and `period` (exactly 3 months apart), with `shares_suspect = false` in both quarters, and the manager's included `other_managers` list (`f13_other_manager`) did not change between quarters (suppressing combination-report restructurings).
2. **Split adjustment:** if at least 5 managers held `issuer_cik` in both quarters, the median `shares_after / shares_before` is outside `[0.85, 1.15]`, the median per-share price moved inversely (`<= 0.85` for forward splits, `>= 1.15` for reverse splits), and `med_share * med_price` stayed in `[0.60, 1.60]`, that median is applied as `split_factor`: `adj_before = shares_before * split_factor`.
3. **Share-change threshold:** `shares_after / adj_before >= 1.5` (`+50%` add) or `<= 0.5` (`-50%` cut).
4. **Mixed-class and unflagged-split guard:**
   - When the split-adjusted market price ratio `mpr` across common holders (`>= 5` holders) is known, `real_val_ratio = (value_after / value_before) / mpr` must point the same way (`>= 1.25` for adds, `<= 0.75` for cuts). This suppresses share-class conversions (e.g., Berkshire Class A to Class B) where share counts jump dramatically without a matching value change.
   - When fewer than 5 common holders exist, changes whose raw `value_after / value_before` stayed within `[0.75, 1.25]` are suppressed as unflagged stock splits.
5. **Estimated dollar change & materiality:**
   - `amount_usd = |shares_after - adj_before| * (value_after / shares_after)` (using `price_after` for both adds and cuts).
   - `amount_usd >= $25,000,000` (and `<= $1T`) **and** at least one of:
     - `portfolio_pct >= 1.0%` (measured after the add, or before the cut); or
     - `amount_usd >= $250,000,000`; or
     - `!multi_class` and `pct_of_company >= 2.0%` (after for adds, before for cuts).

## Point-in-time `known_on` and receipts

- `known_on` is `max(curr_base.filed_on, curr_pos.filed_on, prev_pos.filed_on)`.
- Receipts cite both quarters' 13F filings (plus any `NEW HOLDINGS` amendments contributing to either side).
- Alert key: `fund.big_change@1|<filer_cik>|<issuer_cik>|<period>`. A single key is used regardless of direction so an amendment to the same quarter does not double-alert; a restatement that changes the event to an exit or new position emits its own rule key.

## Known limitations

- **Estimated dollar change:** Form 13F does not report trade execution prices; `amount_usd` multiplies the split-adjusted share change by the quarter-end price (`value_after / shares_after`).
- **Intra-quarter round-trips:** buying and selling within the same quarter cancel out before quarter end.
- **45-day lag and long-only coverage:** same as `fund.new_position@1`.
