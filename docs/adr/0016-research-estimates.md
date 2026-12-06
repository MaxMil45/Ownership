# ADR 0016: Research estimates (models)

**Status:** proposed · **Date:** 2026-12-05

## Context

Evidence studies (ADR 0015) describe what followed each kind of filing; under `method@2` none of the eight found a robust difference. The maintainer wants a predictive model. Any model must keep the project's rules: the point-in-time ledger (ADR 0002), bring-your-own prices with nothing priced published (ADR 0003), pre-registration (ADR 0015), and no buy or sell recommendations (`CLAUDE.md`, 2026-11-25 decision).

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
