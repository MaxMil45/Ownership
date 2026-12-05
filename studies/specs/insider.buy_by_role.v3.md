# Study `insider.buy_by_role@3`

**Method:** `method@3` (`studies/method.v3.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-05 · **Command:** `oe study insider.buy_by_role`

## What changed from `@2`

Upgrades to `method@3` (`studies/method.v3.md`): as-first-reported filings (`known_on` from the earliest report including superseded rows), `ok_adjusted` split recovery, `M̂(t)` unadjusted size bands, point-in-time `companyfacts` share counts, SPY-calendar horizons, split `no_series` and delisting counts, and `"survivors only"` labelling on Stooq.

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

Recovering reverse-splitters is expected to lower raw and matched medians across all groups; no robust finding is expected without a delisted-aware price source. Reported whatever the result.
