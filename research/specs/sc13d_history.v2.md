# Step `research.sc13d_history@2`: the 2015–2024 Schedule 13D text history, rules version 2

**Replaces:** `research.sc13d_history@1` (`research/results/sc13d_history.v1.md`: stopped, C4 failed on Item 4 group 27/30) · **Written:** 2026-12-13, before any rules-v2 code and before the new audit was drawn · **Data:** SEC filings only

## What changes from version 1

The extractor is **R2** (rules version 2), a new function beside E1 in `oe_sched13::extract`. E1 stays as it was, so the pilot and the `@1` audit can still be reproduced. R2 differs from E1 only in these four rules:

1. **Item heading.** A line is an `Item n` heading when it starts (after `|` and spaces) with `Item` or `Items`, optionally `No.`, then the single digit `n` (not followed by a letter or digit), and what follows (after any `.`, `:`, `)`, `|`, `-`, dashes and spaces) is empty, or starts with an upper-case letter, a digit or `(`. A line like `Item 4 above summarizes…` (next word lower-case) is not a heading.
2. **Item 4 span.** Among the Item 4 headings, take the last one that has an Item 5 heading somewhere after it. The span runs to the first Item 5 heading after it. If no Item 4 heading has an Item 5 heading after it, take the last Item 4 heading and end at the next heading of Item 6 to 9. If there is none of those either, there is no span (`no_text`).
3. **Month names.** A token of at least five letters that is one edit (insert, delete or substitute) away from a full month name counts as that month (`Setember`). The date still needs a day and a four-digit year after it.
4. **Split row-11 label.** When a line in a row-11 value window contains "reporting person", only the text after the last "person(s)" on that line is read as a value.

Everything else (cover regions, percentages, row windows, event-date search order, intent rules) is unchanged.

## Development material

R2 may be built and tuned on everything already seen: the pilot's dev and test splits (`research/gold/sc13d_text.*`) and the `@1` audit (`research/gold/sc13d_history.audit.v1.tsv`). Their R2 scores are reported but are not gates.

## Gate: a fresh blind audit (C4)

* **Sample:** 60 filings from the population, leaving out the pilot sample and the `@1` audit. Order: ascending FNV-1a 64 of `"research.sc13d_history@2|" + accession`. Take the first 60 readable (same readability rule as before); replacements listed.
* **Gold:** written by the AI assistant from reading each filing, before R2 is run on any of them, and committed before scoring. Same columns and rules as the `@1` audit gold (the Item 4 group is the registered rule on the true Item 4 text).
* **Pass:** each gated field (largest percent ±0.05 pp, event date, fires, Item 4 group) has accuracy `>= 0.95` (Item 4 group `>= 0.90`) and Wilson 95% lower bound `>= 0.85` (Item 4 group `>= 0.75`), the pilot's gate. Scored once.

## Build and load checks

If C4 passes, R2 is run on all 12,874 listed filings (`oe sc13d-text history`). The downloaded submission files are kept, under `data/sc13d_text/raw/` (never committed), so a later version can re-run offline. The loaded rows carry extractor `R2@research.sc13d_history.v2`. Checks C1 (coverage >= 0.95), C2 (fields present >= 0.95 each), C3 (plausible event dates >= 0.97), C3b (subject CIK >= 0.99) and C4 are as in `@1`. The table is `accepted` only if every check passes. What acceptance allows is also unchanged: later versioned rules and studies may read it, and this step changes no event rule, alert, study or model.

## Known limits

The audit's reader also wrote R2, so the audit is an upper bound. Amendments (`SC 13D/A`) are still not read.
