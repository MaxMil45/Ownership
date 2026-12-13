# `company.leadership_change@2`

**Status:** pre-registered 2026-12-11 (before any code or run of the text reader); **acceptance test FAILED 2026-12-11, not adopted** (see "Result" at the end) · **Replaces:** `company.leadership_change@1` only if the acceptance test below passes (it did not) · **Store:** `crates/oe-store/src/leadership.rs` · **Reader:** `crates/oe-edgar/src/item502.rs`

## Question it answers

Version 1 says "an 8-K with Item 5.02 was filed". Version 2 also says, from the filing's own words, **what kind of change** it reports (someone left, someone joined, pay only), **who** (the name as written) and **which role** (CEO, CFO, director, ...), and links the person to the company's insiders when the name matches one of them. Facts as written, never a reason ("because...") and never a signal to buy or sell (ADR 0016 section 7).

## Input

1. The set is version 1's: original Form `8-K` filings listing Item 5.02 in the SEC's item list (`issuer_filing_item`), filed from 2015-01-01 by a company with Forms 3/4/5 in the ledger.
2. The filing's **primary document** (the SEC's `primaryDocument` of that filing), downloaded under the shared 8 requests a second limit. Only the **Item 5.02 section** is kept (a few KB; the whole 8-K is not stored): the text from the heading "Item 5.02" up to the next heading "Item <number>" (or "SIGNATURE"), cut at 20,000 characters, markup removed, whitespace folded.
3. A filing whose primary document cannot be read, or has no "Item 5.02" heading, is stored as `unreadable` with the reason. It still shows as a version 1 event. Unreadable filings are counted and reported, never guessed.

## What is read (fixed word lists, case-insensitive, sentence by sentence)

A sentence is cut at ". " followed by a capital letter or at a line break.

- **Departure:** the sentence contains one of: `resign`, `retire`, `step down`, `stepping down`, `will not stand for re-election`, `not stand for re-election`, `not be standing for re-election`, `removed`, `terminat` together with `employment` or `service`, `cease to serve`, `ceased to serve`, `departure`, `passed away`, `death of`.
- **Appointment:** the sentence contains `appointed`, `elected`, `named`, `promoted`, `designated`, `hired` or `has joined` followed within 120 characters by a role word, or a role word followed within 60 characters by `will serve`, `has been appointed`, `has been elected`.
- **Pay only:** the section has neither of the above, and contains one of `compensation`, `employment agreement`, `bonus`, `severance`, `equity award`, `incentive plan`, `retention`, `salary`.
- **Other:** none of the three.
- One filing can hold several changes (one per sentence that matches); the filing's kind list is the set of kinds found.
- **Role words:** `chief executive officer`, `ceo`, `chief financial officer`, `cfo`, `chief operating officer`, `coo`, `chief accounting officer`, `principal accounting officer`, `controller`, `general counsel`, `president`, `chair`, `chairman`, `chairwoman`, `executive chair`, `lead independent director`, `director`, `secretary`, `treasurer`, `chief` followed by any word and `officer`. A sentence's role is the first role word found; with none, the role is empty.
- **Person:** in a matching sentence, the first run of two to four capitalised words (a single capital letter with a full stop counts as a word), optionally after `Mr.`, `Ms.`, `Mrs.`, `Dr.`, that is not a company name or role (a run containing `Inc`, `Corp`, `LLC`, `Company`, `Board`, `Committee`, `Item`, `Form`, `Securities`, `Exchange`, `Act`, or made only of role words is skipped). The name is kept as written; titles and degrees are dropped. With none found, the person is empty.
- **Link to an insider:** the person's name tokens (`oe_core::text::name_tokens`) match a name filed on that company's Forms 3/4/5 (`filing_owner_role` with the same issuer), by the same rule as the registry (`tokens_match`, nicknames allowed). One match links; two or more different people leave the change unlinked ("ambiguous"). A person who never filed (a new hire) is not linked.

## Acceptance test (fixed now, applied once, before anything is shown)

1. Draw **50** filings with seed `5020001` (the filing's accession number hashed with FNV-1a; the 50 smallest hashes) from the readable filings filed 2024-01-01 to 2026-11-30 (the modern HTML format).
2. A person (the maintainer or the AI assistant, saying which) reads each section and records, for every extracted change: kind right or wrong; person right (the person the sentence is about), wrong, or none; role right, wrong or none. Changes the reader missed are counted as **missed**.
3. The extracted names and roles are shown in the product only for the field that reaches **at least 90%** of extracted values right (kind, person and role judged separately). A field below 90% is not shown; the event then reads like version 1 plus the kinds that passed.
4. The sample, the verdicts and the numbers are kept in `data/review/leadership-sample-checked.tsv` and written into the ADR addendum. The sample is **not** redrawn after a rule is changed; a changed word list is `company.leadership_change@3` and a new sample.
5. Also reported (no threshold): the share of filings unreadable, the share of readable filings with kind `other`, and how many changes were missed in the 50.

## Point-in-time `known_on` and receipts

As version 1: `known_on` is the 8-K's filing date (US Eastern); the receipt is the filing's index page. The kept section is derived from the filing, so a re-read of the same filing gives the same result; the stored text carries the SHA-256 of the section.

## Alert key and feed

`company.leadership_change@2|<issuer_cik>|<accession>`. Only after the acceptance test. Not delivered live (no live 8-K feed).

## Known limitations

- Free text: sentences with several people, "effective" dates in another sentence, and exhibits (an employment agreement is often only an exhibit) are not read.
- A routine annual-meeting election is an `appointment` of directors; the headline says "elected", not "joined".
- Companies without insider filings are left out, as in version 1.

## Result of the acceptance test (2026-12-11)

Sample: the 50 readable filings with the smallest hashes (seed `5020001`) filed 2024-01-01 to 2026-11-30 (all 50 of the first 50 listed were readable). Reader and judge: the AI assistant (the same author as the reader, so the maintainer should spot-check `data/review/leadership-sample-checked.tsv`, one line per extracted change). One implementation fault was found after the first look at the sample and fixed before judging: the item's printed title ("Departure of Directors or Certain Officers; ...") was read as part of the section and produced false departures; the title lines are now dropped as part of finding the section. No word list was changed. The 50 filings were then read again from the SEC with the fixed section finder.

| Field | Extracted | Right | Share | Needed |
|---|---|---|---|---|
| Kind (departure/appointment) | 88 changes | 59 | 67% | 90% |
| Person | 46 shown (42 empty) | 24 | 52% | 90% |
| Role | 46 shown (42 empty) | 31 | 67% | 90% |

Also: 21 changes in the 50 filings were missed; 0 of 50 filings were unreadable; filings read as `pay` or `other` that really report a person joining or leaving: 6 (3, 7, 21, 30, 34, 45 of the sample).

**Verdict:** no field reaches 90%, so by the rule above nothing from this reader is shown and `company.leadership_change@1` stays as it is. The reader code (`oe_edgar::item502`, `oe leadership-list|read|show`) and the table of primary documents (`eight_k_document`) stay in the repository as the starting point of `@3`.

Faults seen (for `@3`, to be pre-registered with a new sample before any change): "appointment" and "announced the appointment of" are not matched (only "appointed"); "directors" does not match the role word "director"; sentences cut at line breaks inside a name or sentence; boilerplate about employment agreements, severance and "or until he earlier resigns" counted as departures; the company's name taken as the person when the sentence starts "the Board of Hubbell Incorporated appointed ..."; the first role word of a sentence is often the person's old or an unrelated role; "depart", "cease serving", "assume the role", "separate from service", "not to stand for re-election" are missing from the lists.
