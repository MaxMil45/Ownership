# ADR 0016: Research estimates (models)

**Status:** proposed · **Date:** 2026-12-05

## Context

Evidence studies (ADR 0015) describe what followed each kind of filing; under `method@2` none of the eight found a robust difference. The maintainer wants a predictive model. Any model must keep the project's rules: the point-in-time ledger (ADR 0002), bring-your-own prices with nothing priced published (ADR 0003), pre-registration (ADR 0015), and no buy or sell recommendations (`AGENTS.md`, 2026-11-25 decision).

## Decision

1. **A model is a study with a fitted part.** Each model has a spec, `models/specs/<name>.v<N>.md`, written under `models/method.v1.md` and committed before any fitting. Runs store the spec's SHA-256 (`model_run.spec_sha256`). Changing the target, features, horizon, data window or thresholds makes a new version; old versions stay as run.
2. **Two tracks.** Track 1 targets are built only from SEC filings. Track 2 targets use the user's own prices; they are computed and shown only on the user's computer, and neither their results nor fitted weights are committed or published (ADR 0003).
3. **Point in time.** Every feature comes from an `as_of(date)` function that reads only rows known on or before that date, as first reported (later amendments are not used for earlier dates), and registry links only from their own `known_on`. A database test inserts future data (a later split, an amendment, a late buyer, a late share count, a later registry link) and checks that no earlier feature or label changes.
4. **Evaluation.** Purged, embargoed walk-forward validation by year, then a single look at a locked holdout period named in the spec. Once a lockbox is opened, it is spent and cannot be reused to evaluate later versions, extra data sources, or alternative learners (Phase 3 additions are ablated on expanding walk-forward out-of-sample folds and require a fresh forward lockbox collected after the prior holdout ends). The primary measure is the out-of-sample improvement in log loss over a named baseline model — reported both in nats (`LL_baseline - LL_model`) and as relative log-loss skill (`1 - LL_model / LL_baseline`) — with a two-way (month × company) bootstrap range adjusted for the number of comparisons as in `method@2`/`method@3`. Calibration (reliability curve, expected calibration error) is reported for every run.
5. **Baselines.** Every model is compared with the base rate and with a pre-registered baseline model that uses no ownership information beyond the obvious (Track 1: recent buying at the same company, separating same-day other insiders from prior 90-day buyers; Track 2: size, past returns, volatility, illiquidity and month). Only an improvement over that baseline model can be reported as a finding.
6. **Output.** An estimate is a probability with its range, the base rate and the number of similar past cases, with the sentence `"What followed similar filings in the past; not a recommendation."` Never buy, sell or hold labels, price targets or portfolio weights.
7. **Where estimates appear.** Track 1: on a single event or company page (only once a version has passed its holdout) and on the `#/models` research page. Track 2: on `#/models` only, until a version has passed its holdout on a delisted-aware price source. Never in alerts, webhooks, the browser extension, the feed, or any list ranked across companies.
8. **Kill criteria and live monitoring.** Each spec states numeric pass and kill thresholds. A model that fails is reported like a study result and retired. A model in use keeps a live scorecard; if its rolling 12-month log loss is worse than its baseline model's for two consecutive quarters, or its calibration error exceeds `0.06`, the app labels it `"No live edge"`.
9. **Survivorship and competing risks.**
   - **Track 1** labels are unconditional (`1[another insider buys in (known_on, known_on + 30]]`). Companies that deregister (Form 15 or Form 25) before a follow-on buy occurs are observable `y = 0` cases and are never dropped from training or test calibration; cases with an in-window Form 15/25 are reported as a diagnostic count only.
   - **Track 2** results computed on a price source without delisted securities (such as Stooq) are labelled `"survivors only"` and cannot be reported as a finding.
10. **Congressional data** (5 U.S.C. §13107, ADR 0010) is not a model feature until a separate decision; any later use stays local and non-commercial.
11. **Publication.** Track 1 specs, code and reports may be published once ADR 0003's data licence is settled. Track 2: code and specs only.

## Consequences

- One new std-only crate (`oe-model`, implementing L2-regularised logistic regression via coordinate descent with optional per-feature sign constraints, out-of-fold Platt scaling, empirical-Bayes shrinkage, two-way bootstrap intervals, and walk-forward validation);
- Derived, rebuildable tables `model_run` and `model_score`;
- A `#/models` research page in the web app.
- Negative results are expected and are published like study results.

## Addendum 1 (2026-12-06): Track 1b, `insider.sale_follows_notice@1`

