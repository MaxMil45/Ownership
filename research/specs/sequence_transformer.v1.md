# Research study `research.sequence_transformer@1`

**Kind:** Round 3b: filing-sequence Transformer against the frozen `r2_filings` LightGBM winners (ADR 0016; `docs/plans/research-program.md` Round 3) · **Method:** the same cases, the same folds and the same Purged Blocked K-Fold Ensemble calibration (`K = 4`) as `research.feature_headroom@1` · **Written:** 2026-12-13, committed before any sequence-export code, model code or run (one clarification, also before any run: the 8-K item mask is read as 16 multi-hot bits, not hashed) · **Data:** SEC filings only (no prices, no House reports, no names).

## Question

`research.feature_headroom@1` found that hand-built counts over an issuer's recent filings (`r2_filings`) beat the Round 1 features on both active targets. Those counts throw away order and timing. Does a small Transformer that reads the issuer's recent filings **as a dated sequence** beat the `r2_filings` LightGBM, once calibrated the same way and scored on the same folds?

1. **`seq_only`:** a Transformer over the sequence alone (plus month of year). Does the sequence hold what the hand-built counts hold?
2. **`seq_plus_tab`:** the same Transformer with the `r2_filings` tabular features joined before the output layer. Does order and timing add anything on top of the counts?

Reported in full whatever the outcome. A negative result is a result: it says the counts already hold what the sequence holds.

## Cases, targets and folds (unchanged)

* **Cases:** exactly the rows of the two Round 2 exports `data/research/exports_r2/next_buyer.r2` (190,731 rows, 88,263 positive, walk-forward 2019–2024, 6 folds, gap 60 days) and `data/research/exports_r2/sale_follows_notice.r2` (96,828 rows, 73,896 positive, walk-forward 2024–2025, 2 folds, gap 60 days). Cases, labels, `known_on`, `issuer_cik`, order and fold membership are read from those files, never rebuilt. `company.distress@1` is left out: its pooled run failed calibration through a macro base-rate shift that a different architecture does not address, and keeping it out keeps the number of comparisons small.
* **Lockbox:** no case with `known_on` on or after the target's lockbox start (`2025-01-01`, `2026-01-01`) is exported or read. Nothing here ever tunes on or looks at a lockbox window or at the forward-check window (`2027-01-01..2027-12-31`).
* **Folds:** `oe_research.data.folds` unchanged: train = `known_on <= test_start - (gap + 1)`, test = the calendar year.

## The sequence

For each case at day `t = known_on`, the issuer's **filing events with `known_on <= t`**, newest last, at most the **64 most recent within 730 days** (older tokens are dropped, shorter sequences are padded and masked). Same-day events are included (the case's own filing is one of them); every event is read as first reported and by its own `known_on`, never from a derived or rebuilt table. Tokens are integers only:

| kind | Event | `sub` | `role` | `vbin` | `flag` | Source (as first reported, `known_on <= t`) |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Form 4 open-market buy (P) | 0 | 1 CEO/CFO, 2 other officer, 3 director, 4 10% owner, 5 other | 1–6: dollar value in half-decade bins of `log10` (< 1e3, 1e3–1e4, 1e4–1e5, 1e5–1e6, 1e6–1e7, >= 1e7); 0 unknown | 1 = Rule 10b5-1 | `insider_transaction` + `filing_owner_role`, the same selection as the Round 2 extractor |
| 2 | Form 4 open-market sale (S) | 0 | as above | as above | as above | same |
| 3 | 8-K (one token per accession) | bitmask over Items 1.01, 1.02, 1.03, 2.02, 2.03, 2.05, 3.01, 3.02, 4.01, 4.02, 5.02, 5.07, 7.01, 8.01, 9.01, plus a bit for any other item | 0 | 0 | 0 | `issuer_filing_item` (`form IN ('8-K','8-K/A')`) |
| 4 | NT late-filing notice | 0 | 0 | 0 | 0 | `issuer_filing_item` (`form LIKE 'NT %'`) |
| 5 | Proxy-contest filing | 0 | 0 | 0 | 0 | `contest_filing` by `subject_cik` |
| 6 | Schedule 13D original | Item 4 group (0 none, 1 engagement, 2 deal_or_placement, 3 insider_or_controller, 4 investment_only) by the registered `activist.new_13d_by_intent@1` rules | 0 | 0 | 0 | `schedule13_text_filing` (extractor `R2@research.sc13d_history.v2`, status `ok`, 2015–2024-12) and `schedule13_filing` (`SCHEDULE 13D`, not `/A`, 2024-12-23 on), counted once per accession |
| 7 | Form 144 notice (**`sale_follows_notice` only**) | 0 | from `relationships` | 0 | 0 | `form144_notice` |
| 8 | Item 408 arrangement (**`sale_follows_notice` only**) | 1 adopted, 2 terminated, 3 both | 0 | 0 | 0 | `trading_arrangement` |

Reasons for what is not here: Schedule 13G is left out because before 2025 it is text that nobody has read (it would appear only in the last fold); Form 144 and Item 408 are left out of `next_buyer` because they start in 2023 and the Round 2 `next_buyer` features leave them out; 13F is left out because of the covariate shift measured in Round 2; no prices, no financial-statement facts (those stay in the tabular arm only if `r2_filings` uses them, and it does not).

Each token also carries `age = t - known_on_of_event` in days (0–730), read by the model as `log1p(age) / log1p(730)`. The export is a file of integers keyed by `case_ref`: no names, no free text, no CUSIPs.

## Point-in-time guarantee

