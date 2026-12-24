# `fund.big_change@2`

**Status:** active, replaces `@1` · **Written:** 2026-12-23, before the code · **Code:** `crates/oe-events/src/fund_position.rs` · **Store:** `crates/oe-store/src/f13_events.rs` · **Alerts:** `crates/oe-alerts/src/convert.rs`

The event: a 13F position increased or cut by at least half, between two consecutive quarters.

## What changed from `@1`, and why

`@1` ran over 101 quarters and gave 114 events of more than $10 billion. Reading the largest against the filings (2026-12-23) showed faults of the rule and of the data it reads, not real trades:

| Fault | Example | Guard |
| --- | --- | --- |
| Share classes of very different price were added up and priced as one | Qube / Berkshire Hathaway, 2025-03-31: 387,856 B shares sold, 26 A shares left, shown as a $310B cut; the holding was $224M | G4 |
| Share counts written in the value column, then multiplied by 1,000 as a wrong unit | J. Stern & Co., 2025-12-31: every line worth exactly $1,000 a share | G1, G2 |
| A share count 1,000 times too large, put right as if the value were too small | Verition / Wells Fargo preferred, 2021-12-31: $84B | G2 |
| The filer's security code belongs to another company | Vestor Capital, 2025-12-31: "JP Morgan Chase" at $327 a share under Kimberly-Clark's code | G1 |
| The quarter before has a report but no usable holdings | Norges Bank, 2026-03-31: one empty line, so all 1,617 holdings of the next quarter looked new | G3 |
| A split was missed because the price rose at the same time | KLA, 10 for 1 in 2026: BlackRock and Vanguard "+902%" | G5 |

## Guards (all three `fund.*@2` rules)

- **G1, price check.** On each side that is used, the position's value per share must be within 25% of the median of the managers holding that company that quarter (`f13_implied_price`, at least 5 managers). A position outside it is checked class by class against the median of its own security (at least 5 managers): every line must be within 25%. A position that fails, or whose class cannot be checked while the company's price disagrees, gives no event. A company with fewer than 5 managers has no median: its positions are not checked.
- **G2, portfolio jump.** No event when the manager's 13F stock portfolio is more than 5 times larger or smaller than the quarter before: a unit or reporting fault, or a manager that is not the same.
- **G3, empty quarter.** No event when either quarter's report has no usable stock holdings.
- **G4, value-based change** (`fund.big_change` only), see its definition.
- **G5, splits.** The median share ratio of the common holders (at least 5) is read as a split when it is within 2% of a usual ratio (3:2, 2:1, 3:1 ... 100:1 or the reverse), the median price moved the other way (at least 15%), and the two together leave the value between 0.35 and 2.5 times what it was. The wider `@1` test (any ratio outside `[0.85, 1.15]`, value between 0.60 and 1.60) still applies to other ratios. With 50 or more common holders a usual ratio is a split whatever the price did: half of them do not double or halve their holding together (added after the second run).
- **G6, company size.** For a company with one share class, a position larger than the shares outstanding is not used.

- **G7, not shares** (added after the first run). A position in which convertible notes, warrants or rights, entered by the filer as shares, make up 10% or more of the count gives no event.
- **G8, a lone repaired line** (added after the first run). The holdings table multiplies or divides a value by 1,000 when it is that far off the other managers' price. If a line put right that way makes up 10% or more of the position, and less than half of the report's stock lines were put right, the share count is as likely to be the wrong figure as the value: no event.

- **G9, a value without shares** (added after the second run). When lines with a value but no shares are 10% or more of the position's value, no event.
- **G10, a family of funds** (added after the second run). When a manager's position in one company is made of three or more securities named as funds ("FD", "FUND", "ETF"), a sponsor's funds were linked to the sponsor: no event.

An event left out by a guard is not shown anywhere as an event; the position stays visible as filed on the fund's and the company's pages.

**Company name.** Events carry the company's name from the company directory, not the name one filer typed.

