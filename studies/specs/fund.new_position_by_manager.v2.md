# Study `fund.new_position_by_manager@2`

**Method:** `method@3` (`studies/method.v3.md`) · **Cluster:** manager (filer CIK) · **Written:** 2026-12-05 · **Command:** `oe study fund.new_position_by_manager`

## What changed from `@1`

Upgrades to `method@3` (`studies/method.v3.md`): `ok_adjusted` split recovery, `M̂(t)` size bands, point-in-time `companyfacts` share counts, SPY-calendar horizons, split `no_series` and delisting counts, and `"survivors only"` labelling on Stooq.

## Question

After a large new Form 13F equity position became public, did focused managers (< 50 positions) precede different results than broad managers (500+ positions) against ordinary companies of the same size and month?

## Population

Every `fund.new_position@1` event in `event_feed`, `known_on` up to the price file's last day.

## Groups

`focused`, `mid`, `broad`.

## Contrasts

1. `focused` − `broad` (median matched excess at 252 days)

k = 3 groups + 1 contrast = 4.

## Expected before running

Modest or indistinguishable from zero after correcting size bands and split exclusions; Stooq returns are survivors only. Reported whatever the result.