The sequence of a case depends only on rows with `known_on <= t`. A PostgreSQL test (`crates/oe-store/tests/postgres.rs`) builds the sequences, then inserts future rows of every source (later Form 4 buys and sales, 8-K items, NT notices, contest filings, 13D filings of both kinds, Form 144 notices, Item 408 arrangements, amendments of earlier Form 4s) and checks that every sequence at an earlier day is bit-for-bit unchanged. The export runs only if that test passes. `oe_research.preflight` refuses a sequence export with a case on or after its lockbox start.

## Arms and the benchmark

Benchmarks, re-fitted in the same run on the same folds and calibration (not read from the earlier result):

* `lgbm_r2_filings`: the `lgbm_free` learner on the `r2_filings` features (25 for `next_buyer`, 22 for `sale_follows_notice`), the frozen winner. It must reproduce `research/results/feature_headroom.v1.md` within `±0.0005` matched log-loss skill over `base` on every fold, otherwise the run is invalid and is reported as such.
* `lgbm_r1_full`: the Round 1 benchmark, for context.
* `resnet_r2_filings`: the `periodic_resnet` learner on `r2_filings`, so that a gain from `seq_plus_tab` can be told apart from "a neural network instead of trees".

Test arms:

* `seq_only`: tokens + `month_sin`, `month_cos` (the two seasonal features already in `base`).
* `seq_plus_tab`: tokens + the `r2_filings` feature columns, standardised exactly as `periodic_resnet` does it (signed `log1p`, clipped z-score from the fitting rows).

## Model (fixed; one architecture, no search over it)

* Token embedding = sum of embeddings of `kind` (9), `sub` (kind 3: the 16 mask bits read as a multi-hot vector through one linear map; the other kinds: direct embedding), `role` (6), `vbin` (7), `flag` (2), plus a linear map of the scaled age. `d_model = 64`.
* A learned `[CLS]` vector first. 2 pre-norm Transformer encoder layers, 4 heads, feed-forward width 128, dropout 0.1, padding masked. No positional encoding beyond the age feature (age carries the timing).
* Output: the `[CLS]` vector (`seq_only`) or `[CLS]` concatenated with a 64-unit linear+ReLU map of the tabular vector (`seq_plus_tab`) → one hidden layer of 64 → one logit.
* Loss: binary cross-entropy. AdamW, weight decay 0.01, batch 512, at most 12 epochs, early stopping patience 2 on the purged inner validation loss, mixed precision on the GPU. Learning rate chosen once per fold on the outer purged `inner_split` from `{3e-4, 1e-3}` (the one hyperparameter that is selected, as for the other learners); everything else is fixed here.
* Each prediction is the mean logit of **two seeds** (seeds `FNV-1a-64("research.sequence_transformer@1|" + target + "|" + year + "|" + arm + "|" + seed)` for seed 0 and 1), each fitted inside the Purged Blocked K-Fold Ensemble: `K = 4` bidirectionally purged and embargoed blocks, per-block early stopping on its own purged 20% inner split, out-of-fold logits of all blocks → the `model_method@2` isotonic calibrator, applied to the mean raw test logit. Identical to `research.feature_headroom@1` §Calibration.

## Comparisons, adoption and stopping

* **Primary comparisons (`k = 4`, Bonferroni `alpha = 0.05 / 4`, two-way month × company bootstrap, 1,000 draws, as in Round 2):** `seq_only` vs `lgbm_r2_filings` and `seq_plus_tab` vs `lgbm_r2_filings`, on `next_buyer` and on `sale_follows_notice`.
* A test arm **graduates** on a target iff all of: (1) matched log-loss skill over `lgbm_r2_filings` `>= +0.015` with the adjusted interval's lower bound `> 0`; (2) positive skill over `lgbm_r2_filings` in at least `5/6` folds (`next_buyer`) or `2/2` (`sale_follows_notice`); (3) pooled walk-forward `ECE <= 0.02` and `|Cox intercept| <= 0.20`; (4) positive skill over `base` with adjusted interval `> 0` that survives 1/company-day weighting and leaving the top 10 companies out.
* Reported for every arm: log-loss, skill over `base` and over `lgbm_r2_filings`, ROC AUC, 10-bin ECE with interval, Cox intercept and slope, per-fold skill, runtime, and `seq_plus_tab` vs `resnet_r2_filings` (not gated).
* **Stopping:** the architecture, token set and hyperparameter grid above are not changed after seeing any test result; a change is a new version (`@2`). On a target where neither arm graduates, sequence models stop there and the `r2_filings` LightGBM stays the frozen model. Graduation changes no frozen model, registration or forward-check window by itself: it would only justify a registered `@2` model spec.
* **Compute budget:** at most **12 Colab compute units** (L4); a hard stop at 12. A run that stops early is reported as incomplete and cannot graduate anything.

## Expected before running

1. `seq_only` falls short of `lgbm_r2_filings` (about `-0.01` to `-0.04`): the counts hold most of what the sequence holds, and a small Transformer on 100k–200k cases is data-limited.
2. `seq_plus_tab` is within `±0.01` of `lgbm_r2_filings`; a graduation (`>= +0.015`) is unlikely, more plausible on `next_buyer` (more cases, more varied histories) than on `sale_follows_notice`.
3. `seq_plus_tab` beats `resnet_r2_filings` by a small margin if the sequence adds anything at all.

## Known limits

Sequences are issuer-level: they say nothing about which insider acts next. Only 13D filings that the rules extractor read are tokens (it passed its blind audit, but a wrong Item 4 group is a wrong token). Tokens older than 730 days or beyond the 64 most recent are not seen. One architecture is tried, so a negative result does not show that no sequence model could help.
