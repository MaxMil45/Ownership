# Study `fund.new_position_by_manager@1`

**Method:** `method@2` (`studies/method.v2.md`) · **Cluster:** 13F manager (filer CIK) · **Written:** 2026-12-04, before the study was run · **Command:** `oe study fund.new_position_by_manager`

## Question

After a 13F manager reported a new, material position (`fund.new_position@1`), did the company do differently
against ordinary companies of its size and month depending on the kind of manager: a focused one holding few
stocks, a middle one, or a broad one holding hundreds?

## Population

Every `fund.new_position@1` event of the event feed, `known_on` (the 13F filing date) up to the price file's last
day (13F data sets loaded from 2020).

## Manager type

The number of common-share lines (`share_type = 'SH'`, no put or call) in the 13F filing that is the event's first
receipt (`f13_holding` of that accession): the filing that made the position public, so the type is known on
`known_on`.

| Group | Rule |
| --- | --- |
| `focused` | fewer than 50 lines |
| `mid` | 50 to 499 lines |
| `broad` | 500 lines or more |

## Contrasts

1. `focused` − `broad` (median matched excess at 252 days)

k = 3 groups + 1 contrast = 4.

## Expected before running

`focused` above `broad`: a manager with few positions makes each one a larger bet ("best ideas"), while a broad
manager's new position is more often a holding added for index weight or risk. The whole family's result is on the
History page (seen before this spec); the split by manager type was not computed. Reported whatever the result.

## Exclusions and caveats

* A 13F shows quarter-end holdings filed up to 45 days later: the position may have been bought up to four and a
  half months before entry.
* `fund.new_position@1` only fires for material positions (at least 1% of the portfolio, $250M, or 2% of the
  company), which already favours bets that matter to the manager.
* Lines are counted as filed; a manager filing several share classes of one company counts each.
