# Pre-registered research models (ADR 0016)

Research estimates answer narrow, calibrated probability questions about what followed similar public filings in the past. They are **not** recommendations, buy/sell/hold signals, price targets, or portfolio weights.

## Rules

1. **Pre-registration:** Every model has a versioned spec in `models/specs/<name>.v<N>.md` committed before training, and its SHA-256 is stored with every `model_run`.
2. **Method:** `models/method.v1.md` defines the model family (coordinate-descent L2-regularised logistic regression with optional sign constraints and out-of-fold Platt scaling), purged + embargoed expanding walk-forward validation, single-look lockbox, metrics (`LL_skill = 1 - LL_model / LL_baseline`, Brier skill, ROC AUC, 10-bin ECE), two-way (month × company) bootstrap CIs, and pass/not-shown/kill rules. `models/method.v2.md` (`model_method@2`) is the same with isotonic calibration instead of Platt scaling.
3. **Tracks:**
   - **Track 1 (Event-to-event):** predicts future public ownership events from public ownership history alone (no price data required; free of price-source survivorship bias). MVP: `insider.next_buyer@1`.
   - **Track 1b (Notice-to-filing):** same rules as Track 1, for what a Form 144 notice of sale is followed by in Form 4s. `@1` retired without a lockbox look; `@2` (isotonic) opened its lockbox under a pre-registered condition and ended `not_shown`.
   - **Track 1c (Filings to a distress filing):** do ownership filings add to an accounting and filing-behaviour baseline in estimating an 8-K Item 1.03 (bankruptcy) within 365 days of a quarter end? `company.bankruptcy@1` (ADR 0016 addendum 4): walk-forward `not_shown`, lockbox closed.
   - **Track 2 (Event-to-return):** predicts beating the `method@3` matched size-and-month yardstick. On Stooq prices, every Track 2 output carries the **`survivors only`** label and cannot be published as a finding without a delisted-aware price source. Draft: `insider.beat_yardstick@1`.
4. **Local-only display:** A passing Track 1 model may appear as one local line on a company or event detail page (*"What followed similar filings in the past; not a recommendation."*). Estimates never appear in alerts, webhooks, browser extension, feed, or cross-company ranked lists.
5. **Nothing priced is committed:** `data/models/` is local output only.
6. **Written results:** `models/results/<name>.v<N>.md` holds the aggregate result of a Track 1 model whose lockbox was opened (no per-case scores; ADR 0016 addendum 3).
7. **Forward checks (`model_method@4`):** a frozen tree model's forward window starts after its freeze registration (`models/frozen/<name>.v<N>.freeze`) is committed; `oe model-scorecard --all` (run by `scripts/update.ps1`) logs each case's prediction once in the append-only, hash-chained `forward_prediction` table; the window opens once (`oe model-scorecard <name> --open-lockbox`) only after the completeness lag and the coverage check, scoring the logged probabilities. `--anchor` appends the chain head to `models/forward/anchors.tsv` for a public timestamp.
8. **Lockbox condition:** a spec may say when its lockbox may be opened; `--open-lockbox` then keeps it closed unless the run's walk-forward result meets that condition. A window any version has opened is spent for all later versions.

## Commands

```
oe model-train --list
oe sec-filing-items            # company.bankruptcy inputs: 8-K items, late notices (submissions.zip)
oe companyfacts-financials     # company.bankruptcy inputs: financials as first reported (companyfacts.zip)
oe model-train company.bankruptcy
oe model-train insider.next_buyer
oe model-train insider.next_buyer --open-lockbox
```
