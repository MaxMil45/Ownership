# ADR 0012: Form 13F holdings

**Status:** accepted (2026-11-28). Roadmap Phase 3 ("institutions"), started early.

## Context

Forms 3/4/5, 144 and 13D/G show what insiders and 5% holders do. The largest owners of most companies are
institutional managers (index funds, banks, pension funds, hedge funds), and they report on Form 13F: every
quarter, the US-listed securities they held at the quarter end, due 45 days later. Looking up "who owns
this company" or "what does this fund hold" needs them.

The SEC publishes every 13F as tab-separated tables, one zip per three months of filings, on
`https://www.sec.gov/data-research/sec-markets-data/form-13f-data-sets` (readme: `/files/form_13f_readme.pdf`).
Measured on the 2026-06..08 set: 96 MB, 11,852 filings, 3.83 million information-table rows, read in 7 s.

## Decisions

1. **Source: the quarterly data sets**, not single filings (as ADR 0008 for Forms 3/4/5). `oe bulk-13f`
   downloads each zip once into `data/13f/` through the rate-limited SEC client, reads the page for the
   links (zip names changed from `2023q4` to `01mar2026-31may2026` in 2024, and the folder in 2026), and
   loads the newest five by default (`--last N`, `--all`).
2. **Read only what is needed.** SUBMISSION, COVERPAGE (no street address, city, zip), SUMMARYPAGE and
   INFOTABLE. Not SIGNATURE (names and phone numbers of signers) nor OTHERMANAGER. Rows of one security in
   one filing (split by investment discretion or other manager) are summed: 3.83 M rows become 2.85 M
   holdings.
3. **Values in dollars.** Filings before 2023-01-03 reported thousands; the reader multiplies them. Some
   managers still file in the wrong unit (T. Rowe Price's 2026 Q2 report: 3,101 of 3,132 values in
   thousands). After each load, a position whose value per share is 300 to 3,000 times off the median of
   what at least five managers reported for the same security that quarter is put right by a factor of
   1,000 and marked (`f13_position.value_scaled`). 2026 Q2: 108,850 multiplied (596 managers), 1,570
   divided.
4. **No CUSIP is stored** (ADR 0003, 0009). The CUSIP stays in memory during a load: each holding is linked
   to a company by its CUSIP's issuer part (first six characters) and the issuer name most filers wrote for
   it, matched against the Form 3/4/5 issuer names in the ledger (`issuer_key`: tokens without legal forms,
   states and joining words, short forms expanded, sorted and joined). When two companies share a name,
   the one that filed last wins unless both filed within two years of each other. Only the company's CIK
   is kept. 92-95% of each data set's value links (after the fixes in the addendum; the first load
   reported 95-96%, part of it wrong). Most of the rest is trusts of many funds (Vanguard, iShares,
   Invesco, VanEck), left out on purpose. Relinking needs the zips (kept in `data/13f/`).
5. **As filed, then derived.** `f13_filing` and `f13_holding` are append-only. `f13_position` (each
   manager's holdings per quarter as amended: the latest original or restatement, plus later "new
   holdings" amendments), `f13_manager` and `f13_period` are rebuilt after each load (about 2 minutes for
   five data sets). Notices (13F-NT: holdings reported by another manager) have no positions.
6. **Read in the app.** `GET /v1/holdings/company?cik=` (holders at the latest complete quarter, summed over
   share classes, options left out, with the change since the previous quarter and holders per quarter),
   `GET /v1/holdings/fund?cik=` (a manager's holdings with changes, and sold-out positions),
   `GET /v1/holdings/periods`. Managers are in the name index as kind `fund`.

## Addendum (2026-11-28): companies without Forms 3/4/5

`oe sec-companies` loads the SEC's ticker list (`company_tickers.json`, one request; 10,400 tickers of
7,988 companies) into `sec_company` (migration `0013_sec_companies`). The name index uses it only for
names the Forms 3/4/5 do not have, so it cannot undo a link. A CIK with more than three tickers is a trust
of many funds (iShares Trust, Vanguard's fund trusts) and is left out: linking it would add up different
funds on one company page. Links moved to a derived table, `f13_holding_link`, so `oe bulk-13f --relink`
can link the kept zips again without touching the holdings as filed. Result on the five loaded data sets:
92-95% of the value now links (the first load reported 95-96%, but part of that was wrong links, see below); 87,000 to 141,000 holdings per data set link through the list. Companies
with no Forms 3/4/5 now have a company page (name and ticker from the list, the funds that hold them,
their events) and are found by company search, which now also reads the list.

Found on the way and fixed: when the name most filers wrote for a CUSIP issuer matched no company, the
linker fell back to any rarer name that did, so a few filers' mistakes decided for everyone (Shopify's
holdings went to Blackstone, Shell's to Halliburton, Novartis's to Sysco). A name now needs at least a
fifth of the names written for that CUSIP issuer (`MIN_VOTE_SHARE_INVERSE`). Holdings changed company on
relink: 206,528 in the newest data set (163,336 wrong links removed, 82,762 holdings newly linked).

## Consequences

- About 1.3 GB of database per data set (holdings and positions); five data sets about 6 GB.
- A 13F says what was held at a quarter end, weeks later. "Buys" and "sales" in the app are changes in
  shares between two reports, valued at the newer quarter's price: an estimate, said so on the page.
- Index managers top every holder list; the page says a large holding is not a bet on the company.
- Not done, planned in Phase 2 (`docs/plans/phase-2-investor-registry.md`): older data sets (P3, after an
  incremental rebuild), 13F-only companies linked to a CIK (P2), events and alerts from 13F changes (P9).
