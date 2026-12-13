# Study `research.sc13d_text@1`: reading pre-2025 Schedule 13D text filings

**Round:** 3a (`docs/plans/research-program.md`) · **Written:** 2026-12-13, before any sample was drawn, any filing in it was read, or any extractor code was written · **Data:** SEC filings only (no prices, no House reports)

## Question

Structured (XML) Schedule 13Ds exist only from 2024-12-23. Before that, a 13D is free text or HTML. Can the fields that `activist.new_13d@1` and `activist.new_13d_by_intent@1` use be read from those older filings accurately enough to extend the activist history back to 2015?

## Population

Original Schedule 13D filings (`form` exactly `SC 13D`; `SC 13D/A` excluded) accepted 2015-01-01 through 2024-12-22, listed from the SEC's bulk `submissions.zip` (every company's filing list), one row per accession number. Each filing is read from its complete submission text file (`edgar/data/<cik>/<accession>.txt`): the SGML header plus every document (text or HTML; HTML tags removed). A filing whose documents hold no readable text (a PDF or image only) is counted and left out.

## Sample (drawn by a fixed rule)

* Strata: the ten acceptance years 2015..2024.
* Order within a year: ascending FNV-1a 64 of `"research.sc13d_text@1|" + accession`.
* **Test split:** the first 5 per year (50 filings). **Dev split:** the next 5 per year (50 filings).
* A filing found unreadable is replaced by the next one of the same year in the same order; replacements are listed.

## Fields (per filing)

| Field | Definition | Gated |
| --- | --- | --- |
| `largest_percent` | The largest "percent of class represented by amount in row (11)" stated on any reporting person's cover page | yes |
| `event_date` | "Date of event which requires filing of this statement" | yes |
| `fires` | `largest_percent >= 5` (the `activist.new_13d@1` condition for an original) | yes |
| `item4_group` | The `activist.new_13d_by_intent@1` group (registered rules, first match wins) of the Item 4 "Purpose of Transaction" text | yes |
| `largest_shares` | The largest "aggregate amount beneficially owned" (row 11) | reported |
| `persons` | Number of reporting-person cover pages | reported |
| `subject_cik` | Subject company CIK from the SGML header | reported |

## Gold

* Written by the AI assistant for the **test split before any extractor code exists**, from reading each filing's cover pages and Item 4, and committed (accession and field values only: no names, addresses or document text). A field the filing does not state is gold `none`.
* The gold `item4_group` is the registered rule applied to the Item 4 text as delimited by the reader (from the Item 4 heading to the next item heading).
* The maintainer spot-checks at least 15 test filings; a disagreement is corrected in the gold file before scoring, with a note.
* Dev filings may be read freely while building extractors; they are never scored for the result.

## Extractors

* **E1 (rules):** std-only Rust in `oe-sched13` (ADR 0001), built and tuned on the dev split only.
* **E2 (open-weights LLM on Colab):** run **only if E1 fails a gate.** An instruction-tuned open-weights model of at most 8B parameters with a permissive licence, greedy decoding, JSON output. Model, prompt and post-processing are fixed on the dev split and committed as an addendum to this spec before E2 sees the test split. Only SEC filing text is sent to Colab.
* An extractor may answer `none` for a field; a `none` where the gold has a value counts as wrong.

## Scoring (once per extractor, on the test split)

* `largest_percent` correct when within 0.05 percentage points of gold (or both `none`); `event_date` and `item4_group` exact; `fires` exact.
* **Gate:** for each gated field, accuracy `>= 0.95` (`item4_group`: `>= 0.90`) **and** the Wilson 95% lower bound `>= 0.85` (`item4_group`: `>= 0.75`).
* **Pass:** every gated field meets its gate. Comparisons: one per extractor run (`k <= 2`), reported with every field's accuracy and Wilson interval, and the list of every wrong field.

## What a pass allows

A passing extractor may be run on the whole population to build an `SC 13D` history table (a later, separately versioned step with its own load checks). It does **not** change `activist.new_13d@1`: an event rule over the text history is a new rule version with its own spec. A fail is reported as written; then either E2 runs (if E1 failed) or the pilot stops.

## Expected before running

E1: `event_date` and `largest_percent` above 0.95 (the cover page layout is set by the form), `item4_group` near 0.90 (Item 4 boundaries are the hard part: headings vary, and some filings put Items 4 and 6 together). Main risks: HTML tables that split the row number from its value, and cover pages that state percentages per class or per person in footnotes.
