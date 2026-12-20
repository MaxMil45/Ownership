# ADR 0019: Form D, private raises and their related persons

**Status:** accepted (2026-12-20). Roadmap Phase 3, `docs/plans/show-more.md` row 3.

## Context

A Form D is the notice an issuer files with the SEC when it raises money without registering the
offering (Regulation D, Rule 504, 506(b), 506(c), or Section 4(a)(5)). It names the issuer, the
amount offered and sold, the number of investors, the exemptions claimed, the date of first sale and
the issuer's **related persons**: executive officers, directors and promoters. Most issuers are
private funds and small companies, but public companies and their insiders also appear (a listed
company's private placement, an executive's own fund). The related persons are an affiliation source
we do not have: Forms 3/4/5 only name insiders of companies with registered securities, so a Form D
shows who runs the private company or fund next to the public one.

The SEC publishes every Form D as tab-separated tables, one zip per quarter, on
`https://www.sec.gov/data-research/sec-markets-data/form-d-data-sets`. Checked 2026-12-20 on the live
site (75 zips, 2008q1 to 2026q3). The file name is `<year>q<n>_d.zip` or, for 2008q2 to 2013q4 except
2012q1, `<year>q<n>_d_0.zip`; the folder differs between years (`/files/structureddata/data/form-d-data-sets/`,
`/files/datastandardsinnovation/data/form-d-data-sets/` for 2026q2 and later), so the links are read
from the page, as for 13F (ADR 0012). Each zip has one folder with `FORMDSUBMISSION`, `ISSUERS`,
`OFFERING`, `RECIPIENTS`, `RELATEDPERSONS`, `SIGNATURES` (`.tsv`), `FormD_metadata.json` and a readme.
2026q3: 3.6 MB, 15,952 filings (10,291 D and 5,661 D/A), 16,161 issuers, 50,015 related persons.

