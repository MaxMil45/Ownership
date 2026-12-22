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