The second Track 1 model asks what a Form 144 notice is followed by in Form 4s (spec `models/specs/insider.sale_follows_notice.v1.md`, committed before any fitting in `7711dab`). Same method, same rules; differences: two walk-forward years (2024, 2025) because structured Form 144s start in 2023, so the pass rule is positive skill in both and the kill rule is positive in at most one; one lockbox, 2026-01-01 to 2026-10-31; the label counts a sale the notice's own seller reports at the same issuer, first-reported, on or after the notice day. The seller's earlier notices enter the baseline only once their 30-day window has closed, and a unit test cuts the inputs at a day and checks that no earlier case changes. The model reads filings only (Track 1; stored as `track = 1`); `ModelDef.source` picks the dataset. Walk-forward ran with the lockbox closed (2026-12-06). The lockbox is spent only on the maintainer's word.

## Addendum 2 (2026-12-06): `model_method@2` and `insider.sale_follows_notice@2`

* **Decision on `@1`'s lockbox.** The maintainer asked the AI assistant to decide. `@1` was retired without a lockbox look: its walk-forward ECE (0.031, both years above 0.02) made a `not_shown` almost certain, and a look would have spent the window for nothing. An unopened window may serve a later version (§4).
* **`model_method@2`** (`models/method.v2.md`, pushed with the `@2` spec in `f17fd7e` before any code): `@1` with isotonic calibration on the out-of-fold logits (pool-adjacent-violators, blocks of at least `max(50, n/100)` cases, probabilities `(positives + 0.5) / (cases + 1)`, linear between block mean logits). Code: `oe_model::{IsotonicCalibrator, Calibrator, CalibrationKind}`, chosen from the spec's method (`EvalConfig.calibration`). To keep the map non-decreasing as §2 states, a block's smoothed probability is never below the one before it (`raised`, reported; 0 in the real run). Specs on `model_method@1` keep Platt scaling.
* **The opening rule is in the program.** A spec may name a condition for opening its lockbox (`ModelDef.lockbox_gate`, `oe_model::LockboxGate`). With `--open-lockbox`, the run checks the condition on its own walk-forward result first and keeps the lockbox closed if it fails (`lockbox_withheld`, shown in the report and on `#/models`). `@2`'s condition: positive skill in both years and pooled walk-forward ECE at most 0.02.
* **A spent window is spent for every version.** `run_model` refuses `--open-lockbox` if any version of the same model has opened an overlapping window (it checked only the same version before). A bare model name now runs the latest version.
* **Result** (`models/results/insider.sale_follows_notice.v2.md`): walk-forward `LL_skill` +0.028 [+0.013, +0.045], ECE 0.017, so the gate was met and the lockbox opened once. Lockbox: `LL_skill` +0.073 [+0.044, +0.102], AUC 0.85, ECE 0.0212. Verdict `not_shown`: the calibration rule (at most 0.02) is missed by 0.0012, almost all in the lowest tenth of the predictions. The 2026-01..10 window is spent. A `@3` needs a fresh forward lockbox after 2026-10-31.

## Addendum 3 (2026-12-06): written results of Track 1 models

§11 ties publishing Track 1 reports to ADR 0003's licence, while Gate 4b asks for a written result in `models/`. The maintainer asked the AI assistant to decide, and the decision is: written results with aggregate figures only (cases, positives, log loss, skill and its range, AUC, ECE, verdict, what it means) are committed under `models/results/`. They are derived only from SEC filings, which carry no third-party licence (ADR 0003's constraints are CUSIP data, prices and congressional disclosures), and they hold no per-case score, company or person. Per-case scores (`model_score`), fitted weights of Track 2 and anything priced stay local as before. ADR 0003's choice of licence for published data sets still applies to data releases and is still open. First results: `insider.next_buyer.v1.md` (killed, Gate 4b) and `insider.sale_follows_notice.v2.md` (`not_shown`).

## Addendum 4 (2026-12-08): the next slice is a filings-only distress target

**Question.** The maintainer asked for "the best stock recommendation right now", then asked the AI assistant to research which next step is the highest-value and most scientifically honest one, and to build it.

**Options compared** (scored 1-5 on resistance to survivorship and look-ahead bias, upside given the eight `method@4` studies and the two Track 1 models, fit with ADRs 0001/0002/0003/0016, and effort with reuse):

