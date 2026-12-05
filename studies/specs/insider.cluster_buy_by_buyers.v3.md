# Study `insider.cluster_buy_by_buyers@3`

**Method:** `method@3` (`studies/method.v3.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-05, after the `method@2` audit and before this run · **Command:** `oe study insider.cluster_buy_by_buyers`

## What changed from `@2`

1. **Cumulative point-in-time milestones:** `@1` and `@2` assigned a cluster to `3`, `4`, `5_to_9`, or `10_plus` using the final buyer count over the 10-day window, which leaked buyers who filed after `known_on` (22–41% of higher buckets). `@3` replaces mutually exclusive buckets with cumulative milestones (`ge_3`, `ge_4`, `ge_5`, `ge_10`), each entered strictly after the `k`-th distinct buyer's filing becomes public (`buyers_by_day`).
2. **Method `@3`:** split-recovered `ok_adjusted` series, unadjusted `M̂(t)` size bands, SPY-calendar horizons, SPY-calendar `old252`/`old63`, split `no_series` counts, delisting counts, and `"survivors only"` labelling on Stooq.

## Question

At the moment the `k`-th distinct insider's open-market buy in a cluster window becomes public (`k = 3, 4, 5, 10`), did higher cumulative buyer milestones precede better results against ordinary companies of the same size and month?

## Population

Every `insider.cluster_buy@1` event in `event_feed` with `known_on` from 2015-01-01 to the price file's last day, expanded to one milestone case per threshold `k` reached by `buyers_by_day`, dated on the exact day the `k`-th distinct buyer became public.

## Groups

| Group | Milestone (known on entry) |
| --- | --- |
| `ge_3` | At least 3 distinct buyers known |
| `ge_4` | At least 4 distinct buyers known |
| `ge_5` | At least 5 distinct buyers known |
| `ge_10` | At least 10 distinct buyers known |

## Contrasts

1. `ge_5` − `ge_3` (median matched excess at 252 days)

k = 4 groups + 1 contrast = 5.

## Expected before running

Once post-entry buyers and reverse-split exclusions are removed, any difference between `ge_5` and `ge_3` is expected to be modest or indistinguishable from zero. Reported whatever the result.

## Exclusions and caveats

* A cluster reaching 5 buyers contributes one case to `ge_3` (entered after buyer 3), one to `ge_4` (after buyer 4), and one to `ge_5` (after buyer 5); the two-way (month × company) bootstrap accounts for company-level dependence across milestones.
* Results on Stooq prices are **survivors only**.
