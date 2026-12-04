# Study method `method@2`

**Status:** written 2026-12-04, after the first five `method@1` runs and before any `method@2` study was run.
`method@2` is `method@1` (`studies/method.v1.md`) with the three changes below; everything not named here
(cases and entry, measures, yardstick cells, horizons, the survivorship counts, known look-ahead, results) is
unchanged and read from `method.v1.md`. The `@1` studies stay as they were run.

## Why a new version

The first `method@1` runs showed that resampling by entry month keeps a month's cases together but not one
company's: in `insider.buy_by_role@1` one company family made 62.6% of a group's cases, so the group's figure and
its range described that family (ADR 0015). The same can happen with one member of Congress who trades often, or
one 13F manager that opens many positions. `method@2` guards against it.

## Change 1: each study names its cluster

Every `method@2` spec names a **cluster**: the unit whose cases are not independent of each other besides their
month. The default is the **company** (issuer CIK). A spec may name another unit (a member of Congress by Bioguide
id, a 13F manager by CIK) when that is the unit that repeats. A case without a cluster key is its own cluster.

## Change 2: two-way bootstrap (month × cluster)

Ranges are bootstrap percentile ranges where each draw picks, independently and with replacement, as many entry
months as the study has and as many clusters as the study has. A case's weight in the draw is
(times its month was picked) × (times its cluster was picked); figures of the draw are the weighted median and the
weighted share above zero. With every weight 1 they are the plain median and share. The point figures (the median
and share of all cases) are unchanged. Draws (2,000), the seed (FNV-1a of the study id), the 95% and adjusted
(1 − 0.05/k) ranges and k are as in `method@1`; month and cluster picks come from the same seeded generator.

## Change 3: concentration is part of the rule

For every group the report states the measured cases, the number of distinct clusters among them and the largest
cluster's share of them.

* Ranges need at least 30 measured cases **and** at least 10 distinct clusters; otherwise "too few to read".
* A **finding** needs the adjusted range to leave out zero **and** the largest cluster to hold at most 20% of the
  group's measured cases (for a contrast: of each of its two groups). A figure whose adjusted range leaves out
  zero but fails the 20% test is reported as "concentrated", not as a finding.
