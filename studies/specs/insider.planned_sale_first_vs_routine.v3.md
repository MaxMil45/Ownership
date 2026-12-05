# Study `insider.planned_sale_first_vs_routine@3`

**Method:** `method@3` (`studies/method.v3.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-05 · **Command:** `oe study insider.planned_sale_first_vs_routine`

## What changed from `@2`

Upgrades to `method@3` (`studies/method.v3.md`): `ok_adjusted` split recovery, `M̂(t)` size bands, point-in-time `companyfacts` share counts, SPY-calendar horizons, split `no_series` and delisting counts, and `"survivors only"` labelling on Stooq.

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

Small or indistinguishable from zero; Form 144 history is still short and Stooq returns are survivors only. Reported whatever the result.