| Option | Bias | Upside | ADRs | Effort |
|---|---|---|---|---|
| Ranked signal board on Stooq returns | 1 | 1 | breaks §7 (no lists ranked across companies) and §9 (survivors only is never a finding) | - |
| (a) `companyfacts` financials alone | 4 | 2 (inputs without a question) | 5 | 4 |
| **(b) Filings-only distress target** | **5** (label is a filing; deregistered companies stay `y = 0`) | **4** (well-studied target; the one model with skill so far is also filings-to-filings) | **5** (Track 1, Phase 3) | 3 |
| (c) 8-K context alone | 4 | 2 (descriptive) | 5 | 3 |
| (d) SEC fails-to-deliver | 3 (keyed by CUSIP) | 1-2 (its natural target is a return: Track 2 again) | 4 | 3 |
| (e) Estimating delisted returns | 2 (assumptions in place of data) | 1 (no study survived even the `method@4` bounds) | 5 | 3 (13F covers only 2025+) |

**Decision.** (b), with (a) as its baseline and (c) as its label source: `company.bankruptcy@1` (spec `models/specs/company.bankruptcy.v1.md`, committed first on its branch). It asks whether ownership filings add anything to an accounting-and-filing-behaviour baseline in estimating an 8-K Item 1.03 within 365 days. (b) beats (a) because (a) only produces inputs, while in (b) the same financials become the §5 baseline that the ownership features must beat. A ranked board stays out of scope: §7 is unchanged, and this model's per-case estimates stay local like every Track 1 score.

**Data.** The SEC's bulk `submissions.zip` (8-K items, late-filing notices) and `companyfacts.zip` (financials at their earliest `filed` date). Both are public SEC data under the same fair-access rules; no new terms, no paid source.

**Lockbox.** The walk-forward run is made with the lockbox closed; opening it stays the maintainer's decision (addendum 1).

**Built and run (2026-12-08).** Inputs: `oe sec-filing-items` read the SEC's `submissions.zip` (1,001,593 files, 18,967 companies, 2,476,112 rows: 8-K items and late-filing notices since 2012; Items 1.03 and 3.01 also go to `delisting`, which until now held no 8-K items, so the `method@3` survivorship counts become fuller on the next study run); `oe companyfacts-financials` read `companyfacts.zip` (16,264 companies, 2,506,743 facts at their earliest `filed` date). Migration `0036_distress_inputs`. The ZIP reader in `oe-bulk` gained ZIP64 (the submissions archive needs it), with bounds-checked offsets for broken input. Companies reporting Item 1.03 per year (36 to 123) follow the known pattern (peaks in 2016, 2020, 2023-24).

**Walk-forward result (run #7, lockbox closed; spec SHA-256 `32b90d9d…`):** 99,184 out-of-sample cases, 1,003 positives, 7,487 companies. The accounting-and-filing baseline already ranks well (ROC AUC 0.83). Adding the ownership filings: `LL_skill` **+0.0032**, two-way range **[-0.0087, +0.0147]** (includes zero), positive in 4 of 5 years (2022: -0.0144), ECE 0.0014. Verdict `not_shown`. Excluded and counted: 2,850 cases already in a bankruptcy, 11,160 deregistered, 31,265 without a balance sheet within 550 days; 18,266 cases had a Form 15/25 inside their window (kept as `y = 0`).

**What it means.** On this question, a company's ownership filings add little or nothing measurable to its balance sheet, losses and late filings. The pre-registered lockbox condition (4 of 5 years positive, ECE <= 0.02) is met, so the lockbox *may* be opened once, but only on the maintainer's word; with a walk-forward range that includes zero, a `kill` is the likely outcome. Per-case scores stay local (`model_score`); this paragraph holds aggregate figures only (addendum 3).

## Addendum 5 (2026-12-13): a forward check that can confirm (`model_method@4`)

The forward check of `model_method@3` (`insider.next_buyer@2`, `insider.sale_follows_notice@3`, window 2026-11-01..2027-10-31) could not give a valid confirmation: the window began six weeks before the artifacts were frozen, predictions were re-scored from the current database at opening instead of being logged, a label counted as soon as its 30 days had passed in a ledger that can miss days, and a flag allowed opening early. Both versions are retired without a look; their window is never opened.

`model_method@4` (`models/method.v4.md`) keeps the estimator and calibration and replaces the forward rules: (1) a freeze registration (artifact SHA-256, freeze date) committed before the window and compiled into the scorer; (2) each case's features and probabilities logged once in an append-only, hash-chained table, with a 14-day log deadline and an 8-K input freshness gate; (3) a 14-day completeness lag and a business-day coverage check before opening; (4) one look, no override, after the chain and a re-score of every logged row check out; the logged probabilities are what is scored, and a log coverage below 90% makes the verdict `not_shown`. `insider.next_buyer@3` and `insider.sale_follows_notice@4` were frozen and registered on 2026-12-13 for the window 2027-01-01..2027-12-31 (opens when the ledger reaches 2028-02-13).