Everything not mentioned here is as in `@1` ([spec](fund.big_change.v1.md)). The alert key carries the rule id, so the switch alerts recent events once more.

## How it is accepted

Written before the code. After a full rebuild: the 60 largest events are read against the filings, and none may show one of the faults above; the number of `@1` events lost is reported per rule.

## Definition of the change (G4)

With a market price ratio `mpr` (split-adjusted median price change across at least 5 common holders):

- `held = value_before * mpr`: what the earlier holding would be worth at the later quarter's prices.
- `value_change = value_after / held`.
- `share_change = shares_after / (shares_before * split)`.
- When the two agree within 10%, the change is `share_change` and the amount is `|shares_after - shares_before * split| * price_after`, as in `@1`.
- When they do not (several classes), the change is `value_change` and the amount is `|value_after - held|`; the alert says the change is by value.
- The event needs the change used to be at least +50% or at most -50%.

Without `mpr` (fewer than 5 common holders) the `@1` definition applies, and the amount may not be larger than the larger of the two reported values.

### First run (2026-12-23): not accepted

The faults in the table above were gone, but reading the 60 largest events found others, so the rules were amended before `@2` was used anywhere:

- **The holdings table itself repaired good values into wrong ones.** A value is compared with the median of the managers who wrote the same class title, and when most of a small group (class "Equity" or "CS") filed in the wrong unit, that median is wrong: Liontrust, 2022-03-31, IQVIA at $231,210 a share ($238B). About 26,000 lines in 4,400 reports. Put right at the source (ADR 0012 addendum 11): a class median that is 1,000 times off the company's is not used, and lines with no median follow the unit of the rest of their report (Phoenician / Dino Polska, $8.1B for $8.1M).
- Notes counted as shares: Nomura / EchoStar, 2025-12-31, "177 million shares", $19.2B: G7.
- One line put right alone: Squarepoint / Berkshire Hathaway, 2022-09-30, 35,683 class A shares, $13.2B: G8.

Large changes that agree in shares, value and price are kept as filed, even when they look like a reporting change (IEQ Capital / AppLovin, Toronto Dominion / Schwab): nothing in the filing contradicts them.

### Second run (2026-12-23): not accepted

148,893 events; the faults of the first run were gone. Of the 75 largest, three were still not real changes:

- BlackRock / Honeywell, 2026-06-30, "-53%": Honeywell merged two shares into one and spun off a business in the same quarter, so the price did not move and the merger was not seen. G5 now reads it from the holders.
- Kestra / Berkshire Hathaway, 2020-12-31, "$6.6B cut": the quarter before has a line with $6.08B and no shares: G9.
- Morgan Stanley / WisdomTree, 2026-09-30, "$5.4B cut": about 70 WisdomTree funds linked to the sponsor in one data set: G10. The link itself is a 13F linking fault that also shows on WisdomTree's holder list; not fixed here.

### Third run (2026-12-23): accepted

148,595 events across 105 quarters (3,166 held back by the guards; `f13-moves` read 1,059 splits, including Honeywell 2026-06-30 at 0.5 across 1,684 holders). All three faults of the second run are gone, zero company-quarters show 60+ same-direction `big_change` events, and every event carries its company directory name. Reading the 75 largest events (down to $5.19B; largest $41.30B, PNC / Eli Lilly, 51.3M to 101.3M shares at $825.91, checked against `f13_position`) turned up none of the faults above.

Comparison with `@1` (events lost per rule):

| Rule | `@1` | `@2` | Difference | Over $10B (`@1` -> `@2`) |
| --- | ---: | ---: | ---: | ---: |
| `fund.big_change` | 92,546 | 88,856 | -3,690 (-4.0%) | 99 -> 16 |
| `fund.new_position` | 31,737 | 31,003 | -734 (-2.3%) | 15 -> 1 |
| `fund.exit` | 28,871 | 28,736 | -135 (-0.5%) | 0 -> 0 |
| **Total** | **153,154** | **148,595** | **-4,559 (-3.0%)** | **114 -> 17** |
