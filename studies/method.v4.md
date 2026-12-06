# Study method `method@4`

**Status:** written 2026-12-06, before any study was run under it. Everything not changed here is inherited from `method@3` (`studies/method.v3.md`), `method@2` and `method@1`. Earlier runs stay as run. The point figures of a study under `method@4` are identical to its `method@3` twin; only a sensitivity section is added.

## Why a new version

Stooq's file has no delisted securities, so a company that disappeared after a filing has no price series and its case is counted but has no return (`method@3` counts them: `no_series`, and `delisted` for those with a Form 25, Form 15 or 8-K Item 3.01 or 1.03 within 365 days after `known_on`). Every return figure therefore describes survivors, and is labelled so. A count does not say how much the answer could move. `method@4` asks that: what would each figure be if the delisted cases had a return, under three stated assumptions?

## The sensitivity

For each study, at the primary horizon (252 trading days) only, three scenarios:

| Scenario | Assumed return from entry to day 252 for a delisted case with no price |
| --- | --- |
| `-100%` | the whole position is lost |
| `-30%` | Shumway's (1997) average for a performance-related delisting |
| `0%` | the position is flat |

**Which cases.** A case that is not measured at 252 days, whose issuer filed a Form 25, Form 15 or 8-K Item 3.01 or 1.03 within 365 days after `known_on` (the `delisted` count of `method@3`), and whose SPY horizon is complete (the SPY calendar has a day 252 trading days after the case's entry). Cases that are not measured for another reason (no entry yet, too recent, a company that is simply not in the file) stay out, as in `method@3`.

**Entry and benchmark.** There is no price series, so the entry day is the first SPY close after `known_on` (the same rule as every other case, on SPY's calendar); the case's month is that day's month; its excess return is the assumed return minus SPY's return from that entry to 252 SPY trading days later.

**Yardstick.** No size band is known without a price, so the case is matched on its entry month alone, with the median of all ordinary companies of that month (the cell `method@1` already uses when the band is `unknown`). Its matched excess is the assumed excess return minus that median.

**Everything else is the same.** Cluster (company, member or manager), the month-and-cluster bootstrap, 2,000 draws, the seed of the study id, the number of comparisons `k` and the adjusted range, the 30-case and 10-cluster minimum for a range, and the 20% concentration rule. Each scenario is computed as its own full set of figures, groups and contrasts, from the same cases plus the assumed ones.

## Reading rule

A scenario figure is a robustness check. It can never create a finding by itself, and the reports and the Studies page do not call it one. Instead, for every group and contrast:

* a finding of the base figure **stands** only if the adjusted range also leaves out zero, on the same side, in all three scenarios;
* when a scenario's adjusted range leaves out zero where the base figure's does not, or the other way round, the line is marked `sensitive to delistings`.

The reports say how many cases each scenario added to each group (the measured count of the scenario minus the base measured count).

## What this does not do

* A delisting is not always a loss: many are acquisitions at a premium, so `0%` is not an upper bound. The three scenarios bound the downside the survivors-only file hides; they are not a model of what happened to each company.
* The assumed return is for the whole 252-day horizon and is not time-weighted.
* A company that is not in the file and did not delist stays unmeasured. The `not in file` counts remain the larger part of the unmeasured cases.
* Stooq stays "survivors only". The sensitivity does not make a figure unbiased; it shows how much the delisted cases could move it.
