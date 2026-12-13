# Result: `research.sc13d_text@1` (pre-2025 Schedule 13D text pilot), extractor E1

**Spec:** `research/specs/sc13d_text.v1.md` (commit `ecbb70d`, before any sample was drawn) · **Run:** 2026-12-13, once · **Data:** SEC filings only (no prices, no House reports, nothing sent to Colab)

## Order of work

| Step | Commit |
| --- | --- |
| Spec pre-registered | `ecbb70d` |
| Sampler (`oe sc13d-text list|fetch|show`) and the 50-row test gold, before any extractor code | `52e69b6` |
| Item 4 line spans of the test gold (`research/gold/sc13d_text.test_spans.v1.tsv`), before any extractor code | `4206ef1` |
| E1 (`oe_sched13::extract`, `oe_sched13::pattern`), built on the dev split only, committed before scoring | `e3a1da3` |
| One scoring run (`oe sc13d-text score`) | this file |

Population: 12,874 original `SC 13D` filings accepted 2015-01-01..2024-12-22 (from `submissions.zip`; 1,053 to 1,558 a year). The sample has 5 test and 5 dev filings per year. One filing was unreadable (HTTP 404 at its archive path) and was replaced by the next in sample order, as listed in `research/gold/sc13d_text.sample.v1.tsv`.

## Result

| Field | Gated | Right | Accuracy | Wilson 95% | Gate |
| --- | --- | --- | --- | --- | --- |
| `largest_percent` (±0.05 pp) | yes | 50/50 | 1.000 | [0.929, 1.000] | met (>= 0.95, lower >= 0.85) |
| `event_date` | yes | 50/50 | 1.000 | [0.929, 1.000] | met (>= 0.95, lower >= 0.85) |
| `fires` (>= 5%) | yes | 50/50 | 1.000 | [0.929, 1.000] | met (>= 0.95, lower >= 0.85) |
| `item4_group` | yes | 50/50 | 1.000 | [0.929, 1.000] | met (>= 0.90, lower >= 0.75) |
| `largest_shares` | no | 49/50 | 0.980 | [0.895, 0.996] | reported |
| `persons` | no | 50/50 | 1.000 | [0.929, 1.000] | reported |
| `subject_cik` | no | 50/50 | 1.000 | [0.929, 1.000] | reported |

**Verdict: E1 passes every gate. E2 (the Colab LLM) is not run, as the spec requires.**

The only wrong field: `0001193125-16-588873`, `largest_shares`. Gold is 0; E1 answered none. The row 11 cell reads `0 1` (the value plus a footnote marker), and E1 took it for a bare row number. This field is reported, not gated. It is not fixed here, because a fix made after scoring would be tuned on the test split.

## What this result does and does not show

* **The gold and the extractor have the same author.** The AI assistant wrote the test gold, then E1. E1 was tuned on the dev split only, but its author had already read the 50 test filings. What was learned about their layouts (glued footnote markers, a percentage with no `%` sign, several classes on one cover) may have shaped the rules. The 50/50 agreement is therefore an upper bound on E1's accuracy on unseen filings. The maintainer's spot check (below) is the independent part.
* **`item4_group` mostly checks the implementation.** The gold group is the registered rule applied to the text between the Item 4 and Item 5 headings, with spans fixed by reading. E1 uses the same boundary rule, and its pattern matcher gives the same groups as Python `re` on all 50 dev texts. The 50/50 shows that E1 finds the same span and applies the rules faithfully. Whether those rules capture intent was settled when `activist.new_13d_by_intent@1` was registered; this pilot does not test it.
* **`fires` was trivially met.** Every test filing states a largest percentage of 5% or more. The test cannot show whether E1 separates filings under 5% (a 13D under 5% occurs, as one dev filing at 2.33% shows).
* **50 filings bound the error rate loosely.** The Wilson lower bound of 0.929 means E1 could still misread up to about 7% of filings of these kinds. Rare layouts (PDF-only filings, scanned pages, non-English covers) are outside the readable population by construction.
* **Order deviation:** the spec has the maintainer spot-check at least 15 test gold rows *before* scoring. The scoring ran before that check. If the maintainer finds a gold error, it will be corrected with a note and the score re-reported next to this one. This first score will not be replaced.

## What a pass allows (from the spec)

E1 may be run on the whole population to build an `SC 13D` history table. That is a later, separately versioned step with its own load checks, and it needs the full submission files (about 12,900 downloads under the 8 req/s limit, under an hour at the measured 7.9/s; the files are large, so disk use should be checked first). It does not change `activist.new_13d@1`: an event rule over the text history is a new rule version with its own spec.

## How to reproduce

```
oe sc13d-text list            # needs data/sec/submissions.zip (oe sec-filing-items downloads it)
oe sc13d-text fetch           # the fixed sample, 100+ downloads
oe sc13d-text extract --split dev
oe sc13d-text score           # writes data/sc13d_text/score.e1.md
```

## Addendum, 2026-12-13: spot check of the test gold (re-read by the AI assistant, not independent)

The spec asks the maintainer to spot-check at least 15 test gold rows. At the maintainer's request the AI assistant re-read 18 of the 50 test filings, blind to the gold: the filings were chosen by the SHA-256 of `"spot|" + accession` (the 18 smallest), and event date, largest percent, largest shares, number of reporting persons and the Item 4 span and group were read afresh from the filing text before the gold was opened.

**Result: 18 of 18 rows are right.** One first reading differed (`0000921895-23-002462`, a 10-person cover): it read 8.5% and 8,974,245 from the first five rows only; the remaining rows show 16.5% and 17,437,375, which is what the gold says. That was a reading slip, not a gold error. No gold row was changed and the pilot score stands.

**This does not replace the independent check.** The same author wrote the gold, the extractor and this re-read, so it can only catch slips, not a shared misunderstanding of a form. The maintainer's own spot check of at least 15 rows remains open and is still owed.

### Second pass, same day: the other 32 rows

The remaining 32 test filings were then re-read the same way (cover pages and Item 4 first, gold opened afterwards). **All 32 match the gold on every field: 0 differences.** With the first 18, all 50 test gold rows have now been re-read: 50 of 50 right after the one reading slip above. It is still the same author re-reading, so the independent maintainer spot check is still open; it can now be done on any 15 rows.
