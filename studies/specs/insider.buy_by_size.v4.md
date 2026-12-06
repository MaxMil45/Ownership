# Study `insider.buy_by_size@4`

**Method:** `method@4` (`studies/method.v4.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-06, before the study was run under `method@4` · **Command:** `oe study insider.buy_by_size`

## What changed from `@3`

Upgrades to `method@4` (`studies/method.v4.md`): the same cases, groups, contrasts and point figures as `@3`, plus a survivorship sensitivity at 252 days: the cases whose issuer was delisted within 365 days and that have no price are given an assumed return of -100%, -30% and 0% in turn, and the figures are recomputed each time. A scenario never creates a finding; a finding of the base figure stands only if it holds in all three.

## Question

After an insider's open-market buy became public (as first reported), did larger dollar purchases precede better results against ordinary companies of the same size and month?

## Population

One case per insider, company and transaction date with an open-market purchase, as first reported, `known_on` from 2015-01-01 to the price file's last day.

## Groups

`under_25k`, `25k_100k`, `100k_1m`, `1m_plus`, `unknown`.

## Contrasts

1. `1m_plus` − `under_25k` (median matched excess at 252 days)

k = 5 groups + 1 contrast = 6.

## Expected before running

The sensitivity is expected to widen ranges and move medians down under `-100%` and `-30%`, and to leave a group's reading unchanged where delisted cases are few. Recovering reverse-splitters and correcting size bands is expected to reduce or eliminate any apparent edge. Reported whatever the result.
