# Study `insider.cluster_buy_by_buyers@2`

**Method:** `method@2` (`studies/method.v2.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-04, after the `@1` run and before this one · **Command:** `oe study insider.cluster_buy_by_buyers`

## What changed from `@1`

Only the method: `insider.cluster_buy_by_buyers@1` ran under `method@1` (`studies/specs/insider.cluster_buy_by_buyers.v1.md`) and its results were seen before this version was written. Population, groups, contrasts and k are unchanged. `method@2` adds a two-way (month × company) bootstrap, ranges only from 10 companies up, and no finding when one company holds over 20% of a group's measured cases (`studies/method.v2.md`). Groups and point figures are expected to be the same as in `@1`; ranges wider. In `@1` no group was a finding, `10_plus` was the closest. Reported whatever the result.

## Question

After a cluster buy (several insiders of one company buying within a short window, `insider.cluster_buy@1`) became public, did clusters with more buyers come before better results against ordinary companies of the same size and month?

## Population

Every `insider.cluster_buy` event of the event feed (ledger mode, `oe events-build`), `known_on` from 2015-01-01.

## Groups

Number of distinct insiders in the event (`people` of the event):

| Group | Buyers |
| --- | --- |
| `3` | 3 |
| `4` | 4 |
| `5_to_9` | 5 to 9 |
| `10_plus` | 10 or more |

## Contrasts

1. `5_to_9` − `3` (median matched excess at 252 days)

k = 4 groups + 1 contrast = 5.

## Expected before running

More insiders agreeing is expected to say more: `4` and `5_to_9` above `3`, the contrast above zero. `10_plus` is expected to be different in kind: ten or more insiders buying together is usually an organised purchase (directed shares in an offering, a plan for employees), not independent decisions, so no direction is expected for it. Reported whatever the result.

## Exclusions and caveats

* The rule's routine-buyer filter and thresholds are those of `insider.cluster_buy@1`; the study does not change them.
* The whole-family result (all cluster buys) was visible on the History page before this spec was written; the split by buyers was not.
