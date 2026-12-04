# Study `insider.planned_sale_first_vs_routine@2`

**Method:** `method@2` (`studies/method.v2.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-04, after the `@1` run and before this one · **Command:** `oe study insider.planned_sale_first_vs_routine`

## What changed from `@1`

Only the method: `insider.planned_sale_first_vs_routine@1` ran under `method@1` (`studies/specs/insider.planned_sale_first_vs_routine.v1.md`) and its results were seen before this version was written. Population, groups, contrasts and k are unchanged. `method@2` adds a two-way (month × company) bootstrap, ranges only from 10 companies up, and no finding when one company holds over 20% of a group's measured cases (`studies/method.v2.md`). Groups and point figures are expected to be the same as in `@1`; ranges wider. No finding was found in `@1`. Reported whatever the result.

## Question

After a large planned insider sale (Form 144, `insider.planned_sale@2`) became public, did the company do worse against ordinary companies of its size and month when it was the seller's first notice for that company in a year than when the seller files routinely?

## Population

Every `insider.planned_sale@2` event of the event feed with `known_on` from **2024-04-01** (the first month with a full year of Form 144 history before it; earlier notices look like firsts too often) to the price file's last day.

## Groups

The seller's history as the rule states it (its headline marker, `insider.planned_sale.v2.md`):

| Group | Rule output |
| --- | --- |
| `first_in_year` | "(first in a year)": no earlier original notice for this company in the 365 days before |
| `some_history` | neither marker: earlier notices in 1 to 5 of the past 12 months |
| `routine` | "(routine seller)": notices in 6 or more of the past 12 months |

## Contrasts

1. `first_in_year` − `routine` (median matched excess at 252 days)

k = 3 groups + 1 contrast = 4.

## Expected before running

Routine sales (most under Rule 10b5-1 plans) are expected to say little about the company; a seller's first sale in a year is more likely a decision. Expected: `first_in_year` below `routine`, the contrast below zero. Reported whatever the result.

## Exclusions and caveats

* Only about 19 months of entries are old enough for a 12-month result (April 2024 to about November 2025), so month resampling has few months to draw from and the ranges will be wide.
* A Form 144 is a notice of a planned sale; the sale itself may not happen.
* Seller names are matched by letters and digits within a company (the rule's limitation).
