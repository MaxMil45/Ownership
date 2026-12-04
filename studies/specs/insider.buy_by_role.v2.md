# Study `insider.buy_by_role@2`

**Method:** `method@2` (`studies/method.v2.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-04, after the `@1` run and before this one · **Command:** `oe study insider.buy_by_role`

## What changed from `@1`

Only the method: `insider.buy_by_role@1` ran under `method@1` (`studies/specs/insider.buy_by_role.v1.md`) and its results were seen before this version was written. Population, groups, contrasts and k are unchanged. `method@2` adds a two-way (month × company) bootstrap, ranges only from 10 companies up, and no finding when one company holds over 20% of a group's measured cases (`studies/method.v2.md`). The `other` group was 62.6% one company family in `@1`; under the 20% rule it is expected to be reported as concentrated, not as a finding. Groups and point figures are expected to be the same as in `@1`; ranges wider. Reported whatever the result.

## Question

After an insider's open-market buy became public, did the company do better against ordinary companies of its size in the same month when the buyer was the chief executive or the chief financial officer than when the buyer was a director or a 10% owner?

## Population

One case per insider, company and transaction date with an open-market purchase (Form 4 code `P`, acquired, non-derivative, not superseded by an amendment, dated no later than the filing and at most 365 days before it): the `insider.buy` cases of the History page. `known_on` from 2015-01-01 to the price file's last day.

## Groups

The buyer's role as stated by the **earliest filing that reports the buy** (`filing_owner_role` of that accession, this owner), in this order of priority:

| Group | Rule |
| --- | --- |
| `ceo` | officer title contains "CHIEF EXECUTIVE" or the word "CEO" (case ignored) |
| `cfo` | officer title contains "CHIEF FINANCIAL" or the word "CFO" |
| `other_officer` | officer box ticked, title neither of the above |
| `director` | director box ticked, not an officer |
| `ten_percent_owner` | only the 10% owner box ticked |
| `other` | anything else, or no role row for the filing |

## Contrasts

1. `ceo` − `director` (median matched excess at 252 days)
2. `cfo` − `director`

k = 6 groups + 2 contrasts = 8.

## Expected before running

Studies of US insider trades since the 1980s mostly find officers' purchases followed by better returns than outside directors' and large holders', though not all agree and much of the effect was measured before 2000. Expected here: `ceo` and `cfo` above `director`, `ten_percent_owner` lowest; both contrasts above zero. Reported whatever the result.

## Exclusions and caveats

* Several insiders buying on one day are several cases; they share the company's result, which month resampling only partly covers.
* Titles are free text; "President" alone is `other_officer`.
* 10% owners are often funds; their buys can be part of a larger strategy (tender offers, recapitalisations).
