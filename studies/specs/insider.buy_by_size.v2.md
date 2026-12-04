# Study `insider.buy_by_size@2`

**Method:** `method@2` (`studies/method.v2.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-04, after the `@1` run and before this one · **Command:** `oe study insider.buy_by_size`

## What changed from `@1`

Only the method: `insider.buy_by_size@1` ran under `method@1` (`studies/specs/insider.buy_by_size.v1.md`) and its results were seen before this version was written. Population, groups, contrasts and k are unchanged. `method@2` adds a two-way (month × company) bootstrap, ranges only from 10 companies up, and no finding when one company holds over 20% of a group's measured cases (`studies/method.v2.md`). Groups and point figures are expected to be the same as in `@1`; ranges wider (several buys by one insider in one company now count together through the company cluster). In `@1` `1m_plus` was a finding; whether it survives the wider ranges is open. Reported whatever the result.

## Question

After an insider's open-market buy became public, did larger buys (in dollars) come before better results against ordinary companies of the same size and month than small ones?

## Population

The same cases as `insider.buy_by_role@1`: insider open-market buy days, `known_on` from 2015-01-01.

## Groups

The day's dollar value (shares × price summed over the day's purchase lines with a plausible price, as on the History page):

| Group | Value |
| --- | --- |
| `under_25k` | under $25,000 |
| `25k_100k` | $25,000 to under $100,000 |
| `100k_1m` | $100,000 to under $1,000,000 |
| `1m_plus` | $1,000,000 and over |
| `unknown` | no line with a plausible price |

## Contrasts

1. `1m_plus` − `under_25k` (median matched excess at 252 days)

k = 5 groups + 1 contrast = 6.

## Expected before running

A buy that is large for the buyer says more than a token purchase, so larger buys are expected to come before better results: `1m_plus` above `under_25k`. But dollar size is not size relative to the buyer's wealth, and large buys happen more often at larger companies (the size band takes some of that out). Reported whatever the result.

## Exclusions and caveats

* Very large buys are often 10% owners (funds) buying in private placements reported as code `P`.
* Same as `insider.buy_by_role@1`: one day of several insiders is several cases.
