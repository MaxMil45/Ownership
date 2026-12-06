# ADR 0015: Evidence studies

**Status:** accepted (2026-12-04). Roadmap Phase 4. Method: [`studies/method.v1.md`](../../studies/method.v1.md);
specs: [`studies/specs/`](../../studies/specs/).

## Context

The History page (2026-11-25) shows what happened after each kind of filing, family by family, against SPY and
a yardstick of ordinary months. Phase 4 asks finer questions (is a CEO's buy different from a director's?), and
finer questions bring the usual ways to fool oneself: choosing the split after seeing the numbers, many
comparisons, cases that share a market month, companies that vanish from the price file, and data that was not
known on the day. Studies must stay history, never signals or advice (ADR 0003: prices are the user's own and
nothing priced is published).

## Decision

* **Written before run.** A study is a spec (`studies/specs/<name>.v<N>.md`: question, population, groups,
  contrasts, k, what was expected) under a shared method (`studies/method.v1.md`). Both were committed and pushed
  (`92842d0`) before any study code existed. A spec or method changed after its first run is a new version; the
  run records the study id, the method and the SHA-256 of the spec text compiled into `oe` (line endings
  normalised).
* **One measure, matched.** Primary: the median *matched excess* at 252 trading days: the case's return against
  SPY minus the median of `baseline.any_month` rows of the same entry month and company-size band (shares
  outstanding known 30 days to 15 months before the case × close at entry). Secondary: share beating the cell,
  vs SPY, raw return, 63 days, sector-matched (SIC division).
* **Ranges that respect time and count.** Bootstrap by entry month (2,000 draws, seeded from the study id), a
  95% range and an adjusted range at 1 − 0.05/k (k = groups + contrasts). A finding is claimed only when the
  adjusted range leaves out zero; groups under 30 measured cases get no ranges.
* **Counted, never dropped.** Every group reports population, no price series, no entry, too recent, ended
  (old enough but no close at 12 months, with their 3-month result) and measured.
* **Point-in-time.** Entry is the first close after `known_on`. Insider roles come from the earliest filing that
  reported the buy; share counts must predate `known_on` by 30 days; the event rules' own history reads only
  earlier days. A database test (`studies_use_only_roles_and_share_counts_known_when_the_case_became_public`)
  files a later CEO title and a too-recent share count and checks neither is used. Known look-ahead (today's SIC
  codes, the series check) is listed in the method. Registry links are not used by `method@1`.
* **Code.** `oe_store::study` (pure statistics: `Yardstick`, `compute_figures`, `CaseStatus`; database part:
  `run_study`), migration `0028_studies` (`study_run`, `study_figure` for every run, `study_case` for the latest
  run of each study), `oe study --list | <name> | all` writing `data/studies/<name>/report.md`, `figures.csv`,
  `cases.csv` (receipts and statuses, no prices or returns). Results stay local.

## First runs (2026-12-04)

Five studies on the ledger to 2026-12-04 and prices to 2026-11-24: 71 s in all; a second run gave identical
figures. Observations about the method, not the results:

* **Concentration.** Month resampling keeps a month's cases together, not a company's. In
  `insider.buy_by_role@1` the group `other` (owners who ticked only "other") is 62.6% one company family
  (members of the Rankin family group at NACCO and its spin-offs, filing almost daily in 2018-2019), so its figure
  reads as that family. In every other group the largest company holds under 12% of the cases, except the 910 buys without a plausible price (16.8%). The reports now carry a concentration
  table, marked as a diagnostic added after the first run (it changes no `method@1` figure).
* **Size known for about half the insider buys.** Share counts start at the end of 2018, so 54,499 of 118,487
  measured insider buys (mostly before 2019) are compared with their month over all companies, as the method says.
* **Few months for the newer forms.** Form 144 (from April 2024) and Item 408 (from late 2023) studies have only
  about 20 to 26 entry months old enough for 12 months, so their ranges are wide. In `insider.plan_ended_cooling_off@1`
  the contrast's adjusted range ends exactly at zero: by the rule, not a finding.

## Consequences

* A `method@2` should add a company-level guard: resample companies within months (two-way), or count a company
  at most once per group and month. The `@1` studies stay as run; their reports name the concentrated group.
