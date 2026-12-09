# `company.leadership_change@1`

**Status:** active · **Store:** `crates/oe-store/src/leadership.rs` · **Feed:** `crates/oe-cli/src/events_db.rs` (`oe events-build`)

## Question it answers

Did a company whose insiders file Forms 3/4/5 report a change among its directors or officers on Form 8-K (Item 5.02)? Shown next to the insiders' trades, so a reader sees that the people running a company changed, and when the market was told.

Item 5.02 is "Departure of Directors or Certain Officers; Election of Directors; Appointment of Certain Officers; Compensatory Arrangements of Certain Officers". One item covers all four; the filing's text says which. This version does not read the text.

## Definition

An event fires for each `(issuer_cik, accession)` where:

1. **The filing:** an original Form `8-K` (not `8-K/A`: amendments mostly add details to a change already reported) lists Item `5.02` in the SEC's own item list (`items` in the bulk `submissions.zip`, table `issuer_filing_item`, loaded by `oe sec-filing-items`).
2. **A company with insiders:** the company has at least one Form 3/4/5 filing in the ledger (`ownership_issuer`), so the event sits beside insider data.
3. **Dates:** filed on or after 2015-01-01 (the ledger's insider history starts then).

## Point-in-time `known_on` and receipts

- `known_on` is the filing date the SEC lists for the 8-K (`filingDate`, US Eastern), the day the market was told.
- Receipt: the filing's index page, `https://www.sec.gov/Archives/edgar/data/<cik>/<accession without dashes>/<accession>-index.htm`.
- Details list the other items of the same 8-K (for example 5.07, shareholder votes; 9.01, exhibits), which often say why the 8-K was filed.
- Alert key: `company.leadership_change@1|<issuer_cik>|<accession>`.
- Company name and ticker: the latest as filed on the company's Forms 3/4/5.

## Known limitations

- **Who and what are not read:** the event says a change was reported, not who left or joined, or whether it is only a pay arrangement. Many 5.02 filings are pay changes or a routine annual-meeting election. Headlines say "officers or directors (8-K Item 5.02)", never "the CEO left".
- **Freshness:** the bulk file is refreshed by `oe sec-filing-items` (1.6 GB). `scripts/update.ps1` runs it when the last load is more than 7 days old, so events can be up to a week late. Not delivered by `oe alerts` / `oe follow` (no live 8-K feed in this version).
- **Companies without insider filings** (most foreign private issuers, funds) are left out.
- Not a signal to buy or sell (ADR 0016 §7): a fact as filed, with its receipt.
