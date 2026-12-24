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
   is kept. 86-88% of each data set's value links (after the fixes in the addenda; trusts of many funds
   are not companies and stay unlinked; the first load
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
92-95% of the value linked after this addendum (the first load reported 95-96%, but part of that was wrong links, see below; 90-91% after the size check of addendum 2); 87,000 to 141,000 holdings per data set link through the list. Companies
with no Forms 3/4/5 now have a company page (name and ticker from the list, the funds that hold them,
their events) and are found by company search, which now also reads the list.

Found on the way and fixed: when the name most filers wrote for a CUSIP issuer matched no company, the
linker fell back to any rarer name that did, so a few filers' mistakes decided for everyone (Shopify's
holdings went to Blackstone, Shell's to Halliburton, Novartis's to Sysco). A name now needs at least a
fifth of the names written for that CUSIP issuer (`MIN_VOTE_SHARE_INVERSE`). Holdings changed company on
relink: 206,528 in the newest data set (163,336 wrong links removed, 82,762 holdings newly linked).

## Addendum 2 (2026-12-01): percent of the company, and checks it made possible

`oe shares-outstanding` reads each company's shares outstanding from the SEC's XBRL frames
(`dei:EntityCommonStockSharesOutstanding`, the cover page, then `us-gaap:CommonStockSharesOutstanding`, the
balance sheet), two requests per quarter, cached in `data/sec/frames/` (migration `0014_shares_outstanding`).
For each 13F quarter end a company gets the count of that quarter's frame, else its latest count from up to
15 months before (annual filers). On the five loaded quarters: 56,027 company-quarters, 6,009 from an older
count. Holdings now read as a percent of the company: funds held 66.4% of Apple's 14.59 billion shares on
2026-06-30 (the 10 largest 31.9%, BlackRock 8.0%); Berkshire Hathaway held 22.5% of American Express and
26.5% of Occidental. A frame has no filing date, so the count is "as last filed", not point in time.

The counts exposed two kinds of error, now handled:

1. **Wrong links.** With the count known, the shares all managers report for one CUSIP issuer may be at most
   three times the company's shares outstanding (`MAX_HELD_TO_OUTSTANDING`; lent shares are counted twice),
   leaving out single reports of more shares than the company has. A rarer name (pass 2) now always needs 1%
   of the names. This removed links of fund trusts to companies (Vanguard Index Funds to Ameren, SPDR Series
   Trust to State Street, Dimensional ETF Trust, VanEck, Invesco) and kept AutoZone, TransDigm and Monolithic
   Power. Linked value: 90-91% of each quarter, every link within the size check.
2. **Share counts that cannot be right.** A position whose value per share is over five times off the median
   of what other managers reported for that security (after the unit fix) is marked `shares_suspect` and left
   out of company totals and rankings: mostly a dollar value written in the shares column (53,377,119 Apple
   "shares" worth $53,377,000). 136,054 positions, about 1.1% a quarter. Fund pages still list them, marked.

With both, 27 of 3,805 companies with 20 or more holders show funds above 150% of their shares (640 above
100%, which happens: lent shares are reported by lender and buyer). Still unlinked by spelling: a few
companies whose 13F name differs from the filed one beyond the known short forms ("CITIZENS FINL GROUP" vs
"Citizens Financial Group /RI/", "HUNT J B TRANS SVCS").

## Addendum 3 (2026-12-01): counts per share class, fund trusts, spellings

1. **Counts per share class from cover pages.** The frames leave out counts reported per class, so Meta,
   Berkshire, Comcast, UPS and Visa had none. `oe shares-outstanding` now reads, for each company with 10 or
   more holders and no frame count, the rendered cover page (`R1.htm`, else the page FilingSummary.xml calls
   the cover) of its latest 10-Q, 10-K, 20-F or 40-F for a period on or before the quarter end and at most 15
   months earlier, and adds every `dei:EntityCommonStockSharesOutstanding` row (one per class; heading scale
   applied). Filing lists are kept for 7 days in `data/sec/submissions/`, cover pages for good in
   `data/sec/covers/` (`oe_edgar::cover`). First run: 1,239 companies, 2,845 counts, 905 s. Meta 2.548
   billion (Class A and B), funds 66.9%.