* Next studies from the roadmap list (new 13Ds by Item 4 intent, members of Congress by committee, 13F new
  positions by manager type) need their own specs first, committed before running.
* Study pages in the web app and the rule review are not part of this step.

## Addendum 1 (2026-12-04): `method@2` and the last three first studies

* **`method@2`** (`studies/method.v2.md`, committed with the three specs below in `39b9407` before any of them
  ran): each spec names a cluster (company, member of Congress, 13F manager); ranges come from a two-way bootstrap
  (months and clusters picked independently, a case weighs months × cluster picks, weighted medians and shares);
  ranges need 30 measured cases from 10 clusters; a finding also needs the largest cluster to hold at most 20% of
  the group (for a contrast, of each group), otherwise the report says "concentrated". Point figures are as in
  `method@1`. The five `@1` studies are unchanged: their figures after this change are identical to before.
* **Code:** `StudyDef.cluster`, `compute_figures(.., two_way)`, `Figure.{clusters, top_cluster_share,
  is_finding, is_concentrated}`, `weighted_median`, migration `0029_study_clusters` (`study_run.cluster`,
  `study_figure.clusters`/`top_cluster_share`, `study_case.cluster`); reports of `@2` studies carry a Clusters
  table instead of the `@1` diagnostic; `cases.csv` and `figures.csv` gained the cluster columns. The DB test runs
  every study's population query on the test schema.
* **Studies:** `activist.new_13d_by_intent@1` (Item 4 text sorted by a word rule tried on the texts alone: about
  30 of 40 read by hand clearly right), `official.trade_by_committee@1` (House trades made public from 2025-02-01
  against the one committee snapshot, with a committee-to-SIC list written from jurisdictions),
  `fund.new_position_by_manager@1` (lines in the 13F that made the position public: under 50, 50-499, 500+).
* **First runs** (prices to 2026-11-24; 16 s, 13 s, 51 s; a repeat run gave identical figures): no finding in any
  of the three. Observations about the method: the 13D study has 11 entry months and 369 measured cases (most
  deal and insider filers have no price series: SPACs, foreign and new issuers), so its ranges are very wide; in
  the Congress study the guard did its job: `buy_oversees` is 19 members with one holding 40.1% of the cases,
  `sale_oversees` 21 members (29.9%), `buy_unknown` 8 members (91.5%, too few to read); the 13F study is spread
  over 957 / 952 / 287 managers with no manager above 6.1%.

## Addendum 2 (2026-12-04): the five insider studies rerun under `method@2`, and the Studies page

* **`@2` versions** of the five `method@1` studies (specs `*.v2.md`, pushed in `caaeaba` before the run; population,
  groups, contrasts and k unchanged; cluster = company). A bare name (`oe study insider.buy_by_role`) now means its
  latest version, older ones run by id; reports go to `data/studies/<name>.v<N>/`; `oe study all` runs every version.
* **Result: no finding survives.** The points are the `@1` points (same cases); only the ranges change. With
  companies resampled too, every adjusted range includes zero: 10% owners -2.5% (adjusted -9.6% to +2.6%), `other`
  -15.0% (-20.0% to +10.3%), `1m_plus` -3.8% (-9.6% to +2.1%), the plan-ended contrast +19.5% (-15.7% to +70.4%),
  `10_plus` cluster buys +7.4% (-10.1% to +16.2%). So the `@1` findings (10% owners, `other`, `1m_plus`) came from
  months being treated as the only dependence between cases. The `@1` reports are kept as run; read them next to the
  `@2` ones.
* **Studies page** (`#/studies`, `GET /v1/studies`, `/v1/studies/cases`, `/v1/studies/figures.csv`,
  `/v1/studies/cases.csv`; `oe_store::study_read`, `oe-cli/src/studyjson.rs`, `web/src/pages/Studies.tsx`,
  `web/src/studyText.ts`): per study the question, the 12-month and 3-month tables with both ranges and a one-word
  reading, the survivorship counts, the spec sections as written before the run (expectations and caveats), the
  method, a pageable list of the cases with a receipt link each (SEC folder or House Clerk PDF), and the two CSV
  downloads. It warns when the spec text changed after the stored run. Only `oe study` computes; the page reads the
  stored run. Results stay local like the data.


## Addendum 3 (2026-12-06): Phase 4 close-out

