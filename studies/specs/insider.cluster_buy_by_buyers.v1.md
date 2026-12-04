# Study `insider.cluster_buy_by_buyers@1`

**Method:** `method@1` (`studies/method.v1.md`) · **Written:** 2026-12-04, before the study was run · **Command:** `oe study insider.cluster_buy_by_buyers`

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
