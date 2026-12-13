# Step `research.sc13d_history@1`: the 2015–2024 Schedule 13D text history

**Follows:** `research.sc13d_text@1` (`research/results/sc13d_text.v1.md`: extractor E1 passed every gate) · **Written:** 2026-12-13, before any filing outside the pilot sample was downloaded or read · **Data:** SEC filings only

## What is built

Extractor E1 (`oe_sched13::extract`, frozen at commit `10d853b`; any change to it = a new version of this step) is run on every filing of the pilot's population: original `SC 13D` filings (form exactly `SC 13D`) accepted 2015-01-01 through 2024-12-22, one row per accession number, as listed from `submissions.zip` (`data/sc13d_text/list.tsv`, 12,874 rows on 2026-12-13).

For each filing: download the complete submission text file under the SEC rate limiter, read it with `oe_sched13::text::read_submission`, run E1, and keep one row: accession, listed CIK, Eastern acceptance date and time, subject CIK, filer CIKs, event date, largest percent, largest shares, persons, Item 4 group, the Item 4 text (as delimited by E1, at most 20,000 characters), the SHA-256 and size of the downloaded file, and a status (`ok`, `unreadable`, `not_13d`, `missing`). Raw files are not kept. Rows go to the ledger table `schedule13_text_filing` (append-only; a re-run inserts only new accessions), tagged with the extractor version `E1@research.sc13d_text.v1`.

## Load checks (all must hold for the table to be marked `accepted`)

| Check | Measure | Pass |
| --- | --- | --- |
| C1 coverage | rows with status `ok` / population | >= 0.95 |
| C2 fields present | among `ok` rows: largest percent present; event date present; Item 4 span found | each >= 0.95 |
| C3 plausible | among `ok` rows with an event date: event date on or before the acceptance date and no more than 10 years before it | >= 0.97 |
| C3b subject | among `ok` rows: subject CIK present | >= 0.99 |
| C4 audit | 30 filings drawn from the population outside the pilot sample (ascending FNV-1a 64 of `"research.sc13d_history@1|" + accession`, first 30 readable), read by the AI assistant **before E1's answers for them are looked at**; gold written and committed first; scored on largest percent (±0.05 pp), event date, fires (>= 5) and Item 4 group | each field >= 28/30 |

A row whose event date fails C3 keeps its date and is flagged `event_date_suspect`; a later rule must leave flagged dates out. Every check and its count is written to the load log (`schedule13_text_load`) and to `research/results/sc13d_history.v1.md`.

## What it allows

If every check passes, the table may be read by later, separately versioned rules and studies (for example an `activist.new_13d` version or an `activist.new_13d_by_intent` study version reaching back to 2015). This step changes no event rule, alert, study or model. If a check fails, the table is kept but marked `not_accepted`, and nothing downstream may read it until a new version passes.

## Known limits, stated before the run

* Amendments (`SC 13D/A`) are not read, so later changes of purpose or holding are not in the table.
* The audit's author also wrote E1 (as in the pilot), so the audit is an upper bound. A maintainer check of the audit gold is welcome but not a gate.
* Filings that are PDF-only, or missing from the archive at their listed path, count against C1.
