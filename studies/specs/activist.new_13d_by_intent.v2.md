# Study `activist.new_13d_by_intent@2`

**Method:** `method@3` (`studies/method.v3.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-05 · **Command:** `oe study activist.new_13d_by_intent`

## What changed from `@1`

Upgrades to `method@3` (`studies/method.v3.md`): `ok_adjusted` split recovery, `M̂(t)` size bands, point-in-time `companyfacts` share counts, SPY-calendar horizons, split `no_series` and delisting counts, and `"survivors only"` labelling on Stooq.

## Question

After a new Schedule 13D became public, did filings stating active engagement intent in Item 4 precede different results than investment-only filings against ordinary companies of the same size and month?

## Population

Every `activist.new_13d@1` event in `event_feed`, `known_on` up to the price file's last day.

## Groups

`engagement`, `deal_or_placement`, `insider_or_controller`, `investment_only`, `no_text`.

## Contrasts

1. `engagement` − `investment_only` (median matched excess at 252 days)

k = 5 groups + 1 contrast = 6.

## Expected before running

Modest or indistinguishable from zero once reverse-splitters are recovered and size bands use `M̂(t)`; Stooq returns are survivors only. Reported whatever the result.
