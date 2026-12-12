# Evaluation of the research (2026-12-12)

An honest list of what is wrong with the project's research: the evidence studies (`studies/`, ADR 0015), the models (`models/`, ADR 0016) and the playground and capacity study added on 2026-12-12 (`research/`). Each problem says what it costs and what would fix it. Severity: **high** = can change a conclusion, **medium** = weakens one, **low** = friction or polish.

## Verdict in one paragraph

The research is careful about the things that usually go wrong: specs are committed before code, lockboxes are single-look and enforced in code, features are point-in-time with an invariance test, ranges resample both months and companies, and negative results are written up. What it was weak at is **ambition inside those rules**. Every model used a linear learner with raw, heavy-tailed counts, and the first capacity test shows that this alone left large skill unmeasured (`next_buyer`: +0.08 to +0.09 log-loss skill over the pre-registered model, every year). So the earlier "kill" and "not shown" verdicts describe *those models*, not the questions. The second weakness is **slow, expensive confirmation**: two of three lockboxes are spent, and the next honest test needs data that does not exist yet. The third is that the question users care most about, prices after filings, sits behind a survivors-only price file and an undecided data licence.

| Area | Grade | Why |
| --- | --- | --- |
| Point-in-time honesty and leakage control | A- | Invariance gate, as-first-reported filings, purge and embargo, exports that cannot hold lockbox cases. Not re-checked on the Python side beyond the export guard. |
| Pre-registration and multiple comparisons | A- | Specs before code, versioned, SHA-stamped; Bonferroni ranges. Some spec defects slipped through (below). |
| Statistical power and modelling ambition | C | Linear learners with ≤ 16 hand-made features; heavy-tailed counts fed raw; first capacity test found 4-9% log-loss gains left unmeasured. |
| Confirmation pipeline | C+ | Single-look lockboxes are correct but slow; two are spent; no forward lockbox is running yet; live scorecard not built. |
| Price-based research (studies, Track 2) | D+ | Survivors-only Stooq prices, delisting returns assumed, licence undecided; no finding is possible by design until that changes. |
| Reproducibility | B | Rust is deterministic and tested; the Python side has pinned versions and parity tests, but no CI job yet and LightGBM results can differ slightly across machines. |
| Usefulness of the questions | C+ | Track 1 targets are honest but narrow (will another insider buy, will a notice be followed by a sale). They are steps, not answers to what users ask. |

## High severity

### 1. The models' learner was too weak to judge the questions
* **Evidence.** `research.model_capacity@1` (`research/results/model_capacity.v1.md`): same cases, features, folds and calibration; gradient-boosted trees beat the logistic arm by +0.083 to +0.091 on `next_buyer` (adjusted range above zero, 6/6 years, ECE 0.008-0.013 vs 0.031) and +0.054 on `sale_follows_notice` (2/2 years). Trees on only the six *baseline* features beat the full logistic model by about +0.05: the counts (median 1, 99th percentile 59) were entered as raw linear terms.
* **Cost.** `insider.next_buyer@1` was killed on its lockbox (+0.010, range including zero). A model five times stronger on walk-forward was never tested. The baseline arm had the same handicap, so "ownership features add little" is also uncertain: a stronger baseline might absorb more, or less.
* **Fix.** New versions with trees as the learner (spec first) and a forward lockbox; for any future linear model, pre-register transforms of counts (`log1p`, caps, indicator for zero).

### 2. Walk-forward years have been reused many times
* **Evidence.** 2019-2024 (`next_buyer`) and 2024-2025 (`sale_follows_notice`) were used to build `@1`, `@2`, and now the capacity study and two exploratory checks. Every look is a choice made with that data in view.
* **Cost.** The candidate gains are probably somewhat optimistic. Pre-registration controls the *study*, not the researcher's accumulated knowledge.
* **Fix.** Treat every walk-forward result as nomination only (the spec already does). Confirm only on forward lockboxes. Keep an exploration log (item 13) so the number of looks is known.

### 3. Confirmation is blocked on time
* **Evidence.** The `next_buyer` (2025-01..2026-10) and `sale_follows_notice` (2026-01..10) lockboxes are spent. A new version's lockbox starts 2026-11-01, needs 30-day label windows to close and the SEC daily index after 2026-12-04 to be published and loaded. Several months of cases are needed for a range narrow enough to pass.
* **Cost.** No model can pass before roughly mid-2027 even if it is good.
* **Fix.** Freeze candidate versions now so their lockbox starts as early as possible; build the live scorecard so the forward data accumulates automatically; consider pre-registering a sequential test (e.g. checked monthly with an alpha-spending rule) instead of one look at a fixed date, decided before any forward data is seen.

### 4. Price research cannot produce a finding by design
* **Evidence.** Stooq is survivors only (delisted companies missing); ADR 0003 (licence) is undecided; `method@4` assumes delisting returns of -100/-30/0%; 707 of 6,065 price series fail the price check, 1,262 cannot be checked. Eight studies, no finding survives company resampling.
* **Cost.** The question users actually ask ("what happened to the stock after…") has no trustworthy answer, and the studies' null results are weak evidence of no effect: they are also what bias and noise would give.
* **Fix.** Maintainer decision M4/ADR 0003. A delisting-aware source (CRSP via a licence, or a free reconstruction from Form 25/15 + last trade) is the single largest unlock for Track 2.

