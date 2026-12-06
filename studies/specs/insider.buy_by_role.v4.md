# Study `insider.buy_by_role@4`

**Method:** `method@4` (`studies/method.v4.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-06, before the study was run under `method@4` · **Command:** `oe study insider.buy_by_role`

## What changed from `@3`

Upgrades to `method@4` (`studies/method.v4.md`): the same cases, groups, contrasts and point figures as `@3`, plus a survivorship sensitivity at 252 days: the cases whose issuer was delisted within 365 days and that have no price are given an assumed return of -100%, -30% and 0% in turn, and the figures are recomputed each time. A scenario never creates a finding; a finding of the base figure stands only if it holds in all three.

## Question

After an insider's open-market buy became public (as first reported), did the company do better against ordinary companies of its size in the same month when the buyer was the CEO or CFO than when the buyer was a director or 10% owner?

## Population

One case per insider, company and transaction date with an open-market purchase (Form 4 code `P`, acquired, non-derivative, dated no later than the filing and at most 365 days before it), as first reported. `known_on` from 2015-01-01 to the price file's last day.

## Groups

`ceo`, `cfo`, `other_officer`, `director`, `ten_percent_owner`, `other` (same priority rules as `@2`).

## Contrasts

1. `ceo` − `director` (median matched excess at 252 days)
2. `cfo` − `director`

k = 6 groups + 2 contrasts = 8.

## Expected before running

The sensitivity is expected to widen ranges and move medians down under `-100%` and `-30%`, and to leave a group's reading unchanged where delisted cases are few. Recovering reverse-splitters is expected to lower raw and matched medians across all groups; no robust finding is expected without a delisted-aware price source. Reported whatever the result.