Terms: the page carries no licence beyond the SEC's open-data notice, and a disclaimer: the data is
"presented without change from the as-filed submissions", the SEC "cannot guarantee the accuracy",
extraction may have added errors, and the sets "are not a substitute for" the filings. We keep that
wording in the app (data page and the section's introduction) and link each row to its filing.

## Decisions

1. **Source: the quarterly data sets**, downloaded once each into `data/form_d/` through the
   rate-limited SEC client (`.zip.part`, renamed when complete), as `oe bulk-13f`. `oe bulk-form-d`
   (`--last N`, `--all`, `--offline`, `--no-load`, `--dry-run`). Filings after 5:30 pm on the quarter's
   last business day land in the next set; a later set never changes an earlier filing, so loading
   is additive.
2. **Read only what is needed.** `FORMDSUBMISSION` (accession, file number, filing date, type D or
   D/A, test or live), `ISSUERS` (CIK, name, entity type, jurisdiction of incorporation, year of
   incorporation, state or country code, primary flag), `OFFERING` (all the amounts, exemptions,
   first sale date, investor counts, fees, previous accession), `RELATEDPERSONS` (name,
   relationships, the clarification text). **Not read:** `RECIPIENTS` (placement agents), `SIGNATURES`
   (signers), and in the tables above **every street, city, zip, phone** column, the issuer's
   too. Of the issuer we keep only the state or country code. Related persons' addresses are in the
   files and never read. A database test checks that no Form D table has such a column.
   Test filings (`TESTORLIVE` other than `LIVE`) are skipped and counted.
3. **As filed, append-only, point in time (ADR 0002).** `form_d_filing`, `form_d_offering` and
   `form_d_related_person` are append-only, keyed by accession number, written with
   `INSERT .. ON CONFLICT DO NOTHING` after a `COPY` into a temporary table, in one transaction per
   data set; a data-set log (`form_d_data_set`) records name, load time and row counts, and loading the
   same zip twice writes nothing. `known_on` is the filing date (the data set has the date, from
   2008 sometimes with a time; the Eastern date is taken). The valid-on date of the offering is
   the first-sale date, when filed.
4. **Amendments supersede, never overwrite.** A Form D/A is a complete new statement. All filings of
   one offering share the SEC file number (`021-...`), so "the offering as known on a day" is the
   latest filing with that file number and `known_on <= day`; every earlier filing stays and is
   shown as history. `previous_accession` is kept as filed. Totals per year count each offering
   once, by its latest statement as of the end of the period asked for (the first filing's year
   decides the year bucket).
5. **Related persons in the registry.** A related person has a name and a role and no SEC number.
   Like Form 144 and Item 408 names (ADR 0013 addendum 3) the identity is
   `fd:<issuer CIK>:<name key>`, and the new rule `registry.form_d_related@1` (tier B) links it to an
   investor only when the person's name tokens equal those of **exactly one** Form 3/4/5 owner
   of the same issuer CIK (so only issuers that also file Forms 3/4/5). Two owners with the name,
   or a reviewed split, gives a review item. Nothing is matched across companies and no fuzzy or
   near-name suggestion is made for Form D. A related person of a private issuer stays a name on
   that Form D (shown on the person lookup by exact name only as "named in private offerings" when
   the registry linked it). Reviewed corrections work as for Form 144.
6. **Read in the app.** `GET /v1/company/private-raises?cik=` (latest statement per offering,
   totals per year, related persons) and `GET /v1/investor/form-d?id=` (roles of a linked
   investor). Company page section "Private fundraising (Form D)"; person profile section "Named
   in private offerings". Companies that only appear in Form D are not yet in company search.

## Measurement to report (filled in an addendum after the run)

Download and load time of the last four quarters, extrapolated to 2008 onwards; rows per table;
filings that failed to read; for the registry: identities added, linked, queued for review; spot-checks
of three filings against their SEC pages.

## Consequences

- Private raises become visible next to the public record, with the SEC's own disclaimer.
- The set holds names of private individuals as officers of small issuers; the same names are public
  on the filing, and we store no address or phone. The related persons come from the filing as
  written and are linked only on exact name evidence.
- The `fd:` identities need the corrections and review code to accept a third prefix.

## Addendum (2026-12-20): what was measured

- **Time.** Last four quarters (2025q4 to 2026q3): 6.4 s in all (1 s download, about 1 s read and load per
  quarter, 3.5 to 3.8 MB each). All 75 data sets (2008q1 to 2026q3): 98 s with downloads under the shared
  rate limiter, 716,003 + 62,963 filings. A repeat run writes nothing (0.3 s a set to read and skip).
- **Rows.** 778,966 filings (478,216 Form D, 300,750 D/A, 483,090 distinct SEC file numbers), 2,987,521
  related persons, filings from 2008-01-02 to 2026-09-30; no test filing and no unreadable filing in any set.
  The two date formats seen (`30-SEP-2026`, `2008-01-02 06:01:00`) are both read. Quirk kept as filed: the
  single 2008q1 filing carries a 2009 accession number.
- **Registry (`registry.form_d_related@1`).** Of the 2.99 M related-person rows only the 165,840 at issuers that
  also file Forms 3/4/5 (4,866 companies; 73,455 distinct issuer-and-name pairs) can match. Result: 22,036
  `fd:` identities tied to an insider (tier B, all exact name tokens at one issuer, e.g. Elon Musk as officer
  of Tesla's 2018 offering and of SpaceX's 2022 offerings), 27 ambiguous names for review, 47,027 matched no
  owner. The drift guard stayed green (tier B 37,636 to 59,672, under the 3x limit); registry build 31 s.
- **Spot-checks against the filings** (primary document of the SEC filing, 2026-12-20): Tesla 0001288257-18-000026
  (offering and sold $19,999,931, 1 investor, first sale 2018-11-08, 14 related persons: 9 directors, 6 officers,
  1 promoter), LH Private Consumer Credit 0000905148-26-001231 (D/A, offering "Indefinite", sold $5,700,000,
  2 investors, 7 persons) and ICG Charge Me II 0001928045-22-000001 (offering and sold $10,175,025, 17
  investors, 6 persons): every figure and relationship count equals the database row.