## Medium severity

### 5. Spec defects found in the capacity study itself
* `lgbm_mono` duplicates `lgbm_free` on two of three targets: `sale_follows_notice@2` and `bankruptcy@1` constrain no sign (`SignConstraint::Any` throughout), so there was nothing to make monotone. Two of the twelve comparisons were wasted and the Bonferroni adjustment (k = 12) was stricter than needed. The spec should have checked the constraints before naming the learner.
* The `blend` z-scores each learner's raw scores with **in-sample** training-slice statistics. Trees fit their training data closely, so their in-sample spread is wider than out-of-sample; the blend weights are therefore not the equal weights the spec intended. It still scored well, but the design was not what it claimed.
* The MLP arm (scikit-learn `partial_fit`, early-stopped after 1-21 epochs) is a weak representative of neural networks. "Neural nets add less than trees" is not shown; "this MLP adds less" is.
* Refitting on the whole training slice with the boosting rounds chosen on 75% of it under-fits slightly as data grows. This is common practice, but it should be written down.

### 6. Case weighting and dependence
* `next_buyer` has one case per buyer per company-day; 19.9% of cases sit in company-days with ≥ 5 cases, which share a label. Training gives those days many votes. The capacity gain survives one-weight-per-company-day (+0.074 to +0.087), but the pre-registered models never chose a weighting on purpose. The two-way bootstrap handles dependence for the ranges, not for the fit.

### 7. Calibration rule and distribution shift
* `sale_follows_notice@2` failed only on ECE (0.0212 vs 0.02) while its base rate moved from 76.6% to 79.5%. A fixed 10-bin equal-count ECE threshold is noisy at these sample sizes (its own sampling error is around ±0.005) and punishes base-rate drift that recalibration on recent data would fix. The rule is honest but blunt.
* **Fix.** Pre-register a calibration rule with an interval (bootstrap ECE, or a calibration-slope test) and a recalibration window on the most recent training year.

### 8. `bankruptcy` lacks power and has label gaps
* About 1,000 positives in walk-forward years, 1,511 in all; ranges of ±0.05 on skill. 8-K Item 1.03 misses companies that stopped filing before they failed (often the most distressed). 2023 shows a regime shift (inner validation log loss 0.021, test 0.063).
* **Fix.** Pool several distress labels (Item 1.03, Form 15 after a going-concern doubt, delisting for failure to meet listing standards via Item 3.01) in a new spec; report by year.

### 9. Narrow feature sets
* The models use ≤ 16 features each. Data the project already holds is unused: 13F and N-PORT holder changes, the investor registry's relationships, Form 144 history per seller beyond the notice model, 13D/G events, company filing behaviour (late filings, amendments), Item 408 plan terminations.
* **Fix.** Round 2 of `docs/plans/research-program.md`: a feature-headroom study with trees.

### 10. Data coverage limits the questions
* 13D/G structured only from 2024-12-23 (older `SC 13D` are text), Form 144 from 2023, Item 408 from late 2023, committee membership a single snapshot, 2,462 scanned House reports unread, Senate not read. Some targets (activist follow-through, plan terminations) cannot have long walk-forward histories yet.

## Low severity

### 11. Python checks are not in CI
The parity tests and the method tests run locally only. A change in `oe-model` could silently break Python parity. (A CI job is added with this evaluation.)

### 12. Cross-machine determinism
LightGBM with `deterministic=true` is reproducible on one machine and thread count; across machines (local 20 cores vs Colab 2 cores) results may differ in late digits. The study was run locally; a Colab rerun should match to about 1e-6, not exactly.

### 13. Exploration is not logged
The playground stamps results *exploratory* but keeps no log. The two exploratory checks of 2026-12-12 (trees on baseline features only; the cluster check) are recorded only in this file and the results file.
**Fix.** `playground.walk_forward` should append each call (target, label, features, result) to `data/research/explorations.tsv`.

### 14. Colab was not needed for this round
The capacity study took 6.6 minutes on the local 20-core machine; a Colab CPU runtime has 2 cores. The credits (about 199 units on 2026-12-12) are best kept for work that needs a GPU or long unattended runs: sequence models over full filing histories, reading pre-2025 `SC 13D` text, OCR of scanned House reports (maintainer decision M4), and large hyperparameter searches.

## What the 2026-12-12 work did right

* Pre-registered before code (`794d19b`), with expectations written down. They were wrong in an informative way (expected +0.000 to +0.005 for `next_buyer`, got +0.08).
* Proved the Python method equals the Rust one on real data before trusting any number, including the bootstrap stream.
* Made lockbox leakage impossible at the export step (the exporter and the loader both refuse lockbox cases), and refused price models.
* Checked the most likely artefact (clusters) instead of assuming it away.

## Priorities

1. Freeze `insider.next_buyer@2` and `insider.sale_follows_notice@3` with trees (spec first) so their forward lockboxes start now; build the live scorecard.
2. Feature-headroom study (round 2) with trees as the default learner.
3. Exploration log; Python CI job (done with this file).
4. Maintainer: ADR 0003 and a delisting-aware price source, without which no price question can be answered.
5. GPU work on Colab only where it pays: `SC 13D` text before 2024-12-23 (opens activist targets with long histories), then sequence models.