2. **Fund trusts.** `oe sec-companies` also loads the SEC's fund share-class list (`company_tickers_mf.json`):
   748 trusts run two or more funds (iShares Trust, Vanguard's fund trusts, Schwab Strategic Trust) and are
   never linked as one company, whatever names they filed under (migration `0015_fund_trusts`). A ticker-list
   company with more than three tickers counts as a trust only when its name says so, so Brookfield and the
   Canadian banks (preferred shares) are companies.
3. **Spellings.** A final `/XX/` state or country suffix is dropped before matching (`/RI`, `/DE/`, `/CAN/`),
   two-letter names count (3M, HP, BP), TRANS means TRANSPORT. Now linked: 3M, BP, Brookfield, Canadian
   Pacific Kansas City, Charter, Citizens Financial, HP, J.B. Hunt, Manulife, TC Energy, Thomson Reuters.

Result on the five quarters: linked value 86-88% per quarter (lower than before only because the fund trusts
are no longer counted as companies: 94% of the value still unlinked is fund trusts and ETFs);
4,517 companies with 20 or more holders have a count (3,805 before), 35 of them above 150%.
Still open: names cut short in 13F (BANK MONTREAL MEDIUM, CANADIAN IMPERIAL BANK OF CO), two listed
companies under one name (Carnival), and companies whose cover page has no count.

## Addendum 4 (2026-12-02): one holder view per company

A company page now starts with "Who holds it": one list from every kind of filing that says who holds a
company (`oe_store::holders`, `GET /v1/holders?cik=`, 0.7 to 1.3 s). Three sources, each taking the latest
of its kind:

- **13F**: the managers of the latest quarter most managers reported (top 100 by shares), with shares and
  percent of the company.
- **13D/G**: the latest filing of each reporting person (an amendment replaces the one before). A latest
  filing under 5% is an exit: counted ("1 more fell below 5%"), not listed. An individual inside a group
  filing with no SEC number is not listed on their own (the same rule as the name index, principle 4).
  The date shown is the event date, else the filing date; the percent is of the class the filer named.
- **Form 3/4/5**: for each owner and kind of ownership (direct, indirect) the shares owned after the latest
  non-derivative trade of the last three years, with the owner's roles as filed (10% owner, officer title,
  director). Classes of shares are not told apart (the ledger keeps no class title).

Lines are joined only on evidence: the same SEC number (all three sources have one, except 13G), or, for a
filing without a number, exactly the same name when exactly one other line has it (`join_holders`; a name two
investors share is never used). The line says how it was joined. Each line keeps all its sources, newest
first, each with its date, its number and a link to its filing, because the numbers differ by date and by
rule (Berkshire on Occidental: 13F 264.9 M shares at 2026-06-30, 13G 348.9 M, 32.7% of the class, as of
2025-06-30, Form 4 255.3 M). Lines are ranked by their largest number. Fund families and group members
(BlackRock's 13F filers, Vanguard's two, Berkshire and its subsidiary National Indemnity, which files the same
13G) stay separate lines until the investor registry links them (Phase 2, relationships). Sources two or more
years old are greyed and say so.

Found by the database test: `manager_holdings` and `company_holders` passed an empty date for "the previous
quarter" when only one quarter existed (an error for any company or fund with one quarter of 13F data); they
pass NULL now.

## Addendum 5 (2026-12-02): manager profiles

A fund's page (`GET /v1/holdings/profile?cik=`, `oe_store::profile`) now computes, from its own positions of
every loaded quarter (shares only, no options or bonds, no share count marked suspect):

- **Concentration** per quarter: the largest holding and the ten largest as a share of its reported value, and
  how many holdings make half of it.
- **Activity** per quarter against the one before (only when the quarters are consecutive): new, closed,
  added-to and trimmed holdings (a change of at least 0.5% of the shares), what it bought and sold at this
  quarter's price (closed positions at the previous quarter's), and **turnover** = the smaller of bought and
  sold, as a percent of the average value of the two quarters. An estimate: a 13F shows quarter ends only.
- **Held the longest**: quarters in a row up to the latest, among the quarters loaded (five today, so five is
  the ceiling until older quarters are loaded).
- **Industry mix**: the share of value by SIC division (A to J, from the major group of the company's SIC code)
  and the ten largest industries by the SEC's own SIC description, with the previous quarter's share beside
  each division. SIC codes come from the SEC's filing list of each company (`oe sic-codes`, table
  `issuer_sic`, migration `0016_issuer_sic`; 7,440 companies, 523 of them with no code, mostly
  funds and foreign companies); the page says how much of the value has one. SIC is coarse ("Manufacturing"
  holds chips, drugs and cars), and the page says so.

## Addendum 6 (2026-12-04): fund families split by whose accounts (roadmap Phase 3)

