# Study `insider.plan_ended_cooling_off@4`

**Method:** `method@4` (`studies/method.v4.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-06, before the study was run under `method@4` · **Command:** `oe study insider.plan_ended_cooling_off`

## What changed from `@3`

Upgrades to `method@4` (`studies/method.v4.md`): the same cases, groups, contrasts and point figures as `@3`, plus a survivorship sensitivity at 252 days: the cases whose issuer was delisted within 365 days and that have no price are given an assumed return of -100%, -30% and 0% in turn, and the figures are recomputed each time. A scenario never creates a finding; a finding of the base figure stands only if it holds in all three.

## Question

After a Rule 10b5-1 trading plan termination became public in a 10-Q/10-K, did terminations within the 90-day cooling-off period precede different results than terminations after the cooling-off period?

## Population

Every `insider.plan_terminated@2` event in `event_feed`, `known_on` up to the price file's last day.

## Groups

`within_cooling_off`, `after_cooling_off`, `adoption_unknown`.

## Contrasts

1. `within_cooling_off` − `after_cooling_off` (median matched excess at 252 days)

k = 3 groups + 1 contrast = 4.

## Expected before running

The sensitivity is expected to widen ranges and move medians down under `-100%` and `-30%`, and to leave a group's reading unchanged where delisted cases are few. Indistinguishable from zero given small sample size and survivors-only Stooq prices. Reported whatever the result.
