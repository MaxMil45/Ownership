# Study `insider.buy_by_size@3`

**Method:** `method@3` (`studies/method.v3.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-05 · **Command:** `oe study insider.buy_by_size`

## What changed from `@2`

Upgrades to `method@3` (`studies/method.v3.md`): dollar value is summed strictly over rows accepted on the first report day (as first reported), alongside `ok_adjusted` split recovery, `M̂(t)` size bands, SPY-calendar horizons, split `no_series` and delisting counts, and `"survivors only"` labelling on Stooq.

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

Recovering reverse-splitters and correcting size bands is expected to reduce or eliminate any apparent edge. Reported whatever the result.
