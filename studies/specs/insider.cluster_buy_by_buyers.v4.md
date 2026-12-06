# Study `insider.cluster_buy_by_buyers@4`

**Method:** `method@4` (`studies/method.v4.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-06, before the study was run under `method@4` · **Command:** `oe study insider.cluster_buy_by_buyers`

## What changed from `@3`

Upgrades to `method@4` (`studies/method.v4.md`): the same cases, groups, contrasts and point figures as `@3`, plus a survivorship sensitivity at 252 days: the cases whose issuer was delisted within 365 days and that have no price are given an assumed return of -100%, -30% and 0% in turn, and the figures are recomputed each time. A scenario never creates a finding; a finding of the base figure stands only if it holds in all three.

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

The sensitivity is expected to widen ranges and move medians down under `-100%` and `-30%`, and to leave a group's reading unchanged where delisted cases are few. Once post-entry buyers and reverse-split exclusions are removed, any difference between `ge_5` and `ge_3` is expected to be modest or indistinguishable from zero. Reported whatever the result.

## Exclusions and caveats

* A cluster reaching 5 buyers contributes one case to `ge_3` (entered after buyer 3), one to `ge_4` (after buyer 4), and one to `ge_5` (after buyer 5); the two-way (month × company) bootstrap accounts for company-level dependence across milestones.
* Results on Stooq prices are **survivors only**.
