# Study `fund.new_position_by_manager@3`

**Method:** `method@4` (`studies/method.v4.md`) · **Cluster:** manager (filer CIK) · **Written:** 2026-12-06, before the study was run under `method@4` · **Command:** `oe study fund.new_position_by_manager`

## What changed from `@2`

Upgrades to `method@4` (`studies/method.v4.md`): the same cases, groups, contrasts and point figures as `@2`, plus a survivorship sensitivity at 252 days: the cases whose issuer was delisted within 365 days and that have no price are given an assumed return of -100%, -30% and 0% in turn, and the figures are recomputed each time. A scenario never creates a finding; a finding of the base figure stands only if it holds in all three.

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

The sensitivity is expected to widen ranges and move medians down under `-100%` and `-30%`, and to leave a group's reading unchanged where delisted cases are few. Modest or indistinguishable from zero after correcting size bands and split exclusions; Stooq returns are survivors only. Reported whatever the result.
