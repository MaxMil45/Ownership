# Method `model_method@4`

**Governs:** Pre-registered research models under ADR 0016 with a forward lockbox scored from a logged, frozen tree ensemble. **Written:** 2026-12-13, before any code, artifact freeze or forward run that uses it.

`model_method@4` is `model_method@3` (`models/method.v3.md`) with §3 (Forward Lockbox & Live Scorecard) replaced. The estimator, the matched arms, the `oe.tree_ensemble.v1` artifact, the std-only Rust scorer, the Purged Blocked K-Fold Ensemble calibration (`K = 4`), the metrics, the two-way `(month × company)` bootstrap and the live-decay rule apply as written in `method.v3.md`.

## Why

A read-only audit on 2026-12-12 found that the forward check of `model_method@3` (`insider.next_buyer@2`, `insider.sale_follows_notice@3`) cannot give a valid confirmation:

1. **The window started before the freeze.** The lockbox ran from 2026-11-01, but the artifacts were frozen on 2026-12-12. Cases from the first six weeks were public before the model was fixed.
2. **Predictions were not logged.** The scorecard re-scored cases from the current database at opening time. Anything that changes a case's features later (registry relinks, amendments, code changes) would change the scored prediction, and nothing showed which predictions existed before the outcomes did.
3. **No completeness lag.** A case counted as resolved as soon as `known_on + horizon <= ledger_date`, where `ledger_date` is the latest acceptance date of any filing. Late or missing daily indexes (the SEC index after 2026-12-04 was still unpublished on 2026-12-11) would silently turn missing outcomes into `y = 0`.
4. **An early-open route.** `--allow-early-open` and the spec wording "or on explicit maintainer command" allowed the single look to be spent on a partial window.

`insider.next_buyer@2` and `insider.sale_follows_notice@3` are therefore **retired without a lockbox look** (their window `2026-11-01..2027-10-31` stays unopened and is never opened by any version). Their walk-forward evidence is unchanged.

## §3 Forward Lockbox, Prediction Log & Scorecard (replaces `method.v3.md` §3)

### 3.1 Freeze before the window

* The artifact is trained strictly on cases with `known_on <= lockbox_start - (horizon_days + embargo_days + 1)` whose label window has closed in the ledger used for training.
* A **freeze registration** `models/frozen/<name>.v<N>.freeze` (artifact SHA-256, freeze date, `trained_through`) is committed to the repository **before `lockbox_start`**. The Rust scorer compiles it in and refuses to log or open when the artifact's SHA-256 differs from the registered one, when the registration is missing, or when the registered freeze date is not strictly before `lockbox_start`.
* The artifact is never retrained or replaced during the window. A changed artifact is a new model version with a new window.

### 3.2 Prediction log (append-only, hash-chained)

* Every forward case is **logged once** in the database table `forward_prediction` the first time the scorecard sees it: model id, case reference, `known_on`, issuer, month, the exact base and full feature vectors, both calibrated probabilities, the artifact SHA-256, the log time, and a SHA-256 hash chain (`row_hash = SHA-256(prev_hash | fields)`, per model, in log order). The table refuses `UPDATE`, `DELETE` and `TRUNCATE`.
* Logging reads only feature data; it never reads or stores the label.
* **Input freshness** (clarification committed 2026-12-13, before any registration or logged row): a case is logged only once the 8-K item table (`issuer_filing_item`, refreshed weekly from the SEC's bulk submissions file) reaches `known_on - 1`, so the logged features see the same 8-K history the training data did. Until then the case waits; the log deadline still applies.
* **Log deadline `D_log = 14` days:** a case counts in the lockbox only if its prediction was logged on or before `known_on + 14` (US Eastern date of `logged_at`). Cases logged later are kept in the log but marked late and left out of the evaluation.
* **Anchors:** the scorecard reports the chain head (count and last `row_hash`). `oe model-scorecard <name> --anchor` appends `date, model, count, head` to `models/forward/anchors.tsv`; committing that file gives the log a public timestamp. Anchors are recommended monthly; they are evidence, not a gate.

### 3.3 Completeness lag and ledger coverage

* **Completeness lag `L = 14` days:** a case's label is resolved only when `known_on + horizon_days + L <= ledger_date`.
* The window is ready to open only when `ledger_date >= lockbox_end + horizon_days + L`.
* **Coverage check:** every weekday from `lockbox_start` through `lockbox_end + horizon_days` that is not a US federal holiday (observed) must have at least one Form 4 in the ledger and, for a model whose population is Form 144 notices, at least one Form 144. If any such day is missing, the scorecard refuses to open (the look is not spent) and lists the days; they must be loaded first.

### 3.4 Single look, no early route

* The lockbox opens **once**, only after the readiness date and the coverage check pass. There is no override flag and no interim look.
* At opening the scorecard first checks the log: the hash chain is recomputed, and every logged feature vector is re-scored with the registered artifact and must reproduce the logged probabilities within `1e-12`. Any failure stops the opening before a label is read (the look is not spent).
* **Evaluation set:** cases logged in time (`D_log`) whose `known_on` is in the window and which the current extraction still produces with a resolved label. The logged probabilities are scored against the current labels.
* **Coverage rule:** let `E` be the window's resolved cases in the current extraction and `G` the cases logged in time. If `|G ∩ E| / |E| < 0.90` or `|G ∩ E| / |G| < 0.90`, the verdict is `not_shown` (reason `log_coverage`) whatever the metrics; the look is spent and the metrics are recorded.
* The Pass / Kill / Not shown rules are the spec's. The window is marked spent in `model_run` for every version of the model.

### 3.5 Live decay

Unchanged from `method.v3.md` §3, with `L` applied to "resolved".