* **`oe study verify [<name>|all]`** (`oe_store::verify_study`, enum `Verification`): recomputes a study with the draws and seed of its stored run on the current ledger and prices and compares every figure and the case count with the stored run, writing nothing. It tells apart same, changed spec, moved ledger or price file (not compared), never run, and differs. It is the program's half of Gate 4; `docs/gate4-review.md` is the maintainer's half. The run code was split into `compute_study` (pure of storage) and the part that stores, so both share one computation.
* **Fixed:** a report named `studies/method.v2.md` for every method@2 or later study; it now names the file of its own method version.
* **Rule review.** All eight latest studies (`insider.buy_by_role@3`, `insider.buy_by_size@3`, `insider.cluster_buy_by_buyers@3`, `insider.planned_sale_first_vs_routine@3`, `insider.plan_ended_cooling_off@3`, `activist.new_13d_by_intent@2`, `official.trade_by_committee@2`, `fund.new_position_by_manager@2`) find no group or contrast whose adjusted range leaves out zero without concentration. So nothing the studies measured supports changing an event rule: `insider.cluster_buy@1` keeps its routine-trader filter and buyer counts, `insider.planned_sale@2` keeps its first/routine flag, `insider.plan_terminated@2` its cooling-off flag, the 13D Item 4 groups stay a study grouping and are not a rule. This is an absence of evidence under short histories and survivor-only prices, not evidence that the filters do nothing; the wide ranges say so. No rule version changes, so no new spec. If a later study finds a difference, that finding is the trigger for a new rule version.
* **Survivorship, status.** The delisting source is settled (the SEC's own Form 25, Form 15 and 8-K Items 3.01 and 1.03, loaded into `delisting`, `method@3`), and every group counts its delisted cases. Not built: giving delisted cases a return (a Shumway-style sensitivity at -30%, 0% and -100%), which needs a `method@4`. Until then every return figure stays labelled survivors only.
* **Tests:** a database test for each `verify` state; a unit test that every report row has its counts and a range or `too few to read`.

## Addendum 4 (2026-12-06): `method@4`, the delisting sensitivity

* **What it is.** `studies/method.v4.md` (written and pushed before the code, with the eight new spec versions) is `method@3` plus a sensitivity at 252 days. Cases that are not measured, whose company was delisted within 365 days (Form 25, Form 15, 8-K Item 3.01 or 1.03) and whose SPY horizon is complete, get an assumed whole-horizon return of -100%, -30% or 0% (a Shumway-style range, not an estimate). The case's entry is the first SPY close after `known_on`; its excess is the assumed return minus SPY's, matched on the entry month alone (size band `unknown`). The bootstrap, seed, cluster rule and adjusted range are unchanged.
* **A scenario never creates a finding.** A base finding stands only if it also holds under all three scenarios, and a figure is marked "sensitive to delistings" when a scenario and the base disagree on whether the adjusted range leaves out zero. The reports, the Studies page (card "If the delisted companies had a return") and the JSON (`sensitivity`) show the scenarios apart from the base figures.
* **Eight new versions**, run under `@4` (specs first, in 939268c): `insider.buy_by_role@4`, `insider.buy_by_size@4`, `insider.cluster_buy_by_buyers@4`, `insider.planned_sale_first_vs_routine@4`, `insider.plan_ended_cooling_off@4`, `activist.new_13d_by_intent@3`, `official.trade_by_committee@3`, `fund.new_position_by_manager@3`. Older versions and their stored figures are not touched.
* **Storage.** Migration `0033_study_scenario`: `study_figure.scenario` (NULL = base figure). A scenario figure repeats its base figure's kind, group and horizon, so the primary key became a unique index that includes the scenario. `verify` compares scenario figures too.
* **First real run** (`insider.plan_ended_cooling_off@4`, 2 min 32 s, `oe study verify`: same, 19 figures, 1,845 cases): 6 to 49 cases added per group; no figure changes its reading under any scenario. The survivors-only label stays on every return figure, because the sensitivity bounds the delisted cases, it does not replace a price source that includes them.
* **Tests.** Unit tests for `scenario_inputs` and `compute_sensitivity`; the database test seeds a delisted company with no prices and checks that the base leaves it out and each scenario adds exactly that case, and that the stored run reads back and verifies as same.
