# Study `activist.new_13d_by_intent@3`

**Method:** `method@4` (`studies/method.v4.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-06, before the study was run under `method@4` · **Command:** `oe study activist.new_13d_by_intent`

## What changed from `@2`

Upgrades to `method@4` (`studies/method.v4.md`): the same cases, groups, contrasts and point figures as `@2`, plus a survivorship sensitivity at 252 days: the cases whose issuer was delisted within 365 days and that have no price are given an assumed return of -100%, -30% and 0% in turn, and the figures are recomputed each time. A scenario never creates a finding; a finding of the base figure stands only if it holds in all three.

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

The sensitivity is expected to widen ranges and move medians down under `-100%` and `-30%`, and to leave a group's reading unchanged where delisted cases are few. Modest or indistinguishable from zero once reverse-splitters are recovered and size bands use `M̂(t)`; Stooq returns are survivors only. Reported whatever the result.
