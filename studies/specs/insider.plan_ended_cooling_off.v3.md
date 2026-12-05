# Study `insider.plan_ended_cooling_off@3`

**Method:** `method@3` (`studies/method.v3.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-05 · **Command:** `oe study insider.plan_ended_cooling_off`

## What changed from `@2`

Upgrades to `method@3` (`studies/method.v3.md`): `ok_adjusted` split recovery, `M̂(t)` size bands, point-in-time `companyfacts` share counts, SPY-calendar horizons, split `no_series` and delisting counts, and `"survivors only"` labelling on Stooq.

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

Indistinguishable from zero given small sample size and survivors-only Stooq prices. Reported whatever the result.
