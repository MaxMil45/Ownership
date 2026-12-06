# Study `insider.planned_sale_first_vs_routine@4`

**Method:** `method@4` (`studies/method.v4.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-06, before the study was run under `method@4` · **Command:** `oe study insider.planned_sale_first_vs_routine`

## What changed from `@3`

Upgrades to `method@4` (`studies/method.v4.md`): the same cases, groups, contrasts and point figures as `@3`, plus a survivorship sensitivity at 252 days: the cases whose issuer was delisted within 365 days and that have no price are given an assumed return of -100%, -30% and 0% in turn, and the figures are recomputed each time. A scenario never creates a finding; a finding of the base figure stands only if it holds in all three.

## Question

After a large Form 144 planned sale notice became public, did first-time sellers in a year precede weaker returns than routine sellers against ordinary companies of the same size and month?

## Population

Every `insider.planned_sale@2` event in `event_feed`, `known_on` from 2024-04-01 to the price file's last day.

## Groups

`first_in_year`, `some_history`, `routine`.

## Contrasts

1. `first_in_year` − `routine` (median matched excess at 252 days)

k = 3 groups + 1 contrast = 4.

## Expected before running

The sensitivity is expected to widen ranges and move medians down under `-100%` and `-30%`, and to leave a group's reading unchanged where delisted cases are few. Small or indistinguishable from zero; Form 144 history is still short and Stooq returns are survivors only. Reported whatever the result.
