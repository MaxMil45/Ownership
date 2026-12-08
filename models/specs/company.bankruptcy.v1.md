# Model `company.bankruptcy@1`

**Track:** 1c (filings to filings: ownership filings against a filings-only distress target) · **Method:** `model_method@2` (`models/method.v2.md`, isotonic calibration) · **Status:** Pre-registered · **Written:** 2026-12-08, before any code, download or run for this model

## Question

Given everything a company and its insiders had filed with the SEC by the end of a calendar quarter, do its **ownership filings** (Forms 3/4/5 and proxy-contest filings) add anything to an **accounting and filing-behaviour baseline** when estimating the probability that the company announces a bankruptcy or receivership in the next 365 days?

This is ADR 0016's Track 1 (Phase 3: "filings-only distress target"). The target is an SEC filing, so the result does not depend on any price source and has no price survivorship bias. It is not about returns and produces no buy, sell or hold label (ADR 0016 §6).

## What was looked at before writing this

Only availability, never outcomes:
* The `delisting` table (Form 25/15 counts per form and year; no 8-K items are loaded yet).
* Concept coverage in `data/sec/companyfacts.zip` (downloaded 2026-12-05): in a random 400 companies, 320 have `us-gaap` facts; of those, `Assets` 313, `LiabilitiesAndStockholdersEquity` 308, `NetIncomeLoss` 306, `CashAndCashEquivalentsAtCarryingValue` 295, `StockholdersEquity` 291, `Liabilities` 289.
* No 8-K Item 1.03 count, no feature-label relation, no base rate from this repository's data.

## Data (all public SEC data, ADR 0001/0003)

* **8-K items and late-filing notices:** the SEC's bulk `submissions.zip` (`https://www.sec.gov/Archives/edgar/daily-index/bulkdata/submissions.zip`), every company's `filings.recent` plus its history pages. Kept: forms `8-K` and `8-K/A` with their `items`, and `NT 10-K`, `NT 10-Q`, `NT 20-F` (and their `/A`). `known_on` = US Eastern date of `acceptanceDateTime` (`oe_core::us_eastern_date`). 8-K Items 1.03 and 3.01 are also written to `delisting` (its intended use, migration `0030`).
* **Financials:** `companyfacts.zip`, `us-gaap` facts in USD for the concepts below, each `(concept, start, end)` kept at its **earliest `filed` date** (as first reported; later restatements and comparatives never move backwards). A fact is known at `t` iff `filed <= t`.
* **Ownership:** the point-in-time ledger as first reported (`model_method@1` §1): `insider_transaction` and `filing` rows accepted on or before `t` (US Eastern), including rows later superseded; `contest_filing` for proxy contests.

## Cases

* **Grid:** every calendar quarter end `t` (03-31, 06-30, 09-30, 12-31) from `2016-03-31` to `2025-09-30`.
* **Universe at `t`:** every issuer CIK with at least one Form 3, 4 or 5 accepted in `(t - 365, t]`, and a known `Assets` fact (> 0) whose `end` lies in `[t - 550, t]`.
* **Excluded (counted, not dropped silently):**
  1. *Already in or just out of a case:* an 8-K or 8-K/A with Item 1.03 known in `[t - 1095, t]`.
  2. *Deregistered:* a Form `15`, `15-12G`, `15-12B`, `15-15D`, `15F-12G`, `15F-12B` or `15F-15D` known in `(t - 365, t]` (a deregistered company stops filing 8-Ks, so its label cannot be observed).
  3. *No financials:* in the Forms 3/4/5 universe but no `Assets` fact as above.
* A case is labelled only if `t + 365 <=` the ledger's last day; later grid points are not cases.

## Target

* **Primary (`k = 1`):** `y = 1` iff the issuer has an 8-K or 8-K/A listing Item **1.03** (Bankruptcy or Receivership) known in `(t, t + 365]`.
* **Unconditional:** companies that file Form 15 or 25 inside the window stay `y = 0` (ADR 0016 §9); their count is a diagnostic.
* A company can be a positive case at up to four consecutive quarter ends before its filing (a discrete-time hazard design, Shumway 2001); the month × company bootstrap accounts for that dependence.

## Baseline model: accounting and filing behaviour (10 features, no ownership data)

All read at `t`. `bs` = the latest `end` of a known `Assets` fact in `[t - 550, t]`; balance-sheet items are taken at that same `end`.

