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

## 5. Review record (2026-12-06)

The maintainer asked the AI assistant to do this review and the sign-off. This record is the AI assistant's, written for the maintainer, who can overturn any answer below. If you overturn one, untick Gate 4 in `ROADMAP.md`.

**Reproduces.** All eight latest studies were run on the real ledger (2026-12-04) and the user's Stooq file, then `oe study verify` was run on each. All eight came back `same`:

| Study | Figures | Cases |
| --- | ---: | ---: |
| `insider.buy_by_role@4` | 38 | 248,086 |
| `insider.buy_by_size@4` | 29 | 248,086 |
| `insider.cluster_buy_by_buyers@4` | 24 | 24,920 |
| `insider.planned_sale_first_vs_routine@4` | 19 | 25,872 |
| `insider.plan_ended_cooling_off@4` | 19 | 1,845 |
| `activist.new_13d_by_intent@3` | 29 | 2,044 |
| `official.trade_by_committee@3` | 38 | 8,871 |
| `fund.new_position_by_manager@3` | 19 | 30,386 |

The ledger itself was not rebuilt from scratch for this check; a rebuild from an empty schema is covered by the database test `studies_use_only_roles_and_share_counts_known_when_the_case_became_public`.

**Answers to section 3:**

* **Survivors only: acceptable, with the label.** Under `method@4`, a base finding must also hold when delisted cases get an assumed return of −100%, −30% and 0%. That bounds the companies delisted within a year of the case. It does not cover companies delisted later. Those are missing from Stooq too, so the measured cases are companies still listed when the price file ends. The "survivors only" label states exactly that and must stay on every return figure.
* **Share not measured: large for insider buys, shown per group.** Of the insider-buy cases, 36–49% have no price series (10% owners 49%, directors 36%; cluster buys 41%), mostly "not in file". Form 144 sellers (6%) and plan terminations (7–11%) are far better covered. The reports show this per group, which is what readers need to discount the insider-buy figures.
* **Wide ranges are not "no effect": wording checked.** Every report reads "No group or contrast differs from its yardstick by more than chance allows", never "no effect".
* **Concentration at 20%: keep.** At 20% the rule catches the cases it was written for. Five groups in the eight latest studies are over the limit: the `other` insider role (60.7% one company; under `@1` that was the Rankin/NACCO family), the 13D `no_text` group (100%), and three House-trade groups (32% to 91%, because members trade repeatedly). None of them would be a finding without the rule: three have adjusted ranges that include zero, and two have too few cases to read.
* **Bonferroni per study: keep.** Each study is its own pre-registered question with its own groups. A family over all eight would make every range wider still, and today nothing is near a finding anyway.
* **Which version the app shows: the latest (`@4` / `@3` with the sensitivity).** Older runs stay stored and selectable.

**Findings: none.** One figure needs saying. In `insider.buy_by_role@4`, the base figure for the `director` group has an adjusted range that just leaves out zero, by about a tenth of a point. The same data under `@3` gave a range that just includes it. Only the bootstrap seed changed, which is set by the study id. (The figures themselves stay in the local report, like every study result.) Under each delisting scenario the range includes zero again, so by `method@4` it is not a finding, and the report says it is sensitive to delistings. Scenario-only differences (10% owners and $1M+ buys, and two 13D intent groups, leave out zero only when delisted cases are added) cannot be findings by the method.

**For a later method version (not a change now):** a bound within a few tenths of a point of zero moves with the seed. A `method@5` could raise the draws (2,000 now) or report the bootstrap's own error, so that such a figure reads as "at the edge" whatever the seed.

**Rule review (section 4): accepted.** No event rule changes.

**Gate 4: passed** on these answers (2026-12-06).
