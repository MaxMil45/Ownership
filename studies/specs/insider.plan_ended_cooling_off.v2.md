# Study `insider.plan_ended_cooling_off@2`

**Method:** `method@2` (`studies/method.v2.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-04, after the `@1` run and before this one · **Command:** `oe study insider.plan_ended_cooling_off`

## What changed from `@1`

Only the method: `insider.plan_ended_cooling_off@1` ran under `method@1` (`studies/specs/insider.plan_ended_cooling_off.v1.md`) and its results were seen before this version was written. Population, groups, contrasts and k are unchanged. `method@2` adds a two-way (month × company) bootstrap, ranges only from 10 companies up, and no finding when one company holds over 20% of a group's measured cases (`studies/method.v2.md`). Groups and point figures are expected to be the same as in `@1`; ranges wider. In `@1` the contrast's adjusted range ended exactly at zero; with companies resampled it is expected to include zero clearly. Reported whatever the result.

## Question

After a company's report said an insider ended a Rule 10b5-1 trading plan (`insider.plan_terminated@2`), did the company do differently against ordinary companies of its size and month when the plan was ended inside its 90-day cooling-off period (before any trade under it was allowed) than when it ended later?

## Population

Every `insider.plan_terminated@2` event of the event feed, `known_on` from the first such event (2023-10) to the price file's last day.

## Groups

From the event's adoption line (`insider.plan_terminated.v2.md`, `plan_life`):

| Group | Rule output |
| --- | --- |
| `within_cooling_off` | adoption found, the plan lasted under 90 days ("within the 90-day cooling-off") |
| `after_cooling_off` | adoption found, the plan lasted 90 days or more |
| `adoption_unknown` | no adoption found for the plan |

## Contrasts

1. `within_cooling_off` − `after_cooling_off` (median matched excess at 252 days)

k = 3 groups + 1 contrast = 4.

## Expected before running

No direction is expected with confidence. Ending a plan before it could sell anything could mean the insider learned something that made selling look bad (a positive sign for the company), or simply a change of personal plans. Most plans are sale plans, so if anything `within_cooling_off` is expected above `after_cooling_off`. Reported whatever the result.

## Exclusions and caveats

* Small: about 230 events within the cooling-off in all, fewer old enough for 12 months; groups under 30 measured cases get no ranges.
* `known_on` is the 10-Q/10-K filing date, often weeks after the plan ended.
* A plan can be a purchase plan; the reports rarely say which.
