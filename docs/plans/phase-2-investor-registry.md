# Phase 2 plan: the investor registry

**Status:** draft for the maintainer (2026-11-28). Roadmap dates: March to May 2027; started when the
maintainer says so (phase dates are not limits). Nothing here is built yet. Numbers in this document were
measured on the development database on 2026-11-28.

## 1. The problem in one paragraph

Today every filer is a separate **candidate**: one SEC CIK, one Bioguide id, or one name seen without a CIK.
The lookup shows candidates side by side and never merges them (ADR 0010), which is honest, but it means
one real investor can appear several times and two real investors can look alike. Phase 2 adds an
**investor id** over the candidates: a stable identity for one real person or organisation, built only
from evidence (an SEC identifier, a filing that states the link, or a confirmed review), with every link
explained and reversible. It also records **relationships** between investors (a fund and its manager,
members of a 13D group, a parent and its subsidiaries) without pretending they are the same.

## 2. What "done" looks like (Gate 2)

1. Every candidate in the name index belongs to exactly one investor; most investors have one candidate,
   and the ones with several show why ("same CIK", "SEC name change on 2019-03-04", "reviewed by the
   maintainer, filing 0001193125-24-012345").
2. Profiles and the extension show one investor with all of its roles, trades, stakes, holdings and House
   reports, and a "Why these are linked" panel with the evidence for each link.
3. Relationships are shown as relationships: "BlackRock Fund Advisors reports under BlackRock, Inc.",
   "member of a 13D group with Elliott Associates", never as merges.
4. Measured quality: on a hand-checked sample, **no wrong automatic link** (precision 100% on the sample,
   at least 99% estimated), and the share of real duplicates found is measured and written down.
5. A correction (wrong or missing link) can be made in one line with its proof, is kept in the repository,
   reviewed like code, and applied on the next build.
6. Fund-position events and alerts (moved here from Phase 3): a followed investor opening, adding to,
   cutting or closing a position shows up as an event, with the 13F as its receipt.

## 3. What exists today (inputs)

| Source | Identities | Identifier | Notes |
| --- | --- | --- | --- |
| Forms 3/4/5 owners | 172,343 CIKs | CIK | 3,302 CIKs filed under more than one name (spelling, marriage, middle initial); 489 exact names belong to two or more CIKs (namesakes, or one person given two CIKs) |
| Schedule 13D/G persons | 7,419 with a CIK, 18,278 names without | CIK when given | person types: IN (individual) 32,757 rows, OO 30,293, IA 26,237, PN 23,761, HC 22,992, CO 15,687. 5,482 CIK-less holders already join their CIK by exact name (people index, 2026-11-28) |
| Form 13F managers | 11,556 CIKs | CIK, 13F file number | 1,481 are also Form 3/4/5 owners, 650 also 13D/G persons. Other managers included in a report (OTHERMANAGER2: CIK, file number, name) are in the data sets but not read yet |
| Form 144 sellers | 33,389 (company, seller name) pairs | none (name only) | relationship to the company as filed |
| Item 408 plan holders | about 2,600 names | none | name as the company wrote it |
| Contest filers | about 1,000 | CIK | |
| House members | 12,770 people (396 with reports) | Bioguide id | 57,806 transactions read |
| Name index today | 204,004 candidates | `cik:`, `holder:`, `bioguide:` | kinds: insider 162,476; official 12,770; fund 9,211; holder 8,228; holder+insider 8,089; fund+holder+insider 902; fund+holder 839; contest 584 |

SEC sources not used yet that matter here:

- **Submissions** (`data.sec.gov/submissions/CIK##########.json`, or the nightly bulk
  `Archives/edgar/daily-index/bulkdata/submissions.zip`): each filer's name, **former names with dates**,
  entity type, SIC code, state of incorporation, tickers. The bulk zip avoids about 200,000 single requests
  (7 hours at 8 a second); its size must be measured first.
- **`company_tickers.json`**: ticker, CIK and name of every current SEC registrant with a ticker, foreign
  issuers and ETFs included (one request).
- **13F OTHERMANAGER / OTHERMANAGER2**: which managers report together (fund families).

## 4. Principles (unchanged from the project, made specific)

1. **Evidence or nothing.** A link exists only with a rule id and a receipt (accession or SEC page), or a
   reviewed correction. No fuzzy-name merges are ever applied automatically.
2. **Point in time.** Links and relationships have `known_on` (when the evidence became public) and,
   where it applies, `valid_from` / `valid_to` (a name change, a manager joining a family). A rebuild for
   an earlier date gives the registry as it was knowable then, like the ledger (ADR 0002).
3. **Versioned rules.** Link rules are versioned like event rules (`registry.same_cik@1`); a change is a
   new version, and the build records which version made each link.
4. **Reversible.** The registry is derived and rebuilt from the ledger plus the corrections file; nothing
   in the ledger is changed. Dropping a rule or a correction and rebuilding undoes its links.
5. **Public roles only** (principle 4). No relatives, no footnote names (trusts named after children,
   spouses), no addresses, no CUSIPs. A person enters the registry only through a public market role
   already in the name index.
6. **Never more certain than the evidence.** Three tiers, and the app says which tier a link is:
   - **A, stated by the SEC:** same CIK, or a name change in the SEC's own records. Applied automatically.
   - **B, stated in a filing:** a filing that names both identities in a way that means "the same filer"
     (rules below). Applied automatically, shown with its evidence.
   - **C, suggested:** name and context agree, but nothing states it. Never applied until reviewed; sits
     in the review queue.

## 5. Data model (migration `0013_registry`)

All derived, rebuilt by `oe registry-build`, except the corrections, which live in the repository.

```text
investor            investor_id (stable, see 5.1), kind (person | organisation | unknown),
                    display_name, first_on, last_on, built_by (registry version)
identity            identity_key (cik:…, holder:…, bioguide:…, f144:<company cik>:<name tokens>,
                    i408:<company cik>:<name tokens>), investor_id, source kinds
link                investor_id, identity_key, rule_id (e.g. registry.same_cik@1), tier (A|B|C),
                    evidence_url, evidence_accession, known_on, valid_from, valid_to, note
relationship        from_investor, to_investor, kind (reports_under | manages | group_member |
                    subsidiary_of | joint_filer), rule_id, tier, evidence_url, known_on,
                    valid_from, valid_to
alias               investor_id, name, source (filed | sec_former_name | bioguide), first_on, last_on
review_item         candidate pair, suggested rule, score, evidence summary, status (open |
                    accepted | rejected), decided_on (a decision becomes a correction line)
registry_build      version, built_at, counts per rule and tier, sample checksums
```

Corrections, in the repository: `registry/corrections.tsv`, one line each:

```text
action  identity_a       identity_b       proof (accession or SEC URL)       reviewer  date        note
link    cik:1234567      cik:7654321      0001193125-24-012345               maint.    2027-03-02  same person, second CIK issued in 2019
split   cik:1111111      holder:ACME FUND https://www.sec.gov/…              maint.    2027-03-05  different funds, same name
```

A database test checks that the registry tables have no address, CUSIP or family-name columns, and a
repository test checks every correction line has a proof.

### 5.1 Stable investor ids

An investor id must not change when the registry is rebuilt, or bookmarks, watchlists and alert keys
break. Rule: the id is derived from the investor's **anchor identity**, the oldest tier-A identity in it
(`inv:cik:1067983`, `inv:bioguide:P000197`, `inv:holder:...` when there is no CIK). When two investors
merge, the merged one keeps the older anchor and the other id is kept as a redirect (`investor_redirect`),
so old links still resolve. When a correction splits an investor, the part without the anchor gets a new
id from its own anchor.

## 6. Link and relationship rules (first versions)

| Rule | Tier | What it links | Evidence | Expected effect |
| --- | --- | --- | --- | --- |
| `registry.same_cik@1` | A | every identity with the same CIK across Forms 3/4/5, 13D/G, 13F, contest | the CIK | already true in the index; becomes explicit |
| `registry.sec_former_name@1` | A | aliases of one CIK, with dates | submissions `formerNames` | aliases for search; "filed as X until 2019" |
| `registry.holder_name@1` | B | a 13D/G person without CIK to the single CIK candidate filing under exactly that name | the 13D/G filings, both | formalises the 5,482 joins of 2026-11-28 |
| `registry.group_member@1` | relationship | 13D/G reporting persons of one filing | the filing | "acted as a group with" (not identity) |
| `registry.f13_included_manager@1` | relationship | a 13F filer and the other managers it includes | OTHERMANAGER2 (CIK, file number) | fund families: BlackRock, Inc. and its advisers |
| `registry.f13_notice@1` | relationship | a 13F-NT filer and the manager it says reports for it | the notice's other-manager list | Berkshire's insurance subsidiaries → Berkshire |
| `registry.joint_filer@1` | relationship | Form 3/4/5 co-owners of one filing | the filing | "files jointly with" (often a person and their fund) |
| `registry.f144_insider@1` | B | a Form 144 seller to the Form 3/4/5 insider of the same company with the same name tokens, when exactly one insider of that company matches | both filings | Form 144 notices on the insider's profile |
| `registry.i408_insider@1` | B | an Item 408 plan holder to the insider of the same company with the same name tokens, exactly one match | the 10-Q/10-K and a Form 4 | plan adoptions and endings on the profile |
| `registry.official_insider@1` | C | a House member and a Form 3/4/5 owner with the same name | both | review only: members who were company directors |
| `registry.namesake@1` | C | two CIKs with the same exact name and the same company, or overlapping roles | the filings | review queue for the 489 same-name CIK groups |

Rules not in the first version, on purpose: names inside footnotes and remarks (trusts, family members:
principle 5), fuzzy spelling matches across companies, anything from outside the SEC and the House Clerk.

## 7. Issuer side (companies), needed by 13F and the app

The same problem exists for companies, smaller and easier, and Phase 3's leftovers need it:

1. **Company names and tickers over time:** submissions `formerNames` and tickers, plus
   `company_tickers.json`, into an `issuer_alias` table. Fixes renamed companies on company pages and in
   search ("Facebook" finds Meta Platforms).
2. **13F holdings of companies without Forms 3/4/5** (foreign issuers, ETFs): link through
   `company_tickers.json` and submissions names. Expected: linked value from 95-96% to about 99% (done 2026-11-28: 92-95% once wrong links were removed; the rest is mostly trusts of many funds, left out on purpose). Needs a
   relink step (re-read the kept zips; holdings are append-only, so links move to a derived
   `f13_holding_link` table) and a company page that works for a company with no insider filings.
3. **Company search over every issuer,** not only those with events (today `find_companies` reads
   `event_feed`).

## 8. Work packages, order and estimates

Estimates are in working sessions of the kind used so far (one session: a few hours of building, testing
and checking on real data). Machine time for downloads and builds is listed separately.

| # | Package | Depends on | Sessions | Machine time |
| --- | --- | --- | --- | --- |
| P0 | Decisions (section 11), gold sample design | none | maintainer | none |
| P1 | Issuer side: `company_tickers.json` + submissions names, issuer aliases, company search over all issuers, company page without insider filings | none | 1-2 | submissions bulk: measure; tickers: seconds |
| P2 | 13F relink and 13F-only companies (section 7.2). **Done 2026-11-28** with the ticker list part of P1: linked value now 92-95%, and the wrong links of the first load (Shopify to Blackstone, Vanguard funds to Coca-Cola and others) are gone | P1 | 1 | about 5 min per relink of 5 data sets |
| P3 | Older 13F quarters: incremental position rebuild (per changed manager-quarter instead of all), then load back to the chosen year | none | 1 | about 1 to 1.5 h for 2013 onward (see below) |
| P4 | Registry schema, build command, tier-A rules, stable ids, redirects | P1 | 2 | build: minutes |
| P5 | Tier-B rules (holder name, Form 144, Item 408) and relationship rules (group, joint filer, 13F families and notices; reading OTHERMANAGER2) | P4 | 2 | relink of 13F data sets |
| P6 | Review queue: tier-C suggestions, a review page in the web app, decisions written as correction lines | P4 | 1-2 | none |
| P7 | App and API: `/v1/investor/{id}`, lookup grouped by investor, profile with all identities and "Why these are linked", relationship lists, the extension showing investors | P4, P5 | 2 | none |
| P8 | Quality: gold sample of about 300 pairs checked by hand (maintainer), precision and recall report, tests and synthetic fixtures for every rule | P5 | 1 + maintainer review | none |
| P9 | Fund-position events and alerts (from Phase 3): `fund.new_position@1`, `fund.exit@1`, `fund.big_change@1` on 13F changes, watchlists by investor id, existing Discord/webhook delivery | P4, P3 for history | 1-2 | event build: minutes |
| P10 | Docs, ADR 0013 (registry), CONTRIBUTING (corrections), release notes | all | 1 | none |

Total: about 13 to 17 sessions, plus the maintainer's decisions and the hand-checked sample. A sensible
order: P0, then P1 and P3 in parallel (independent), P2, P4, P5, P6 and P8 together, P7, P9, P10.

## 9. The two 13F leftovers, measured where possible

**Older quarters (P3).** The SEC lists data sets from 2013 Q2 to 2026 (about 54 zips; 35 MB in 2013,
about 90 MB now). Loading one recent set takes about 40 s and adds about 1.3 GB (holdings and positions);
older sets are smaller. Back to 2013: roughly 110 million holdings and 50 GB of database, about 35 minutes
of loading, and today's full position rebuild would take about 30 minutes each time (it rebuilds every
quarter on every load). So before loading history the rebuild should become incremental (only the
managers and quarters a load touched). Back to 2020 instead: about 24 sets, 25 GB, 20 minutes. The disk has
107 GB free. Recommendation: incremental rebuild first, then load back to 2020, and further only if a
study needs it.

