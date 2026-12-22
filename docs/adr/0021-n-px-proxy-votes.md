# ADR 0021: Form N-PX, how funds and managers voted

**Status:** accepted (2026-12-22). `docs/plans/show-more.md` row 8. Written before the code; the measured run
and anything that differs from the plan are in the addendum.

## Context

13F (ADR 0012) and N-PORT (ADR 0014) say who holds a company. Form N-PX says how some of them voted at its
shareholder meetings. It is filed by 31 August for the 12 months to 30 June by every registered fund (all
votes) and, since the 2022 amendments, by every 13F manager (only its say-on-pay votes, Exchange Act 14A).

Checked on the live SEC site on 2026-12-22:

- **No bulk data set.** The [SEC data page](https://www.sec.gov/data-research/sec-markets-data) lists data sets
  for 13F, N-PORT and others but none for N-PX. The source is the filings themselves, found in the quarterly
  full index (`full-index/<year>/QTR<n>/form.idx`, forms `N-PX` and `N-PX/A`).
- **Structured XML from the filings of July 2024 on** (the first period ends 2024-06-30). Each submission
  (`.txt`) holds the SGML header (acceptance time, series names), a cover document (`edgar/npx`: CIK,
  registrant type `RMIC` fund or `IM` manager, report type, period, amendment type, the managers included, the
  series) and, for voting reports, a `PROXY VOTING RECORD` document (`npxproxy/informationtable`, up to 500,000
  rows). Spec: "EDGAR Form N-PX XML Technical Specification" (February 2025); form text:
  [formn-px.pdf](https://www.sec.gov/files/formn-px.pdf).
- **A vote row** has: issuer name, CUSIP and ISIN, FIGI, meeting date, the matter in free text, one or more of
  14 categories (chosen by the filer), proposed by the issuer or a security holder (funds only), shares voted,
  shares on loan and not recalled, and vote records (how: for, against, abstain, withhold or free text; shares;
  whether those votes were **for or against management's recommendation**, or none: instruction (l) and
  general instruction 8), the included managers and the series.
- **Volume.** 11,928 filings in 2026 Q3 (11,795 N-PX, 133 N-PX/A). A random sample of 300: 156 had no vote
  table (notice reports); mean table 1.7 MB, the ten largest held 80% of the sample's bytes, the largest seen
  179 MB (one iShares Trust report, 196,445 rows). About 880 bytes a row, so **about 20 GB of XML and 20
  million vote rows a season**, in three structured seasons (2024, 2025, 2026). The estimate from 300 filings
  is rough because of the long tail.

## Decisions

1. **Source.** One request per filing: the complete submission `.txt`, under the shared SEC rate limiter. The
   quarterly full indexes from 2024 Q3 list them; a finished quarter's index is kept, the current one re-read.
2. **Scope (bounded by what we can use).** Every filer, every structured season, but **only votes on companies
   linked to a CIK already in the database**; rows of other issuers (mostly foreign) are counted per filing and
   dropped. Rows are summed per filing, fund series, company, meeting date and matter wording. Planned budget:
   at most 3 GB a season, never more than 20 GB in all; measured on a sample before the bulk load; if the
   measure is over budget, fewer seasons are loaded and the pages say which.
3. **Kept:** accession, filer CIK and name, registrant and report type, period, amendment type and number,
   filing date, acceptance time, `known_on` (US Eastern date), series id and name, per summed vote: shares for,
   against, abstain, withhold, other, for and against management, without a recommendation, on loan; the
   categories and who proposed it. The matter's wording as filed. **Not kept:** every address and phone,
   signatures and signers, the agent for service, contact e-mail, explanatory notes, vote notes, LEI, CRD and
   file numbers, FIGI. **CUSIP and ISIN are never stored in the database** (ADR 0003 and 0012): they are used in
   memory to link a company.
4. **A matter** is company + meeting date + wording, the wording compared without case, punctuation and leading
   item numbers. Two wordings of one proposal stay two rows: there is no fuzzy matching, and the page says so.
   Categories are the filer's own.
5. **Against management** means shares the filer marked `AGAINST` in the recommendation column. A filer that
   writes management's recommendation there instead makes that figure wrong: a filing whose director votes
   "against" or "withheld" are mostly marked `FOR` is flagged and its recommendation figures are left out.
6. **Funds and institutional managers are never added together.** A manager reports only say-on-pay votes, and
   may report shares that a fund also reports. They are shown side by side.
7. **Amendments** (ADR 0002, append-only). A `RESTATEMENT` replaces the earlier reports of the same filer and
   period whose series overlap (for managers: filer and period); `NEW PROXY` only adds. An original filed again
   for exactly the same series counts once, the later one. Which reports count is a derived flag; nothing is
   deleted.
8. **Company link.** The CUSIP's issuer part (first six characters) votes over the company names filers wrote,
   as for 13F (`issuer_name_index`, `link_holdings_checked`), over **all** filings read, not one at a time.
   Unlinked is better than wrong. The largest links are checked by hand.
9. **Fund and manager link by identifier only:** the filer's series id is the N-PORT series id; an
   institutional manager's CIK is its 13F CIK. No names are matched.
10. **Raw files.** A reduced copy of each filing (the fields above plus CUSIP and issuer name, without
    addresses or names of people) is kept compressed under `data/npx/`, git-ignored like `data/13f/`, so a
    relink needs no new download. The downloaded `.txt` is deleted.

## Consequences

- `oe npx` (resumable; skips what is loaded), migration `0048`, `GET /v1/votes/*`, cards on the company page
  and fund pages, data health key `npx`.
- Facts only: no grades, no "good" or "bad" votes, no events, alerts, studies, models or Lab input.
- Limits to state in the app: only filings since mid-2024; only companies we can link; funds report all votes,
  managers only say-on-pay; categories and wording are the filer's; shares are as filed (instructed, if the
  filer had no confirmation); confidential votes appear only when released.

## Addendum: the measured run and what differs from the plan (2026-12-22)

### Measured

- **Filings.** 34,084 N-PX and N-PX/A filings from 2024 Q3 on: 9,219 fund reports and 24,865 manager
  reports. About 2 hours to download under the shared limiter; 2.8 GB of reduced copies in `data/npx/`.
- **Rows.** 72.8 million vote rows filed (funds 66.8 M, managers 6.1 M); 65,320 unusable (0.09%). After
  summing: 44.3 million kept and 24.4 million of unlinked issuers (funds 37% of their summed rows, mostly
  foreign holdings; managers 4%).
- **Database.** 7,184 companies, 753,555 matters, 44,321,029 votes; **5.2 GB** (`npx_vote` 3.8 GB,
  `npx_filer_meeting` 1.0 GB). The database went from 50.6 to 55.8 GB. Far under the budget, so all three
  seasons are loaded. The estimate of 20 million rows a season was too high.
- **Times.** Loading from the kept files about 11 minutes; summing everything (a relink) about 14 minutes. A run with
  nothing new takes about 4 seconds, including the SEC's current index.
- **Requests** of a warm server: company page 0.08 to 0.4 s, one matter's voters up to 0.7 s, a fund or
  manager 0.3 to 1.0 s (the largest, iShares Trust, 1.8 million votes, 1.0 s).
- **Coverage** by season (fund / manager reports): 2026: 3,119 / 8,797; 2025: 3,013 / 8,229; 2024:
  3,084 / 7,821. 618 reports are replaced in part or whole by a later one.

### What differs from the plan

- **Linking needed more rules than 13F's.** The largest links and the refusals were read by hand, and the first
  rules gave wrong links (a foreign company joined to a US one by a former name or a shared word: INDUS
  Holding, momo.com, Discovery Ltd, a Korean "T.K. Corp", G2 Goldfields; wrong CUSIPs on single rows). The
  rules now: the CUSIP vote over the 13F key is confirmed by the whole name (with a short list of legal
  endings, surname-first spellings and "Holdings" successors); a foreign CUSIP may use an old name only for a
  widely held name of two words or more; a row under a linked CUSIP whose name is unrelated is left out; a
  CUSIP group the 13F key does not know is linked only by one company's full present name that no other company
  ever used. 126,496 distinct securities were seen and 282 refused for review (`data/npx/refused.tsv`).
  Known misses: Petrobras, Ferguson plc, BeiGene, EDP Renovaveis, TrustCo, and ambiguous names such as Tetra
  Tech, Toro and First Bancorp.
- **A summary per filer and meeting** (`npx_filer_meeting`) was added: without it the largest fund trust took
  3 seconds.
- **"Against management" for one report or one matter in a filer's record means most of its shares** with a
  stated recommendation. Fund families that let investors choose split one report's votes, so "any share
  against" counted 19,243 of 49,231 matters for one index fund where a majority counts 4,347. The share
  columns of the company page stay share-weighted.
- **A matter is a shareholder proposal when most reports say so**, not when any one does (5,836 matters were
  flagged by a minority).
- **Seasons offered** are only those reports were loaded for: filers type meeting dates, and some give 2005 or
  2047. 0.1% of votes have a date outside their report's 12 months; they are kept as filed.
- **Dates** come as `YYYY-MM-DD`, `YYYYMMDD` and `M/D/YYYY`. **Index files** keep only the N-PX lines.
  Submissions that fail twice with a server error are asked for in their folder form.

### Limits found

- Filers word the same proposal differently, so one proposal is several matters; a filer that words every
  director election alike has those shares added up.
- A meeting date mistyped by one filer makes its own "meeting"; the page sets apart dates few reports give.
- Some managers report all their votes, not only say-on-pay; they are shown as filed.
- Found while linking, **not fixed here**: the 13F name index takes "BancShares" for "Shares" and some REIT
  trusts with more than three tickers for fund trusts (`fund_trust_name`), so Huntington Bancshares, Vornado
  and Pebblebrook are left out of the 13F key. N-PX links them by the full-name fallback; 13F does not.
