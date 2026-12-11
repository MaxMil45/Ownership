# ADR 0017: Then vs. now (the ledger replayed for users)

**Status:** accepted · **Date:** 2026-12-11

## Context

The ledger has been point-in-time from the start (ADR 0002): every Form 3/4/5 row keeps the moment it became public (`known_at`, the SEC acceptance) next to the day it happened, and an amendment's rows supersede the rows they restate without overwriting them (ADR 0005). The SQL function `insider_transaction_as_of(ts)` replays the ledger at any moment. Until now only the studies and models used that; no page did. The app showed today's corrected history only.

Measured on the dev database (2026-12-11): 205,484 rows became public more than 30 days after the trade; 46,017 rows were superseded by an amendment, a median of 10 days later, changing 11,628 share counts, 3,138 prices, 2,765 codes, 1,855 trade dates and 19,988 holdings-after figures (18,892 were restated with the same values); 14,619 amendments were held back and 1,021 were ambiguous.

## Decision

1. **One company, one US Eastern day.** "Public then" means accepted before the end of that day in New York (`cutoff`), the same rule as `insider_transaction_as_of`. A day, not a minute: bulk-loaded filings know only their filing date and sit at 23:59:59 US Eastern (ADR 0008), so a finer moment would claim more than the data knows. Receipts of bulk filings say so (`filing_date_only`).
2. **A one-year window of trades** up to the day, for both sides, so every row is comparable and big companies answer in about 0.3 s.
3. **The comparison is pure** (`oe_store::as_of::compare`, tested without a database) over three ledger reads: rows public then; rows standing today; for each row public then, the version standing today (forward along `supersedes_id`); and for each row standing today that supersedes a row public then, that public version (backward). The backward read keeps a trade filed on time with a wrong year (outside the window) from being called a late filing; found on Knight-Swift, 2023.
4. **What hindsight changed**, in four lists: late filings (dated on or before the day, public after it, not corrections), corrections with each changed field (numbers within 0.006 equal: bulk data has two decimals), each insider's latest non-derivative holding on the day then and now, and amendments filed later that the ledger did not apply, with the linker's reason.
5. **Forms 3/4/5 only.** Events are left out on purpose: `event_feed` is computed with today's rules from today's data, so dating an event by `known_on` alone would still use corrections nobody had then. 13F and 13D/G are not replayed yet (13F positions come from a derived table rebuilt from today's amendments).
6. **The property is tested:** a database test loads filings accepted before and after the day (including 23:30 vs. 00:30 US Eastern), checks the rows public then equal `insider_transaction_as_of`, then adds a late filing and an amendment and checks the past did not change.

## Consequences

- `oe as-of <cik> <day>`, `GET /v1/company/as-of`, and a "Then vs. now" card on the company page (`#/company?cik=&as_of=`).
- Corrections trust the amendment linker's row-by-row pairing (ADR 0005). Linked amendments are restatements with the same number of rows, so pairs line up; a filer who reorders rows in a restatement would show as several corrections.
- Next candidates: the same view for 13D/G stakes (acceptance times are kept), and an in-app filing page that every receipt can open (done, addendum 1).

## Addendum 1 (2026-12-11): receipts open in the app

Every receipt sent people straight to sec.gov, which shows a filing as it stands but not what the engine did with it. Now a receipt opens `#/filing?accession=` first (a small `↗` beside it still goes to sec.gov):

- **When it became public:** acceptance time in US Eastern, the day it counts as known, and a link to Then vs. now for that company and day. Bulk filings say they know only the filing date.
- **Where this copy comes from:** source (XML file or bulk data set), when it was stored, the SHA-256 fingerprint the loader recorded, and the sec.gov address.
- **Amendments both ways:** what this filing restates and what restated it (outcome `loaded`/`held_back`/`ambiguous` with the linker's reason). For Forms 3/4/5, each row with the row it replaced or was replaced by, field by field (the same `changed_fields` as Then vs. now), and the rows of a held-back amendment as filed.
- **What it says** for every kind the engine reads: Forms 3/4/5 rows; Form 144 securities; 13D/G persons; contest filers; Item 408 arrangements; a 13F filing's period and totals.
- **Events that cite it:** events in `event_feed` whose receipts name this accession (found through the issuer index, at most 50).

`oe_store::filing_view` (`filing_view(client, accession)`), `oe filing <accession>`, `GET /v1/filing?accession=` (400 for a malformed number, 404 when not loaded). A database test loads a filing, an amendment of it and an event citing it. Real filings answer in 0.1 to 0.4 s. Left on sec.gov on purpose: N-PORT, 8-K items, House reports and share-count receipts (they are not filings in the ledger).
