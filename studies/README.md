# Evidence studies

What happened after kinds of filings, measured the same way every time (roadmap Phase 4). History, not advice. Estimates built on these studies live in `models/` (ADR 0016) and are never trade signals.

* `method.v1.md`: the common method (entry, measures, yardsticks, ranges, survivorship counts).
* `method.v2.md`: `method@1` plus a company-level (or member/manager-level) guard: a two-way bootstrap by month and cluster, and no finding when one cluster holds over 20% of a group. Written after the first five `method@1` runs (ADR 0015); the `@1` studies stay as run.
* `method.v3.md`: `method@2` plus unadjusted-price size bands (`price_adjustment` + `M̂(t)`), SPY-calendar horizons, delisting tracking (Form 25/15 and 8-K 3.01/1.03), split `no_series` counts, as-first-reported filings, point-in-time `companyfacts` share counts, and cumulative cluster-buy milestones.
* `method.v4.md`: `method@3` plus a survivorship sensitivity at 252 days: delisted cases with no price get an assumed return of -100%, -30% and 0%; a scenario never creates a finding (ADR 0015 addendum 4).
* `specs/<name>.v<N>.md`: one study each (question, population, groups, contrasts, what was expected before running). Versioned like event rules: a changed spec is a new version.
* Specs are committed before their study is first run; results stay local (`data/studies/`, the database), because they are computed from the user's own price file (ADR 0003).

Run one with `oe study <name>`; `oe study --list` lists them; `oe study verify` recomputes them and compares with the stored runs (`docs/gate4-review.md`).