**Companies that only appear in funds' reports (P1 + P2).** Mostly foreign companies (ASML, Shopify,
Toronto-Dominion, TotalEnergies) and ETFs, about 4-5% of reported value. They have CIKs (they file 20-F,
40-F, 6-K or N-forms) and are in `company_tickers.json`. About 2 sessions of work including the company
page that works without insider filings; about 5 minutes to relink.

## 10. Quality plan

- **Gold sample:** about 300 candidate pairs drawn by the build (all tiers, all rules, plus random
  same-name pairs), each checked by hand against the filings by the maintainer; stored as
  `registry/gold.tsv` (identity keys and the verdict only).
- **Targets:** no wrong tier-A or tier-B link in the sample; tier-C acceptance rate reported per rule;
  duplicates found as a share of the sample's true duplicates (recall), written down, no target.
- **Every rule** gets synthetic fixtures (invented names) and a database test; the build report counts
  links per rule and tier and fails loudly when a rule's count jumps by more than a set factor between
  builds (a sign of a broken rule).

## 11. Decisions for the maintainer (P0)

1. **Tier B shown merged, or only grouped?** Recommendation: merged, with the evidence one click away.
2. **Who may review tier C?** Recommendation: the maintainer only for now; contributors send correction
   lines by pull request (CONTRIBUTING, "Registry corrections").
3. **Submissions bulk zip:** its size is unknown (likely several GB). Download it once and keep it in
   `data/`, or read only the CIKs in the ledger through the API (about 200,000 requests, 7 hours)?
4. **House members linked to SEC filers:** allowed at all, given the non-commercial limits on House data
   (5 U.S.C. 13107)? Recommendation: tier C only, reviewed, and shown on the member's profile.
5. **How far back for 13F** (section 9): 2020 recommended.
6. **Publishing the registry:** waits for the data licence (ADR 0003). Until then it stays local.

## 12. Risks

| Risk | What could go wrong | Guard |
| --- | --- | --- |
| A wrong merge | two namesakes shown as one person | no fuzzy automatic links; tier C only by review; corrections; gold sample |
| Id churn | bookmarks and alert keys break after a rebuild | anchor-based ids, redirects (5.1), a test that a rebuild keeps every id |
| Private people pulled in | relatives or trusts named in footnotes | principle 5; rules never read footnotes; allowlisted columns; tests |
| Size and speed | 13F history and relationships grow the database | incremental rebuilds; history back to 2020 by default |
| Source changes | SEC page or file layout changes (it did in 2024 and 2026) | links read from the pages; readers fail loudly with counts |
