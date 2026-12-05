# Study `official.trade_by_committee@2`

**Method:** `method@3` (`studies/method.v3.md`) · **Cluster:** member (Bioguide id) · **Written:** 2026-12-05 · **Command:** `oe study official.trade_by_committee`

## What changed from `@1`

Upgrades to `method@3` (`studies/method.v3.md`): `ok_adjusted` split recovery, `M̂(t)` size bands, point-in-time `companyfacts` share counts, SPY-calendar horizons, split `no_series` and delisting counts, and `"survivors only"` labelling on Stooq.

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

Indistinguishable from zero; House PTR coverage is recent and Stooq returns are survivors only. Reported whatever the result.
