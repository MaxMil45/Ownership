# research.sc13d_history@2: result

**Status: accepted** (2026-12-13). Spec: `research/specs/sc13d_history.v2.md` (committed first, `4e0d5dc`); rules R2 committed before the audit was drawn (`63e0111`); audit gold committed before scoring (`16b5a03`). SEC filings only; no Colab.

## Blind audit (C4), scored once

60 filings outside the pilot sample and the `@1` audit. Gate: accuracy >= 0.95 (Item 4 group 0.90), Wilson 95% lower bound >= 0.85 (0.75).

| Field | Right | Accuracy | Wilson 95% |
| --- | --- | --- | --- |
| `item4_group` | 60/60 | 1.000 | [0.940, 1.000] |
| `largest_percent` | 59/60 | 0.983 | [0.911, 0.997] |
| `event_date` | 59/60 | 0.983 | [0.911, 0.997] |
| `fires` | 60/60 | 1.000 | [0.940, 1.000] |
| `largest_shares` (not gated) | 58/60 | 0.967 | [0.886, 0.991] |

All four wrong values are typos in the filings (decimal comma "19,3%", "27,073.122" shares, a footnote digit glued to a zero, a date written "18th August 2020"). `@1` failed this same field at 27/30.

## Full run (12,874 listed `SC 13D` filings)

| Check | Count | Rate |
| --- | --- | --- |
| C1 coverage | 12824/12874 | 0.9961 |
| C2a percent present | 12736/12824 | 0.9931 |
| C2b event date present | 12638/12824 | 0.9855 |
| C2c Item 4 span found | 12627/12824 | 0.9846 |
| C3 date plausible | 12613/12638 | 0.9980 |
| C3b subject CIK | 12824/12824 | 1.0000 |

Status: ok 12,824, missing 42 (404 at the index path), unreadable 8. Item 4 groups: investment_only 6,316; deal_or_placement 3,108; engagement 1,721; insider_or_controller 1,480; no_text 199; none 50. Rows are in `schedule13_text_filing` with extractor `R2@research.sc13d_history.v2`; raw files kept in `data/sc13d_text/raw/` (not committed).

## Limits

The audit reader also wrote R2, so the audit is an upper bound. Amendments (`SC 13D/A`) are not read. Acceptance changes no event rule, alert, study or model; later versioned work may read the table.