**What the data says, measured first.** The "other managers" lists (ADR 0013 addendum 2) do not tell a corporate
family from a working arrangement. Of 7,226 `reports_for` pairs, 2,700 are named from both sides, and even those
include small advisers shown as the "parent" of a manager 60 times their size (a sub-adviser listing, or a filer's
own error: Samalin Investment Counsel's 2025 report lists BlackRock, Inc. as an included manager). Where a parent
and a member both file holdings, the same share count appears on 20 or more of the same securities in only 13 pairs
(2026-06-30). So a rollup that adds a "parent" to its "children" would claim ownership the filings do not state, and
the double counting it fears is rare. It is not built.

**What the filings do state.** Every line of a combination report's information table says which included manager it
is for (`OTHERMANAGER`: the number on the filing's own list, `21`, or `2,3` when several share the account; empty =
the filer itself). BlackRock's `2026-06-30` report: 49,968 lines, nearly all for exactly one of 30 included managers;
JPMorgan's the same with 17. A line belongs to one list, so the parts add up to the report and nothing is counted
twice.

**Built.** Migration `0026_f13_members`: `f13_holding_member` (accession, line, manager list as filed, shares, value;
only lines that name a manager) and `f13_member_set` (which data sets were read). `oe-bulk` keeps the parts while it
sums lines (`Read13f.members`); `oe f13-members [--since YEAR] [--redo]` reads the kept zips of loaded data sets
(lines numbered as in `f13_holding`; `scripts/update.ps1` runs it). `oe_store::family_view(filer, period, issuer?)`
splits the report (or one company's part) into the filer's own lines and each manager list, named from the filing's
included-manager list; a part given to several managers stays one "shared" part, never split between them. Values
follow the unit fix of the positions. API `GET /v1/holdings/family?cik=&period=&issuer=`, `has_members` on each holder
row. Web: "Whose accounts" on a fund page and "by account" on a holder row of a company page.

Measured (27 data sets, 2020 Q1 to 2026 Q3): 33.8 million line parts (5.4 GB), read in about 8 minutes; for 2026-06-30, 1,910
managers name included managers on some line, in no case do the parts exceed the report, and 1,493 attribute every
line. BlackRock, Inc.: $6.62 T, of which $2.74 T for BlackRock Fund Advisors, $1.62 T for BlackRock Institutional
Trust Company, $4 M the filer's own; its Apple holding splits the same way (API 0.2 s).

**Not done.** Naming families (which manager is a corporate parent of which) stays with the registry's relationships,
shown as "reports for", never as ownership. Families that file separate reports (Vanguard's trust companies) are not
combined; there is no filing that says they are one.

## Addendum 7 (2026-12-04): NEW HOLDINGS amendments that repeat the report

Found by the Gate 3 cross-check: of 150 holder lines in 30 companies, checked against each manager's own
information table on sec.gov, 3 were exactly twice the filing (First Eagle in BXP and trivago, CRCM in
Avidity). Each manager had filed a 13F-HR/A marked NEW HOLDINGS that repeated holdings of the report it
amends, and positions added every NEW HOLDINGS amendment on top of the report.

Measured over every loaded quarter (2020-2026): 2,278 NEW HOLDINGS amendments; 463 repeat 90% or more
of the report they amend, 237 repeat 50-90%; 235,894 amendment lines repeat a security the report
already lists with the same share count, and 32,627 more list it with another count.

Decision: a NEW HOLDINGS amendment adds only securities not reported before. A security already in the
report it amends (the latest original or restatement), or in an earlier NEW HOLDINGS amendment, keeps
that earlier filing's lines (`rebuild_positions` and `rebuild_positions_for`, `lines` / `first` in the
position query). The 32,627 lines with another count are therefore not taken either: an amendment that
means to change a count must be a RESTATEMENT, as the form's instructions say. Nothing stored changes
(holdings stay append-only); only the derived positions.

Result: 2026-06-30 value $81.993 T -> $81.801 T ($192 B counted twice in that quarter); the three lines
now equal their filings. Cross-check after the fix: 144 of 150 lines equal the filing; the other 6 are
right as built (3 SPAC rights lines are not shares; Starwood's name in the filings needed the CUSIP to
match) or the cross-check's own limits. All 30 companies' shares outstanding equal the source
(XBRL facts for 130 lines, the cover page read by hand for 20).

Known limit, not changed: holders of American depositary shares (trivago, Lufax) report ADSs while the
count is ordinary shares, so their percent of the company is too low by the ADS ratio, which the SEC data
do not give.

## Consequences

- About 1.3 GB of database per data set (holdings and positions); five data sets about 6 GB.
- A 13F says what was held at a quarter end, weeks later. "Buys" and "sales" in the app are changes in
  shares between two reports, valued at the newer quarter's price: an estimate, said so on the page.
- Index managers top every holder list; the page says a large holding is not a bet on the company.
- Not done, planned in Phase 2 (`docs/plans/phase-2-investor-registry.md`): older data sets (P3, after an
  incremental rebuild), 13F-only companies linked to a CIK (P2), events and alerts from 13F changes (P9).

## Addendum 8: the link table keeps only what differs (2026-12-07, migration 0035)

`f13_holding_link` was written for every line (55 M rows, 9.8 GB with its key) so that holdings, which are append-only, could be linked again. Measured on the full database: only 3.2 M of 54.8 M lines differ from what `f13_holding` carries in `issuer_cik` and `security_key`, and 1.96 M more were linked from the SEC's company list. `f13_link_override` now stores exactly the lines whose (company, key, source) differ from the holding's own values (the source of an unlisted line is `forms345` when the holding is linked, none otherwise), and `f13_holding_link` is a view that gives the same five columns as before. The migration compares the view with the old table, row by row, before dropping it. Writers (`load_data_set`, `relink_data_set`) stage the new links in a temporary table and insert only the differences. Readers that start from `f13_holding` (`rebuild_positions`, `rebuild_positions_for`) join the override table directly, because going through the view would join `f13_holding` to itself.

## Addendum 9: 13G names without their legal form (2026-12-09)

In the holder view (addendum 4) a 13D/G holder without an SEC number joins a line only by its exact name key, and organisation keys keep the legal form. Large managers write their 13Gs without it: "Vanguard Capital Management" stood apart from its 13F line "VANGUARD CAPITAL MANAGEMENT LLC" on 182 of the 200 companies with the most 13F managers (2026-06-30), so the same holder appeared twice.

`join_holders` now makes a second try: when the exact key finds nothing and the row's **own name has no legal form**, it joins the single line whose name, with legal forms and suffixes left out (`name_tokens`), is the same, and only when that name has at least two words and no second line shares it. "X LP" never joins "X LLC", a name two lines share joins neither, and a one-word name joins nothing. Measured on those 200 companies: 363 13D/G rows joined by name (Vanguard Capital Management 182, Vanguard Portfolio Management 21 with percentages that agree, for example 13G 5.75% vs 13F 5.36%), 21 still alone, which are other filers (Wellington Management Company vs the 13F group, National Indemnity under Berkshire, State Street's trust company).

## Addendum 10: the size check on the main quarter, for gaps only (2026-12-22)

The check of addendum 2 (a company is refused when the shares reported for a CUSIP issuer are more than three times its shares outstanding) added up every report quarter in a data set and compared the sum with the latest count. A data set holds late reports for dozens of older quarters, so Crocs, Brinker, CrowdStrike and others were refused (Crocs: 3.2 times over 21 quarters, 1.1 in the main one), and General Electric was refused for 2021 because its count after the 2021 reverse split is an eighth of what was held before it.

The two passes are unchanged. A third pass looks only at CUSIP issuers they leave unlinked: the company of the name **most** filers wrote is accepted when the shares of the quarter with the most holdings fit its count at that quarter, or its latest count.

Two wider versions were measured and rejected: letting rarer names pass on one quarter attached "Janus Detroit Street Trust" (up to $22 B) to Janus Henderson; letting the first pass use the relaxed check moved holdings from a predecessor to the successor that now has its name (Howmet's 2019 holdings to Arconic Corp, American National to American Equity) and lost five links.

Measured on all 28 loaded data sets (2020q1 to 2026 Q3 filings), old rule against new with the same names and counts: 495 company pairs gained (482,770 lines), none lost, none moved; linked value up by 0 to 1 point per data set.

Still open: a company whose most written name does not resolve (Ferrari and CNH, written with "N V"; "FIRST CTZNS BANCSHS"; Academy Sports) reaches its company only through a rarer name, which the third pass does not use, so it stays unlinked in data sets with many late reports (2026 Q3: of companies with 100 or more managers in Q2, 52 fall below half; some of those were really taken over). Fixing it needs a way to tell such a name from "Janus Detroit" for Janus Henderson.

Not fixed: some companies have a wrong share count on file (Granite Point's cover page gives a preferred class), so they stay unlinked. N-PORT linking does not give report quarters and is unchanged.

## Addendum 11: the unit repair checks its own yardstick (2026-12-23)

A value 300 to 3,000 times off the median of the managers holding the same security that quarter is put right by 1,000 (`value_scaled`). Since 2026-12-16 the median is taken per share class first, so that Berkshire's class A is not judged by class B. But a class is the title a filer typed: when five or more managers write "EQUITY" for common stock and most of them filed in the wrong unit, that small group's median is wrong, and the managers who filed correctly were "put right" into values 1,000 times off (Liontrust, 2022-03-31: IQVIA at $231,210 a share, $238B). About 2,900 class-quarters, 26,000 lines in 4,400 reports.

- A class median 800 to 1,250 times off the company's own median (either way) is replaced by the company's. Berkshire's class A is about 1,500 times class B and is not touched; notes, warrants and rights are left out, their price can really be a thousandth of the share's.
- A line no median can judge (fewer than 5 holders) follows the unit of its report when more than half of the report's judged lines (at least 3) were put right the same way.

Limits: a security that really costs between 800 and 1,250 times the company's other class would be judged wrongly (none known), and a company held by few managers, most of them wrong, still has a wrong median. Applies after `oe bulk-13f --offline --rebuild`.
