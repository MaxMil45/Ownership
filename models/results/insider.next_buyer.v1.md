# Result: `insider.next_buyer@1`, retired (verdict `kill`)

**Spec:** `models/specs/insider.next_buyer.v1.md` (SHA-256 `5e52bf96439d…`) · **Method:** `model_method@1` · **Track:** 1 (SEC filings only, no prices) · **Runs:** #1 walk-forward only and #2 with the single-look lockbox, both 2026-12-05 on the ledger of 2026-12-04 · **Written:** 2026-12-06

This is the written result that ADR 0016 and roadmap Gate 4b require for a Track 1 model that does not pass. It holds aggregate figures only. Per-case scores stay local (`model_score`, `data/models/`). The numbers come from SEC filings alone, so no licensed data is in them (ADR 0016 addendum 3).

## Question

After an open-market insider purchase becomes public, does another insider of the same company report an open-market purchase within 30 days? The model is compared with a baseline that uses only the company's recent buying: same-day buyers, other buyers in the last 90 and 365 days, size band, and month.

## Result

| | Cases (positives) | LL baseline | LL model | `LL_skill` | Adjusted two-way range | ROC AUC | ECE |
| --- | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| Walk-forward 2019-2024, pooled | 123,480 (56,319) | 0.64952 | 0.63710 | +0.0191 | [+0.0047, +0.0306] | 0.6885 | 0.0312 |
| Lockbox 2025-01-01..2026-10-31 | 29,143 (10,559) | 0.62644 | 0.62001 | +0.0103 | [-0.0128, +0.0326] | 0.6705 | 0.0632 |

Walk-forward skill was positive in all 6 years (+0.0078 to +0.0317). On the lockbox the skill stayed positive but small, and its range includes zero.

**Verdict: `kill`.** The spec's kill rule applies because the lockbox range includes zero. The lockbox ECE (0.063) would also have failed the 0.02 pass rule. The run also carries the `No live edge` flag of the live scorecard. The lockbox has been looked at once and is spent; a later version needs a fresh forward lockbox (ADR 0016 §4).

## What it means

The insider's role, the size of the buy, its stake change, the filing delay, routine-trader and Rule 10b5-1 flags and the company's 180-day net insider flow add a little to what the company's own recent buying already says, and that little held in every walk-forward year. It was too small, and too badly calibrated, to survive a single look at 22 months it had never seen. "Another insider buys soon" is mostly explained by whether insiders were already buying. This is a statement about filings that followed filings, not about prices or returns, and not a recommendation.

## Not tried, on purpose

No feature, λ or calibration change was made after the lockbox look. Any of those is a new version with its own pre-registered spec and a lockbox that starts after 2026-10-31.
