# Gate 4 review sheet

Roadmap Gate 4 (Phase 4, evidence studies): *each study runs from one command on a fresh ledger and the same price file with the same result; method and caveats reviewed by the maintainer; no figure without its count and range.*

The first part is checked by the program. The second part is the maintainer's: it cannot be ticked by anyone else. This sheet says what to look at and how.

Study results stay local (ADR 0003: they are computed from your own price file). This sheet therefore holds no figures, only how to get them.

## 1. Reproduces (checked by the program)

```powershell
& $oe study verify          # every study, or: & $oe study verify insider.buy_by_role@3
```

It recomputes each study with the draws and seed of its stored run and compares every figure and the number of cases with what was stored. Nothing is written. One line per study:

| Line | Meaning |
| --- | --- |
| `same` | Same ledger, prices and spec: every figure and the case count are identical. |
| `not compared` | The ledger or the price file moved since the stored run. Run `oe study <id>` and verify again. Not a failure. |
| `FAIL: never run` | The study has no stored run. |
| `FAIL: the spec changed` | The spec text no longer matches the stored run. A changed spec is a new version. |
| `FAIL: n difference(s)` | Same inputs, different result: a determinism bug. Lines show the first differences. |

The command exits with an error if any study fails. A database test (`studies_use_only_roles_and_share_counts_known_when_the_case_became_public`) checks each of the five states, and the studies' own point-in-time checks run in `future_mutation_invariance_gate`.

"Fresh ledger" means: `oe db-migrate`, load the filings, `oe prices-import <your Stooq folder>`, `oe outcomes-build`, `oe study all`, then `oe study verify`. The steps are in `docs/how-to-run.md`.

## 2. No figure without its count and range (checked by the program)

Every row of a report and of `figures.csv` carries its population, every survivorship count (not in file, mismatch, unchecked, no ticker, no entry, too recent, ended, delisted) and the measured count. A range is shown whenever there are at least 30 measured cases from at least 10 clusters; otherwise the row says `too few to read`. A unit test (`every_figure_shows_its_count_and_a_range_or_the_reason_for_none`) checks both cases, and that a report names the method file of its own version.

## 3. Method and caveats (the maintainer)

Read, in this order, and decide whether each is acceptable:

1. `studies/method.v1.md`, `method.v2.md`, `method.v3.md`: each says what it changes. `method@3` came from the audit that found five biases in `@1` and `@2`.
2. The eight latest specs in `studies/specs/` (question, population, groups, what was expected before running).
3. One report per study in `data/studies/<name>.v<N>/report.md` and the Studies page: counts, ranges, the survivorship counts, the concentration table.

Questions to answer:

* **Survivors only.** Stooq's file leaves out delisted companies, so every return figure describes survivors. The reports say so, and delisted cases are counted (Form 25, Form 15, 8-K Items 3.01 and 1.03 within 365 days) but have no return. Is that acceptable for "history, not advice", or must a delisting-return sensitivity (Shumway) come first? (Built 2026-12-06, `method@4`, ADR 0015 addendum 4: each report and the Studies page show the figures under assumed returns of -100%, -30% and 0% for delisted cases; the label stays, since the sensitivity bounds the delisted cases and does not replace a price source that includes them. Run the `@4` versions and read the "Survivorship sensitivity" section before deciding.)
* **Share of cases not measured.** Many cases have no price series (company not in the file). Read the `no series` column per group.
* **Wide ranges are not "no effect".** All eight studies find nothing the adjusted ranges can separate from chance. With short histories (13D from 2024-12, Form 144 from 2023, committees from 2025-02) that is what to expect. The reports and the page say "within chance", never "no effect".
* **Concentration.** Groups led by one company, member or manager are marked and cannot be findings (20% rule). Is 20% right?
* **Bonferroni.** The adjusted range uses 1 - 0.05/k over each study's groups and contrasts only, not over all eight studies. Is that the right family?
* **Multiple versions.** `@1`, `@2` and `@3` runs are all kept. Which should the app show first? (Today: the latest.)

## 4. Rule review (written, for you to accept or reject)

See ADR 0015 addendum 3. In short: no study found a difference its adjusted range could separate from chance, so no event rule changes; the first/routine flag, the cooling-off flag, the cluster size and the Item 4 groups stay as descriptive context.

When you have decided, tick Gate 4 in `ROADMAP.md` yourself.
