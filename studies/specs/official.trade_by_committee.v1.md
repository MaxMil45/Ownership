# Study `official.trade_by_committee@1`

**Method:** `method@2` (`studies/method.v2.md`) · **Cluster:** member of Congress (Bioguide id) · **Written:** 2026-12-04, before the study was run · **Command:** `oe study official.trade_by_committee`

## Question

When a member of the House bought or sold a company's stock, did the company do differently against ordinary
companies of its size and month when the member sat on a committee whose work covers the company's industry?

## Population

Every House periodic transaction report line (`house_transaction`) that is a purchase (`P`) or a sale (`S`,
`S (partial)`), linked to a company (`issuer_cik`) and to a member (`house_report_link.bioguide_id`), with
`known_on` = the report's filing date from **2025-02-01** to the price file's last day. Buys and sales are separate
groups. A case is one report line (the unit of `oe outcomes-build`, `official.buy` / `official.sale`).

The start date is forced by the data: committee assignments are known only as one snapshot (`committee_membership`,
taken 2026-11-24, the 119th Congress), so only trades made public after the 119th Congress's committees were
formed (January 2025) are read against it.

## Oversight

A member **oversees** a case's company when, in the snapshot, the member sits on one of these committees (or one of
its subcommittees) and the company's SIC code (today's, `issuer_sic`) is in the committee's list:

| Committee | SIC codes |
| --- | --- |
| Agriculture (HSAG) | 0100-0999, 2000-2099, 2870-2879, 3523, 5150-5159 |
| Armed Services (HSAS) | 3480-3489, 3720-3732, 3760-3769, 3795, 3812 |
| Financial Services (HSBA) | 6000-6799 |
| Energy and Commerce (HSIF) | 1300-1399, 2830-2836, 2900-2999, 3710-3716, 3841-3845, 3851, 4800-4999, 7370-7379, 8000-8099 |
| Natural Resources (HSII) | 0800-0899, 1000-1499 |
| Transportation and Infrastructure (HSPW) | 1600-1699, 3743, 4000-4799 |
| Science, Space, and Technology (HSSY) | 3760-3769, 8731 |
| Ways and Means (HSWM) | 6324, 8000-8099 |
| Homeland Security (HSHM) | 7381-7382 |
| Education and Workforce (HSED) | 8200-8299 |

Committees not listed (Appropriations, Budget, Rules, Oversight, Judiciary, Foreign Affairs, Intelligence, Ethics,
House Administration, Small Business, Veterans' Affairs, the select committees) cover no single industry and count
as not overseeing. The list was written from the committees' names and stated jurisdictions, not from any trade.

## Groups

| Group | Rule |
| --- | --- |
| `buy_oversees` | purchase, the member oversees the company |
| `buy_other` | purchase, the member is in the snapshot and does not oversee it |
| `buy_unknown` | purchase, the member has no committee in the snapshot (left the House) or the company has no SIC code |
| `sale_oversees` | sale, the member oversees the company |
| `sale_other` | sale, the member is in the snapshot and does not oversee it |
| `sale_unknown` | sale, the member has no committee in the snapshot or the company has no SIC code |

## Contrasts

1. `buy_oversees` − `buy_other` (median matched excess at 252 days)
2. `sale_oversees` − `sale_other`

k = 6 groups + 2 contrasts = 8.

## Expected before running

No difference. Published studies of House members' trades disagree; the larger recent ones find little or no
advantage on average. If oversight mattered, `buy_oversees` would be above `buy_other` and `sale_oversees` below
`sale_other`. Reported whatever the result.

## Exclusions and caveats

* Look-ahead: the committee snapshot is from 2026-11-24; members who changed committees during 2025 are read with
  their later seats. SIC codes are today's (as in `method@1`).
* About 10 months of entries (2025-02 to 2025-11) are old enough for 12 months, so ranges will be wide.
* Many trades are by spouses or managed accounts, and amounts are ranges; every line counts once whatever its size.
* Scanned reports (2,462) are not read, so members who file on paper are missing.
