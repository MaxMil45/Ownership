# Pre-registered research models (ADR 0016)

Research estimates answer narrow, calibrated probability questions about what followed similar public filings in the past. They are **not** recommendations, buy/sell/hold signals, price targets, or portfolio weights.

## Rules

1. **Pre-registration:** Every model has a versioned spec in `models/specs/<name>.v<N>.md` committed before training, and its SHA-256 is stored with every `model_run`.
2. **Method:** `models/method.v1.md` defines the model family (coordinate-descent L2-regularised logistic regression with optional sign constraints and out-of-fold Platt scaling), purged + embargoed expanding walk-forward validation, single-look lockbox, metrics (`LL_skill = 1 - LL_model / LL_baseline`, Brier skill, ROC AUC, 10-bin ECE), two-way (month × company) bootstrap CIs, and pass/not-shown/kill rules.
3. **Tracks:**
   - **Track 1 (Event-to-event):** predicts future public ownership events from public ownership history alone (no price data required; free of price-source survivorship bias). MVP: `insider.next_buyer@1`.
   - **Track 1b (Notice-to-filing):** same rules as Track 1, for what a Form 144 notice of sale is followed by in Form 4s. Pre-registered: `insider.sale_follows_notice@1`.
   - **Track 2 (Event-to-return):** predicts beating the `method@3` matched size-and-month yardstick. On Stooq prices, every Track 2 output carries the **`survivors only`** label and cannot be published as a finding without a delisted-aware price source. Draft: `insider.beat_yardstick@1`.
4. **Local-only display:** A passing Track 1 model may appear as one local line on a company or event detail page (*"What followed similar filings in the past; not a recommendation."*). Estimates never appear in alerts, webhooks, browser extension, feed, or cross-company ranked lists.
5. **Nothing priced is committed:** `data/models/` is local output only.

## Commands

```
oe model-train --list
oe model-train insider.next_buyer
oe model-train insider.next_buyer --open-lockbox
```
