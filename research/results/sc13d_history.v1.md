# Result: `research.sc13d_history@1`. Stopped at the blind audit (C4 failed)

**Spec:** `research/specs/sc13d_history.v1.md` (commit `6628f54`, before any filing outside the pilot sample was downloaded) · **Run:** 2026-12-13 · **Data:** SEC filings only

## Order of work

| Step | Commit |
| --- | --- |
| Spec pre-registered | `6628f54` |
| Audit drawn (`oe sc13d-text audit-fetch`: the first 30 filings in audit order were all readable) and read; audit gold written before E1 ran on any of them; history and load commands; migration `0039_schedule13_text` | `126337c` |
| C4 scored once (`oe sc13d-text audit-score`) | this file |

## C4: E1 (frozen at `e3a1da3`) on the blind audit

| Field | Gated | Right | Pass at |
| --- | --- | --- | --- |
| `largest_percent` | yes | 30/30 | 28 |
| `event_date` | yes | 29/30 | 28 |
| `fires` | yes | 30/30 | 28 |
| `item4_group` | yes | **27/30** | 28 |
| `largest_shares` | no | 29/30 | |
| `persons` | no | 30/30 | |
| `subject_cik` | no | 30/30 | |

**C4 failed (`item4_group` 27/30).** As the spec says, a failed check means the table is `not_accepted`, whatever C1–C3 show. So the full 12,874-filing run was not made under this version, and nothing downstream may read a `@1` table.

### Every wrong field

| Accession | Field | Gold | E1 | Why |
| --- | --- | --- | --- | --- |
| 0000950170-22-010769 | `item4_group` | deal_or_placement | investment_only | A sentence in Item 6 begins "Item 4 above summarizes…". E1 takes the *last* line starting with "Item 4" as the heading, so it read Item 6 instead of Item 4. |
| 0000950170-22-010766 | `item4_group` | deal_or_placement | investment_only | Same filer and layout. |
| 0001654954-21-004737 | `item4_group` | deal_or_placement | no_text | The heading is written "Items 4."; E1 accepts only "Item 4". |
| 0001193125-18-356778 | `event_date` | 2018-09-28 | none | The date is misspelled "Setember 28, 2018". |
| 0001104659-21-132497 | `largest_shares` (reported) | 20471310 | none | Row 11 splits its label over two lines, and the value sits after a `|` on the second. |

## What this shows

* **The pilot's 50/50 on `item4_group` was optimistic, as its result warned.** The "last Item 4 heading" rule was written for a pilot *test* filing whose Item 3 began "Item 4 below…". On new filings the opposite case appears ("Item 4 above…" in Item 6), and the rule picks the wrong span. This is the leakage the pilot named: its author had read the test filings. The audit, drawn fresh and scored once, is the better estimate. On these 30 filings E1 got 27/30 for Item 4 group (90%; Wilson 95% range 74–97%) and 29/30 for the event date.
* **The cover-page fields held.** Largest percent and fires were 30/30, including the first filing in either sample under 5% (largest 2.9%: correctly not fired).
* **Two of the three Item 4 misses come from one filer** (the same layout twice). The audit counts filings, not filers.

## What would come next (not started; needs the maintainer's word)

A version `@2` would need its own spec, committed first. It would fix:
* **Item 4 heading:** a line that begins "Item 4" or "Items 4", followed by a heading word (Purpose) or punctuation, not by a sentence ("above", "below", "of this").
* **Span:** the Item 4 heading that is followed by an Item 5 heading.
* **Misspelled month names.**

`@2` also needs a fresh blind audit, with a new draw salt and a larger sample if the gate is to say more. This audit has now been seen, so it can no longer test a version tuned on it. Keeping the downloaded raw files (about 3 GB for 12,874 filings) would let later versions re-run without downloading everything again.
