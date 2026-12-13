# research.sequence_transformer@1: result

**Status: no sequence arm graduated, on either target.** Spec `research/specs/sequence_transformer.v1.md` (committed first, `9aef06a`; one clarification before any run, `265293f`). Run on Colab L4, 2026-12-13, 14:39 to 15:12 (about 35 minutes); complete (both targets, every fold, both seeds, no budget stop). SEC filings only. Aggregate figures only; per-case predictions stay local.

## What was tested

A 2-layer Transformer (80k parameters) over the issuer's 64 most recent filing events (Form 4 buys and sales, 8-Ks by item, NT notices, proxy-contest filings, Schedule 13D, and for the notice target Form 144 and Item 408), against the frozen `lgbm_free` on `r2_filings`, on the same cases, folds and Purged Blocked K-Fold Ensemble calibration. `seq_only` reads the sequence plus month of year; `seq_plus_tab` adds the `r2_filings` features. Graduation needed `>= +0.015` matched log-loss skill over the benchmark with an adjusted (`k = 4`) interval above zero, plus the fold, calibration and robustness gates.

## `insider.next_buyer` (190,731 cases, 6 folds 2019-2024)

Benchmark reproduction: **OK** (every fold within 0.00001 of Round 2).

| Arm | Log-loss | AUC | ECE | Skill over `lgbm r2_filings` (adjusted 95% interval) | Folds positive |
| --- | --- | --- | --- | --- | --- |
| `lgbm_free` on `r2_filings` (reference) | 0.56974 | 0.7717 | 0.0147 | | |
| `seq_only` | 0.61180 | 0.7135 | 0.0113 | -0.0738 [-0.1108, -0.0172] | 0/6 |
| `seq_plus_tab` | 0.57470 | 0.7631 | 0.0098 | -0.0087 [-0.0355, +0.0342] | 2/6 |
| `periodic_resnet` on `r2_filings` | 0.58159 | 0.7599 | 0.0149 | -0.0208 [-0.0415, -0.0007] | |

`seq_plus_tab` over `periodic_resnet` on the same tabular features: +0.0118 [-0.0101, +0.0395] (not gated).

## `insider.sale_follows_notice` (96,828 cases, 2 folds 2024-2025)

**Benchmark reproduction failed on one fold, so by the spec this target's run is invalid:** re-fitted `lgbm_free` on `r2_filings` gave matched skill over `base` of 0.15059 for 2024 against 0.14748 in Round 2 (difference +0.0031 against a tolerance of 0.0005); 2025 reproduced exactly (0.11821). Same LightGBM version (4.6.0) and hardware class as Round 2; the cause is not known. The re-fitted benchmark is the stronger of the two, so the difference does not favour the sequence arms.

| Arm | Log-loss | AUC | ECE | Cox intercept | Skill over `lgbm r2_filings` (adjusted 95% interval) | Folds positive |
| --- | --- | --- | --- | --- | --- | --- |
| `lgbm_free` on `r2_filings` (reference) | 0.28154 | 0.9065 | 0.0173 | +0.096 | | |
| `seq_only` | 0.36028 | 0.8323 | 0.0125 | -0.124 | -0.2797 [-0.3772, -0.2000] | 0/2 |
| `seq_plus_tab` | 0.28798 | 0.9014 | 0.0162 | +0.234 | -0.0229 [-0.0516, +0.0038] | 1/2 |
| `periodic_resnet` on `r2_filings` | 0.28964 | 0.9001 | 0.0143 | +0.187 | -0.0288 [-0.0549, -0.0075] | |

## Reading

* **The sequence alone is worse than the hand-built counts**, clearly: `-0.074` and `-0.280` against the benchmark, intervals below zero. The pre-registered expectation (`-0.01` to `-0.04`) was too mild.
* **Adding the tabular features closes most of the gap but never passes the benchmark:** `-0.009` and `-0.023`, intervals include zero, positive in 2 of 6 and 1 of 2 folds. Expected before running: within `±0.01`; reached on `next_buyer` only.
* **Order and timing add nothing measurable on top of the counts.** `seq_plus_tab` over `periodic_resnet` is `+0.012` and `+0.006`, intervals include zero.
* On `sale_follows_notice`, `seq_plus_tab` fails calibration (Cox intercept `+0.234`, limit 0.20), and several of its blocks trained to the 12-epoch cap, so it may be under-trained. The spec fixes the architecture and the cap for this version and forbids changing them after seeing results; a longer cap would be an `@2`.
* The adoption rule says sequence models stop on both targets; the `r2_filings` LightGBM stays the frozen model. Nothing frozen, registered or alerting changes.

## Limits

One small architecture, one set of tokens, two seeds. Sequences are issuer-level and cannot tell which insider acts next. Only 13D filings the rules extractor read are tokens (a case in 2016 has about a year less 13D history than later ones, because the text history starts in 2015). The `sale_follows_notice` benchmark check failed, so that half is reported but not valid under the spec. The spec's 12-unit budget was not reached (about 35 minutes of L4).
