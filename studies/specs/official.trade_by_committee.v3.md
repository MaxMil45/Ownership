# Study `official.trade_by_committee@3`

**Method:** `method@4` (`studies/method.v4.md`) · **Cluster:** member (Bioguide id) · **Written:** 2026-12-06, before the study was run under `method@4` · **Command:** `oe study official.trade_by_committee`

## What changed from `@2`

Upgrades to `method@4` (`studies/method.v4.md`): the same cases, groups, contrasts and point figures as `@2`, plus a survivorship sensitivity at 252 days: the cases whose issuer was delisted within 365 days and that have no price are given an assumed return of -100%, -30% and 0% in turn, and the figures are recomputed each time. A scenario never creates a finding; a finding of the base figure stands only if it holds in all three.

## Question

After a US House member's Periodic Transaction Report became public (from 2025-02-01), did trades in industries overseen by the member's committee precede different results than other trades?

## Population

Every linked House PTR purchase or sale from 2025-02-01 to the price file's last day.

## Groups

`buy_oversees`, `buy_other`, `buy_unknown`, `sale_oversees`, `sale_other`, `sale_unknown`.

## Contrasts

1. `buy_oversees` − `buy_other`
2. `sale_oversees` − `sale_other`

k = 6 groups + 2 contrasts = 8.

## Expected before running

The sensitivity is expected to widen ranges and move medians down under `-100%` and `-30%`, and to leave a group's reading unchanged where delisted cases are few. Indistinguishable from zero; House PTR coverage is recent and Stooq returns are survivors only. Reported whatever the result.