1. `log_assets` — `ln(1 + Assets / 1e6)`.
2. `leverage` — `Liabilities / Assets`, clipped to `[0, 3]`. `Liabilities` = `us-gaap:Liabilities`; else `LiabilitiesAndStockholdersEquity - equity`, where equity = `StockholdersEquity`, else `StockholdersEquityIncludingPortionAttributableToNoncontrollingInterest`. Missing: `0`.
3. `roa` — annual `NetIncomeLoss` (else `ProfitLoss`) divided by `Assets`, clipped to `[-2, 1]`. Annual = a fact whose `end - start` is 340 to 390 days, the latest `end` in `[t - 550, t]`. Missing: `0`.
4. `cash_to_assets` — `CashAndCashEquivalentsAtCarryingValue` (else `CashCashEquivalentsRestrictedCashAndRestrictedCashEquivalents`) at `bs`, divided by `Assets`, clipped to `[0, 1]`. Missing: `0`.
5. `negative_equity` — `1` if the equity above is known at `bs` and `< 0`.
6. `net_loss` — `1` if the annual net income above is known and `< 0`.
7. `staleness` — `(t - bs)` in days / 365, clipped to `[0, 1.5]`.
8. `late_filing_notices` — `ln(1 + count of NT 10-K / NT 10-Q / NT 20-F known in (t - 365, t])`.
9. `listing_notice` — `1` if an 8-K with Item 3.01 (listing-standard notice) is known in `(t - 365, t]`.
10. `missing_financials` — how many of `leverage`, `roa`, `cash_to_assets` were missing (`0` to `3`).

## Full model: baseline plus ownership filings (16 features)

The ten above plus, all from first-reported filings accepted in the window (US Eastern):

11. `insider_sellers_180d` — `ln(1 + distinct owner CIKs with a non-derivative open-market sale (code S) at the issuer)` in `(t - 180, t]`.
12. `insider_buyers_180d` — the same for open-market purchases (code P).
13. `insider_filings_365d` — `ln(1 + Forms 3/4/5 for the issuer)` in `(t - 365, t]`.
14. `insider_activity_change` — `ln(1 + filings in (t - 180, t]) - ln(1 + filings in (t - 365, t - 180])`.
15. `new_insiders_180d` — `ln(1 + Form 3 filings for the issuer)` in `(t - 180, t]` (management and board turnover).
16. `proxy_contest_365d` — `1` if a proxy-contest filing names the issuer as subject in `(t - 365, t]`.

All sign constraints `any`.

## Splits and pass / kill

* **Horizon** 365 days, **embargo** 30 days (`model_method@1` §3 purge and embargo).
* **Walk-forward test years:** `2019, 2020, 2021, 2022, 2023` (5 folds; 2016-2018 only train).
* **Lockbox:** cases with `t` in `2024-01-01 .. 2025-09-30` (seven quarter ends; labels end 2026-09-30).
* **Pass:** lockbox `LL_skill >= 0.02`, Bonferroni two-way CI lower bound `> 0`, positive `LL_skill` in `>= 4/5` walk-forward years, lockbox `ECE <= 0.02`.
* **Kill:** lockbox `LL_skill < 0.01`, OR the adjusted CI includes `0`, OR positive in `<= 2/5` walk-forward years.
* **Not shown:** otherwise, or while the lockbox is closed.

## When the lockbox is opened (decided before the run)

Not by this slice. The walk-forward run is made with the lockbox closed. It may be opened once, later, **only on the maintainer's word** (ADR 0016 addendum 1), and then the program also checks this condition first (`ModelDef.lockbox_gate`): positive `LL_skill` in at least 4 of the 5 walk-forward years and pooled walk-forward `ECE <= 0.02`. No feature, threshold, λ grid or calibration setting changes between the walk-forward run and that look; any change is a new version, which needs a fresh forward lockbox.

## Diagnostics reported with every run

Cases and positives per year; excluded cases per reason (1-3 above); cases with a Form 15 or 25 inside the label window; the share of cases with each financial feature missing.

## Expected before running

The accounting baseline should already rank bankruptcies well (studies of Altman/Ohlson-type ratios usually find ROC AUC around 0.8 or more). The literature finds that insiders sell more and buy less before bankruptcy filings, so a small positive skill is plausible. But most of that information may already be in leverage, losses and late filings, so a result below the 0.02 pass line is as likely as one above it. Reported whatever the result.

## Caveats

* 8-K Item 1.03 marks bankruptcies the company itself reports. A company that stops filing before going bankrupt counts as `y = 0` (see the Form 15/25 diagnostic).
* XBRL financials start around 2009-2011 and are thinner for small filers; `missing_financials` makes that visible to the model instead of dropping cases.
* Results are what followed similar filings in the past; not a recommendation. No per-case score leaves this computer (ADR 0016 addendum 3); a written result with aggregate figures only goes to `models/results/` if the lockbox is ever opened.
