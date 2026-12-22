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

## Addendum (2026-12-22): after the first real runs

### Where the build differs from the decisions

- **Linking is stricter than decision 6.** The 13F key alone was not safe: with no CUSIP behind it, it
  joined `Commerce Bank` to Bank of Commerce Holdings, `NY Sun Works` to Sunworks, `Compass Group PLC` to
  Compass, Inc., `The Index Group` to a former name of DXP and `American Construction Co.` to General Steel. The
  key still finds the candidate, and now one of the company's names must also agree word for word, with only
  endings dropped (legal form; `Holdings` and `Group` for a widely held company with a corporate form) and the SEC's
  surname-first order accepted. Then: a **former name** counts only if used since 2008 and only for a company with
  100 or more 13F holders; a **one-word name** must be a present name of a company listed or filing within 3
  years, must not carry a `Holdings`/`Group` the company lacks, and, below 100 holders, must have the same
  ending. The rules are in `oe_store::washington` with unit tests. The holder count and the recent-filing window
  read the database at link time, so links can change between runs; they are derived rows.
  The rule names stay `@1` (nothing was released).
- Contract figures are fetched six recipients at a time under the same 2 requests a second (one at a time
  would have taken hours: an uncached query takes 20 to 30 s on the service).
- The recipient list is cached page by page under `data/contracts/list/`.
- Flags added: `lda-reports --since, --refresh, --if-swept, --dir`; `federal-contracts --max-age-days,
  --refresh, --dir`.

### Measurement

| | Requests | Time | Rows |
| --- | --- | --- | --- |
| LDA, 2026 third quarter, anonymous | about 1,100 | 78 min | 27,516 reports (the service's count), 50,766 activities |
| Contract recipient list | about 186 | 20 min | 185,509 listed (service: 185,510); 84,697 of level `P`/`R` |
| Contract figures | 2 per recipient | 45 min for 1,597 | 1,728 fetched; 27,640 recipient-years and 6,323 agency rows kept |

With the name rules alone (corrected below for contracts): **1,895** client names link to **1,291** companies (13 names ambiguous) of 20,737
client names; **1,382** recipients (1,380 `P`, 2 `R`) to **1,119** companies (14 ambiguous). The first, key-only
rule had linked 2,080 names and 1,728 recipients.

**The 100 largest lobbying clients** (that quarter): 35 linked, 28% of their money. Most of the rest are trade
associations, non-profits and private firms, which have no company page. About 22 are a listed company or
a foreign parent under another form and are missed by design: `... and various subsidiaries` (Meta,
Verizon), service subsidiaries (Amazon.com Services, Google Client Services, AT&T Services, Johnson &
Johnson Services), bracketed or former names (CVS Health, Cigna, UPS), US arms of foreign groups (Genentech,
Novo Nordisk, Toyota, GSK, Bayer).

**The 100 largest contract recipients** (levels `P`/`R`, by the last 12 months): 37 linked, 64% of their
money. Unlinked: private companies, universities and laboratory operators, joint ventures, and subsidiaries
under their own name (Electric Boat of General Dynamics, Optum of UnitedHealth, Humana Government Business).

**Hand checks.** Each tightening came from wrong links found in samples. On the final rules, fresh samples of
20 random lobbying links, 20 random contract links, 40 links to companies under 100 holders and the 40
largest contract recipients showed no wrong link to the implementer. **That did not hold for contracts**: see the
review below.
Known misses from the strictness: subsidiaries written `LLC` under a `Holdings` company (JPMorgan Chase
Holdings, LPL Financial), one-word names of companies that are gone (DirecTV, LinkedIn), and short forms
of small companies (`DroneShield LLC`).

**Totals against the sites.** Lobbying, 2026 third quarter, from a separate query of lda.gov by client name
(own expenses / outside firms' income): Lockheed Martin 4,090,000 / 480,000 (13 firms), Microsoft 2,440,000 /
920,000 (19), Boeing 2,700,000 / 510,000 (11): all equal to the app. Contracts, fiscal 2024 and 2025 against the
site's recipient profile (which also counts grants and other awards): Microsoft 1.000 and 1.000, Boeing 0.999
and 0.998, Lockheed Martin 0.985 and 0.995.

`GET /v1/company/washington` on the full database: 27 to 53 ms the first time, about 1 ms cached.

### Not done

Only one quarter of lobbying is loaded (the maintainer runs the rest, `docs/how-to-run.md`). No subsidiary
map, so lobbying under a subsidiary's name is missed. No individual awards.

### Review before the merge (2026-12-22): contract links need a reviewed list

A second look at all 1,382 contract links compared the state on each recipient's USAspending profile with the
state in the company's SEC file, and read the names of the businesses under each parent. The name rules alone
were wrong for about 1 link in 20:

- **Namesakes.** With 84,697 contractors, exact names repeat, even those of well-known companies: Gentex
  (Pennsylvania helmets, $1.3 billion, not the Michigan mirror maker), American Apparel (Alabama uniforms, $983 million),
  NVE, Inc. (Virginia, $716 million), Tidewater, Snap, ATI, Matson and others.
- **Parent records that hold another group.** Some of the service's parents carry a listed company's name and
  someone else's businesses: Resideo with Honeywell's aerospace units, Altair with Siemens, Etsy with Nightwing, Univar with
  Apollo's holdings. The amounts say nothing about the named company.

No stricter name rule catches these, so a name match is now only a candidate. It is used when
`registry/contract-recipients.tsv` (in the program, checked by tests) says `yes` for that recipient id and company. The list
holds 1,382 decisions: 1,307 yes (679 because the home state agrees, 628 checked by hand from the name, place and
subsidiaries), 75 no. A new match is not used; it goes to `data/contracts/to-review.tsv`. The state was used only
for the check: no address is stored. After it: **1,306** recipients to **1,059** companies.

The checker was the AI assistant, not an independent person, and "home state agrees" is strong but not
proof. Parents without a stated place (about 440) rest on their name and subsidiaries. Borderline cases were
refused, so some real figures are missing (Timken, Vontier and Clarivate, whose records are mixed). Lobbying links
stay with the name rules: 85 random or doubtful ones and every link by a former name or an `LLC` ending were
read with no wrong one found; there are far fewer clients (20,737) and most are the company itself.

Also changed: a quarter of lobbying is shown only once read after its reports were due, since a quarter read early
looks far too low, and `update.ps1` runs both sources last, without holding up the day when one of the sites is down.
