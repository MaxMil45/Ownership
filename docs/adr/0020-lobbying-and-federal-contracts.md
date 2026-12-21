# ADR 0020: Lobbying reports and federal contracts per company

**Status:** accepted (2026-12-21). `docs/plans/show-more.md` row 6.

## Context

The company page shows which members of Congress traded a company. Two public records say how much
business a company has with Washington: the lobbying reports filed under the Lobbying Disclosure Act
(LDA), and the contracts the federal government awards it. Neither says anything about a trade; they
are shown as separate facts about the company.

Both sources were checked on the live services on 2026-12-21.

**Lobbying: `https://lda.gov/api/v1/`** (the old host `lda.senate.gov` was shut down on 2026-07-31).
JSON, at most 25 reports a page, paging needs at least one filter, anonymous 15 requests a minute,
with a free API key 120. No bulk files found. About 27,500 reports in a quarter, so roughly 1,100
requests: over an hour anonymous, about 10 minutes with a key. A report has a UUID, type, year,
period, posting time, client, registrant, `income` or `expenses`, issue codes and texts,
government bodies contacted and lobbyists. There is no ticker and no CIK. Terms
(`https://lda.gov/api/tos/`): no control over end use; cite the date of access; state clearly that
"the Senate Office of Public Records cannot vouch for the data or analyses derived from these data
after the data have been retrieved from LDA.gov"; never present modified content as LDA.gov's; no
Senate seal; do not get around the request limits.

**Contracts: `https://api.usaspending.gov/api/v2/`.** No login; the pages read state no request limit
and no licence. Recipients have an id (hash plus level: `P` parent, `C` child, `R` neither), a UEI
and a name, no ticker or CIK. `POST recipient/` lists 185,510 contract recipients, 1,000 a page, by the
last 12 months' amount. `search/spending_over_time/` and `search/spending_by_category/awarding_agency/`
accept `recipient_id` although the first does not document it: for Lockheed Martin's parent id the
yearly figures are $31.7 B to $76.3 B against $429 B to $872 B for everyone.
**`search/spending_by_award/` silently ignores `recipient_id`** (asked for Lockheed Martin, it returned
a Humana contract), so it must not be used per company. Search data starts on 2007-10-01 (FY2008).

## Decisions

1. **Lobbying is read by the full sweep** of reports by year and period, not by searching each company's
   name: one sweep serves every company and an exact answer to "no report" exists. `oe lda-reports
   [--year Y [--period P]] [--since DATE] [--offline] [--no-load]`. Pages are cached as reduced JSON
   lines under `data/lda/`, resumable by page; after the first sweep only reports posted since the last
   run are fetched (`filing_dt_posted_after`, with one day of overlap). The limiter allows 15 requests a minute, or 120
   when `OE_LDA_API_KEY` is set (never printed, never in a URL); a 429 waits for `Retry-After`.
   The count the service states must equal the distinct reports kept, or the period is not marked complete.
2. **Contracts are read per matched company.** `oe federal-contracts [--offline] [--limit N]`: list the
   recipients (levels `P` and `R` only: a `C` is inside its parent), match them to companies, then for
   each matched recipient fetch contract obligations by fiscal year and the top agencies. At most
   2 requests a second. Award type codes A, B, C, D (contracts; not grants, loans or the empty
   "IDV" umbrella vehicles). **Guard:** before a run the client asks for one known recipient and for everyone
   and stops if the answers are equal, since an ignored filter gives no error.
   Individual awards are not shown.
3. **Kept.** Lobbying: report UUID, type, year, period, posting time, client id and name, registrant id
   and name, income, expenses, issue codes with their texts, government bodies, number of
   lobbyists and how many state a former government position, the document link. **Not kept:** every address,
   phone and contact, who posted it, lobbyists' names, convictions. Contracts: recipient id, UEI, name, level,
   amount per fiscal year, amount per agency, the day fetched. **Not kept: DUNS numbers** (field `duns`,
   and `code` in category answers): they are Dun & Bradstreet's identifiers. No address.
4. **Lobbying reports are append-only, point in time** (ADR 0002): key the UUID; `known_on` is the
   Eastern date of `dt_posted`. An amendment is a complete new report: the current one is the latest posted for the
   same registrant, client, year and period. Contract figures are the service's own totals and are
   revised there all the time: they are derived rows, replaced per recipient at each fetch, dated by the fetch
   day, and must never feed a study, model or the Lab as if known earlier.
5. **Never add outside firms to the company's own report.** A company with its own lobbyists files
   `expenses`, which already include what it pays outside firms; each outside firm files the same money as
   `income`. Per quarter the total is the company's own expenses when it filed them, else the sum of
   the firms' income, and the page says which. A missing amount means "less than $5,000 or none reported",
   not zero; amounts are the filers' rounded estimates.
6. **Linking by exact name key.** `oe_store::issuer_name_index` + `issuer_key` (the 13F rules), exact key
   only, ambiguous left out, no near names. For a client, text in brackets and after "f/k/a", "d/b/a" or "on behalf of" is
   not guessed at: such a name is linked only when the whole cleaned name matches. Links are derived rows
   with the rule's name, rebuilt when names change. Subsidiaries under other names are missed for lobbying;
   for contracts the source's parent rollup covers them. The app says "found under this name", and a
   company with no match reads "none found under this name", never "none".
7. **Shown as facts side by side.** `GET /v1/company/washington?cik=`: lobbying per quarter (own, firms, total and
   basis), top issues, firms hired, latest reports with links; contracts per fiscal year, top
   agencies, matched recipient names; access dates and the required notices. Company page card "Washington:
   lobbying and federal contracts" above the members' trades; the same card on the Congress page when one
   company is chosen. A fixed sentence says that these records are separate and that nothing links a trade to a
   contract or a lobbying report. No score, no ranking of "conflicts", no event, alert or Lab input.
   The unfinished fiscal year is marked, as is that defence contract data is published late.

## Measurement to report (addendum after the run)

Requests, time and rows per source; share of the 100 largest contract recipients and of
the 100 largest lobbying clients that are linked, with the reasons for the rest; 20 random links of each kind
checked by hand (wrong links must be 0, else the rule is tightened); three companies' yearly and
quarterly totals compared with the sites' own pages.

## Consequences

- A second non-SEC client rule set: each host has its own limiter and never gets the SEC User-Agent
  with the maintainer's name and email.
- The first lobbying sweep is a long job (about 5 hours for a year without a key, 40 minutes with one): run by the
  maintainer in their own window.
