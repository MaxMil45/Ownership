# Result: `insider.sale_follows_notice@2`, `not_shown` (lockbox spent)

**Spec:** `models/specs/insider.sale_follows_notice.v2.md` (SHA-256 `d3a5d38d204d…`, pushed in `f17fd7e` before any code) · **Method:** `model_method@2` (isotonic calibration) · **Track:** 1b (SEC filings only, no prices) · **Run:** #6, 2026-12-06, on the ledger of 2026-12-04 · **Written:** 2026-12-06

Aggregate figures only. Per-case scores stay local (`model_score`, `data/models/`). They come from SEC filings alone (ADR 0016 addendum 3).

## Question

After a Form 144 notice of proposed sale becomes public, does the same person report an open-market sale at the same company on a Form 4 within 30 days? The model is compared with a baseline built from the seller's own record of earlier notices and Form 4s.

## Versions

* **`@1`** (Platt calibration): positive walk-forward skill in both years, but walk-forward ECE 0.031. Retired without a lockbox look, because a look would almost surely have failed the 0.02 calibration rule and spent the window for nothing.
* **`@2`** (isotonic calibration, nothing else changed): its spec named the condition for opening the lockbox before the run: positive skill in both walk-forward years and pooled walk-forward ECE at most 0.02. The program checked that condition in the same run, it was met, and the lockbox was opened once.

## Result of `@2`

| | Cases (positives) | LL baseline | LL model | `LL_skill` | Adjusted two-way range | ROC AUC | ECE |
| --- | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| Walk-forward 2024-2025, pooled | 72,862 (55,786) | 0.32405 | 0.31501 | +0.0279 | [+0.0127, +0.0447] | 0.8844 | 0.0174 |
| 2024 | 38,457 (29,191) | 0.32805 | 0.31757 | +0.0319 | | 0.8876 | 0.0152 |
| 2025 | 34,405 (26,595) | 0.31958 | 0.31215 | +0.0233 | | 0.8813 | 0.0230 |
| Lockbox 2026-01-01..2026-10-31 | 30,147 (23,979) | 0.38145 | 0.35346 | **+0.0734** | **[+0.0437, +0.1022]** | 0.8533 | **0.0212** |

**Verdict: `not_shown`.** The lockbox clears the skill rules with room to spare: `LL_skill` +0.073 against the required 0.02, and the adjusted range is above zero. It misses the calibration rule (ECE at most 0.02) by 0.0012. By the pre-registered rules that is `not_shown`, not a pass. The lockbox window is spent.

Where the calibration misses: almost all of it is in the lowest tenth of the predictions, where the model gives 7.6% on average and 20.7% of those cases sold (who those sellers are was not looked into, to keep the window clean of further choices). The other nine tenths are within 2 points. The share of notices followed by a sale also rose: 79.5% in the lockbox against 76.6% in walk-forward.

## What it means

What a Form 144 notice says (who the seller is to the company, whether a 10b5-1 plan stands behind it and how old it is, the size, and the planned sale date) adds clearly to the seller's own record when telling which notices are followed by a reported sale, and this held on ten months the model had never seen. The probabilities were not quite trustworthy enough at the low end to show. This is about filings that follow filings, not about prices, and not a recommendation.

## Next

No change may be tested on the 2026-01..10 window any more. A `@3` (for example, recalibration that weights recent years more) needs its own spec and a fresh forward lockbox starting after 2026-10-31, which can only be judged once that period's 30-day windows have closed.
