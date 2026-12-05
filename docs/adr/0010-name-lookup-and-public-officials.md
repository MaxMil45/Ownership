# ADR 0010: Name lookup in the browser, and public officials

**Status:** proposed · **Date:** 2026-11-23

## Context

Two linked ideas from the maintainer:

1. **Name lookup in the browser.** A browser extension (Chrome and Edge, Manifest V3): the user highlights a person's or fund's name on any web page and sees what that name is in. For example: officer or director of company X, with recent Form 4 buys and sales; Form 144 planned sales; 13D/13G holder of Y; proxy-contest challenger at Z; later, member of Congress. Every fact carries its receipt (the SEC filing link) and its acceptance date.
2. **Public officials.** When and how to add them: Congress STOCK Act periodic transaction reports (PTRs) from the House Clerk and the Senate's eFD site, possibly OGE Form 278 for the executive branch.

What the ledger holds today (dev database, counted 2026-11-23):

| Source | Names | Identifier |
| --- | --- | --- |
| Forms 3/4/5 since 2015 (`filing_owner`) | 172,315 owner CIKs (84,058 with a filing since 2024) | CIK, always. **Names and roles are not stored** (see below) |
| Schedule 13D/G since 2024-12-23 (`schedule13_person`) | 23,308 distinct names | CIK on 27,300 of 158,742 rows (13D only; a 13G gives none). 32,720 rows are type `IN` (individual) |
| Form 144 since 2023 (`form144_notice.seller_name`) | 31,257 distinct names | none for the seller (`filer_cik` is often the broker or agent) |
| Contest headers since 2015 (`contest_filer`) | 1,011 CIKs | CIK, always |
| Item 408 arrangements since 2023-10 (`trading_arrangement.person`) | 2,561 distinct names | none; free text written by the company (173 rows name nobody) |

Two facts shape the design:

- **The Form 3/4/5 tables keep the owner's CIK but not the owner's name, director/officer/10% flags, officer title or the issuer's name.** The parsers and the bulk reader already produce all of these (`ReportingOwner`, `Relationship`, `Issuer` in `oe-core`; `RPTOWNERNAME`, `RPTOWNER_RELATIONSHIP`, `RPTOWNER_TITLE`, `ISSUERNAME`, `ISSUERTRADINGSYMBOL` in `oe-bulk`); `oe-store` drops them on load. A people index needs them first.
- **Not every name in the ledger is a public role.** Form 144 sellers include "Member of immediate family of any of the foregoing" (511 notices), "Shareholder" (944) and "See Remarks" (454); 13D/G reporting persons include individuals who are part of a group; Form 4 footnotes name trusts and relatives. Principle 4 in `README.md` ("public roles only, never private individuals") applies to every row the index takes.

Phase 2 of the roadmap (investor registry, entity resolution) is the real answer to "who is this name". It is months away. The question is what can ship before it without guessing.

## Decision (proposed)

### 1. Architecture: extension → local `oe serve` → PostgreSQL ledger

Three options were weighed:

| | Selected text leaves the machine | Works offline | Fresh | Who can use it | New work |
| --- | --- | --- | --- | --- | --- |
| **A. Local endpoint** (`oe serve` on 127.0.0.1, reads the ledger) | No | Yes | As fresh as `oe follow --db` (about a minute) | Anyone running the ledger (Docker + `bulk-insider` + `db-load`) | Small HTTP server, lookup queries |
| **B. Published static index** (a file built from the ledger, downloaded whole by the extension) | No, if downloaded whole; a prefix shard would reveal the first letters | Yes, after download | As often as it is rebuilt (daily) | Anyone with the extension | Index builder, file format, hosting, data licence (ADR 0003) |
| C. Hosted lookup API | **Yes**, every selection | No | Live | Anyone | A server to run and pay for; logs of what people look up |

**Recommendation: A first, B later, never C.** A fits the project as it is: the ledger exists, the maintainer runs it, nothing new is published, and no data licence is needed yet. B is what makes the extension useful to people without a database; it waits for the ADR 0003 decision and reuses A's output format (the static file is a dump of what the endpoint would answer, keyed by name token). C sends every highlighted name to a server and is ruled out.

Details of A:

- `oe serve` in `oe-cli`: a small HTTP/1.1 server on `std::net::TcpListener`, no new dependency (ADR 0001). It needs no `net` feature (it makes no outgoing requests). JSON is written with the escaping `oe-alerts` already has (`render::json_string`).
- **Bound to 127.0.0.1 only** (refuses another address unless a later ADR says otherwise). One endpoint: `POST /v1/lookup` with the name in the JSON body, so it appears in no URL, history or log; `GET /v1/health`.
- **Only the extension may call it.** Any web page can send requests to localhost, so: the `Host` header must be `127.0.0.1:<port>` (blocks DNS rebinding); the request must carry a token that `oe serve` prints once at start and the user pastes into the extension's options page; no CORS headers for web origins, only for the extension's `chrome-extension://` origin. Read-only database role recommended in `docs/how-to-run.md`.
- **No query log.** `oe serve` prints counts and timings, never the looked-up text.

Details of the extension (MVP):

- Plain JavaScript, no build step, in a new top-level folder `extension/` (like the dashboard template, ADR 0007). Manifest V3; Chrome and Edge take the same package.
- **Triggered by the user only:** a context-menu item "Look up in Ownership Engine" on selected text. The selection comes from the context-menu event, so the MVP needs **no content script and no permission to read pages**. Permissions: `contextMenus`, `storage`, and the host permission `http://127.0.0.1/*`. Results show in the extension's side panel (or a popup window).
- Text from filings is inserted with `textContent` only; links only to `https://www.sec.gov/` (same rules as the dashboard).
- Loaded unpacked for now. Publishing to the Chrome Web Store or Edge Add-ons needs a developer account and is the maintainer's.
- Later, not MVP: a small overlay next to the selection (needs `activeTab` and `scripting`); the static index of option B in the extension's IndexedDB for offline use without a database.

### 2. Name matching: candidates, not guesses

- **Show candidates with their identifier and role; never merge.** Each candidate is one CIK (or, where the source has no CIK, one exact normalised name plus the company it appeared under). Two CIKs with the same name are two candidates until Phase 2 links them with evidence.
- **Normalisation**, a new std-only function in `oe-core/src/text.rs` (the shared helpers live there): upper case, letters and digits only, drop suffixes and honorifics (JR, SR, II, III, MR, MRS, MS, DR, MD, PHD, CPA, ESQ), compare tokens as a set so that "SMITH JOHN A" (SEC order) and "John A. Smith" (page order) meet. An initial matches any token with that first letter. Entity names also drop legal forms (INC, LLC, LP, LTD, CORP, ...).
- **Rules:** every token of the selection must match a token of the candidate. A selection of one token ("Smith", "Mr. Smith") is answered with "N candidates, select the full name" and no list once N is over 10. Results are ranked: exact token set, then by most recent filing. At most 10 candidates, each with CIK, roles, companies, first and last filing date and the number of filings.
- **What a candidate shows**, each line with its accession link and its acceptance date (US Eastern; "filing date only" for bulk-loaded Form 3/4/5, whose time is not known, ADR 0008):
  - insider: role and title as filed at each company, with the dates seen; the latest open-market buys and sales (code P/S) with shares, price and dollar value;
  - Form 144: planned sales with value and approximate sale date;
  - 13D/13G: holder of which class of which company, percent, passive or active, latest amendment;
  - contest: challenger (or company) in which contest;
  - Item 408: plan adopted or ended, as the company wrote it ("name as written by the company"; matched by name and company, no CIK).
- **Never addresses.** The tables hold none (ADR 0009 has a test for it); the index builder takes columns from an allowlist, and a test checks the endpoint's output fields against it. No CUSIPs (ADR 0003).
- **Principle 4, made concrete.** A name enters the index only in a public market role:

| Source | Indexed | Not indexed |
| --- | --- | --- |
| Form 3/4/5 | every reporting owner (a Section 16 insider by law, or a 10% holder) | names in footnotes and remarks (trusts, relatives) |
| Form 144 | sellers who pass `Form144::is_insider` (officer, director, 10% holder), plus "Former Officer" and "Former Director" | "Member of immediate family", "Shareholder", "See Remarks", "Affiliate" alone, and anything else |
| 13D/G | reporting persons that are entities, and individuals who file under their own CIK (13D) or appear as Form 3/4/5 insiders | other individuals inside a group filing (listed under the group's entry, not searchable on their own) |
| Contest | every filer (a participant in a public solicitation) | |
| Item 408 | the person as named (an officer or director by definition of the item) | |

  A name outside the index gets "No public ownership role found", which says nothing about the person.

- **Before Phase 2 (the minimal people index).** One derived table, rebuilt from the ledger by a command and safe to drop (it is not part of the append-only ledger): one row per candidate (CIK or name-and-company), its display names, roles and date range, and a token table for lookup (B-tree on token; no `pg_trgm`, no fuzzy matching). Phase 2 later adds an investor id over these candidates, with the evidence for each link; the extension then groups candidates under it instead of listing them apart.

### 3. Public officials: House first, local only, never redistributed

**What was checked.** Nothing in this section was checked against the live sites or the text of the statute for this ADR: no page was opened, nothing downloaded. Everything about the external sources comes from general knowledge as of 2026 and is marked **(unverified)** where a detail matters for the code. Task O0 below confirms these points by hand before any code is written. What *was* checked comes from this repository: the SEC sources and parsers already built, ADR 0003, `CLAUDE.md` and principle 4.

#### 3.1 Sources and formats

| Source | Who | What we would read | Format | Access | Recommendation |
| --- | --- | --- | --- | --- | --- |
| **House Clerk, financial disclosure** | members of the House (and candidates) | periodic transaction reports (PTRs) | one zip per year holding an index of every disclosure filed that year, as XML and text: name (prefix, last, first, suffix), filing type (a letter; `P` for PTR), state and district (`CA12`), year, filing date, document id **(unverified: file names, fields and codes)**. Each PTR is a PDF at a path built from the year and the document id **(unverified)**. PTRs filed through the House's online system are generated PDFs with a text layer; paper PTRs are **scanned images**. The document id may tell the two apart (by its first digit) **(unverified; to measure)** | public, no sign-in, no terms page **(unverified)** | **First.** The index alone gives a receipt for every PTR (name, filing date, link). Then read the text-layer PDFs. Scanned PDFs: listed with their link and "scanned, not read"; no OCR |
| **Senate eFD** | senators (and candidates) | PTRs | search behind a page where the visitor confirms they understand the legal limits on use (3.2). Electronically filed PTRs are HTML pages with one table row per transaction (transaction date, owner, ticker, asset name, asset type, type, amount, comment) **(unverified: columns)**; paper PTRs are scanned page images | the maintainer must read and accept the page personally, in a browser | **Second, and only after the maintainer's decision** on whether a program may fetch from it after the maintainer accepts. Neither `oe` nor an assistant accepts it. If yes: HTML tables only; paper filings listed with their link, not read |
| **OGE, Form 278-T** | executive branch: President, Vice President, Senate-confirmed appointees and some senior staff | periodic transaction reports | PDFs. Some are posted by OGE or the agencies; many only on request with OGE Form 201, which asks for the requester's name, occupation and purpose **(unverified)** | per request | **Not planned.** A per-request form that names the requester does not fit an automated tool. Revisit only if OGE publishes 278-Ts in bulk |

Also left out: **annual financial disclosure reports** (House and Senate) and OGE 278e. They list assets such as real estate, which can locate a home, and they are not trades. Candidates who are not members: left out at first; a candidate who never takes office is closer to a private individual (principle 4). Revisit with the maintainer.

#### 3.2 Legal limits and what they mean here

The Ethics in Government Act, section 105(c), now 5 U.S.C. 13107 **(unverified: the new section number as given by the maintainer; the content below is from the older text)**, makes it unlawful to obtain or use a financial disclosure report:

- for any unlawful purpose;
- for any commercial purpose, other than by news and communications media for dissemination to the general public;
- for determining or establishing anyone's credit rating;
- for soliciting money, directly or indirectly, for political, charitable or other purposes.

The Attorney General can bring a civil action; there is a civil penalty **(unverified: amount)**.

What this means for this project (not legal advice; the maintainer should get advice before anything with officials data is published or offered to others):

- **The Apache-2.0 code is fine.** Writing and publishing a program that reads these reports is not obtaining or using them. The limits fall on whoever runs it and on what they do with the result. Apache-2.0 allows commercial use of the *code*; that does not license commercial use of the *data*, and the docs must say so.
- **The tool says it, every user decides for themselves.** `oe` prints the four limits the first time an officials command runs, and refuses to download until the user sets `OE_OFFICIALS_ACK=1` themselves (the user's own statement; the tool never sets it, and an assistant must not either). The same text goes in `docs/how-to-run.md`.
- **No published data, ever.** ADR 0003 will choose CC-BY, ODbL or CC0 for published data; all three allow commercial reuse, so officials data is excluded from any release, from the static index (option B), and from any hosted service. ADR 0003 already lists this constraint; its decision should say "officials data excluded" explicitly.
- **No real reports in the repository.** Fixtures for officials are **synthetic** (invented, like `fixtures/form4/synthetic/`), not real PTRs: a committed real report is a redistribution. Real documents used for checking stay in `data/` (not committed); tests that need them are `#[ignore]` and read from `data/`, as the database tests do.
- **Alerts** go to the user's own destinations only. The docs warn that posting officials alerts to a paid or commercial channel is the user's legal responsibility.
- **No donor data.** No FEC contributions, no FEC or OpenSecrets ids imported, no "who funds this member" (`CLAUDE.md`; FEC data has its own restriction on using contributor names).
- **Privacy inside a PTR.** Only the official is indexed and searchable. Trades by a spouse or dependent child show as an owner code ("spouse", "dependent child", "joint") on the official's report; no spouse's or child's name is stored. No addresses (PTRs normally carry none; the parser takes fields from an allowlist anyway).

#### 3.3 Point-in-time model

Same principles as ADR 0002, in new tables (3.6):

- **`valid_on` = transaction date** as written on the line.
- **`known_on`:** the House and Senate show a filing date. Reports are made public some days after filing **(unverified: the House and Senate posting delay)**, so the filing date can be *earlier* than the public could know. Store both: `filed_on` (as stated) and `first_seen_at` (when `oe` first saw the report in the index). `known_on` = `first_seen_at` for anything followed live; for history loaded later only `filed_on` exists, so those rows carry `known_basis = 'filed'` and evidence studies (Phase 4) must treat them as possibly too early (or apply a lag). This is the reverse of the bulk Form 4 case (ADR 0008), where the stand-in date is never too early; say so in the spec of every rule.
- **Deadline (STOCK Act):** a PTR is due within 30 days of the official being notified of the transaction and no later than 45 days after the transaction **(unverified: exact wording; there is a late-filing fee)**. The notification date is not always on the report, so the only test the data supports is "filed more than 45 days after the transaction date". Never "illegal" or "violation": the rule states the gap.
- **Amounts are ranges**, never figures: $1,001–15,000, $15,001–50,000, $50,001–100,000, $100,001–250,000, $250,001–500,000, $500,001–1,000,000, then wider bands above $1,000,000, with a separate "over $1,000,000" for a spouse's assets **(unverified: the exact top bands)**. Store `amount_min` and `amount_max` (whole dollars; `amount_max` NULL for "over"). Sums are ranges too (sum of minima to sum of maxima); the dashboard and alerts never show a midpoint as if it were a figure.
- **Owner** per line: self, `SP` spouse, `JT` joint, `DC` dependent child **(unverified: codes per chamber)**. Stored as a code.
- **Type** per line: purchase, sale (full or partial), exchange, as written plus a normalised value.
- **Amendments:** an amended PTR is a new report with its own document id. Like 13D/A (ADR 0009), each report is stored as filed; lines of an amendment supersede the original's only once the amendment is linked to it (by member, and the original's id or date if the amendment states one), never overwriting. Unlinked amendments wait, with a reason, as in ADR 0005. **(unverified: whether House and Senate amendments name the report they amend.)**
- Append-only, with the same `reject_mutation` triggers.

#### 3.4 Identity and assets

- **Officials are keyed by Bioguide id** (for example `P000197`), the id of the Congressional Biographical Directory. The `congress-legislators` data set (United States project on GitHub, CC0 public domain) gives every member's Bioguide id, names, terms (chamber, state, district, start, end), and current committees and committee membership **(unverified: available as JSON and CSV as well as YAML; using JSON avoids a YAML parser, and `oe-edgar` already has a JSON reader)**. Only these fields are imported; its FEC and OpenSecrets ids are not (no donor data).
- **Committee membership is "current" in that data set.** History would come from its earlier versions (git history, dated by commit) **(unverified: how far back the membership files go)**. Recommendation: store every snapshot `oe` loads, with its date as `known_on`, starting at task O3, so committee history accumulates from then; older history only if the git-history route is checked and trusted.
- **Report to member:** the House index gives last name, first name and state-district; the Senate gives a name and (on the page) a state. Link to a Bioguide id by last name + state (+ district) + a term covering the filing date. One match: linked. None or several: held back with a reason (like amendment linking); never guessed.
- **Asset text to issuer:** asset descriptions are free text ("Apple Inc. - Common Stock (AAPL) [ST]" on the House, a ticker column on the Senate) **(unverified: House asset-type codes in brackets)**. Matching, in order, each with its basis stored on the line:
  1. a ticker as written, checked against the SEC ticker list (`company_tickers.json`, already read by `oe-edgar`): issuer CIK;
  2. no ticker: the company name normalised (the step-a function) against SEC company names: **candidates only**, linked only if exactly one;
  3. funds, bonds, options, crypto, private companies: no issuer, kept as text.
  No CUSIP lists, no licensed security masters (ADR 0003). The SEC ticker list is current only, so an old ticker may now belong to another company: the match records the ticker list's date, and a ticker match on a trade older than the list is marked "current ticker". FIGIs (ADR 0003 allows them) could check old tickers later; not needed for a first version.
- **Sector**, for the committee rule only: the issuer's SIC code from the SEC submissions API (public, already read by `oe-edgar`).

#### 3.5 Candidate rules (versioned, specs in `events/specs/`)

Each would get a full spec like `insider.cluster_buy.v1.md` before code. Sketches:

| Rule | Fires when | Key | `known_on` | Needs | Known weaknesses |
| --- | --- | --- | --- | --- | --- |
| **`official.trade@1`** | a PTR line of a linked member (any owner code) is a purchase or sale of an issuer linked by ticker; option `--min-amount` on `amount_min` (default $15,001) | rule, report id, line | the report's `known_on` | O1, O2, O4, O5 (or O9), O6 | issuer only when a ticker is written; ranges, not figures |
| **`official.late_report@1`** | `filed_on` − transaction date > 45 days, for a linked member | rule, report id, line | the report's `known_on` | O1, O2, O4, O5, O6 (member link only, no issuer) | cannot see the 30-day notification clock; filing date may differ from posting date; a typed transaction date can be wrong |
| **`official.committee_overlap@1`** | `official.trade@1` and, on the transaction date, the member sat on a committee whose jurisdiction covers the issuer's SIC code, per a versioned mapping table in the spec | rule, report id, line, committee | the later of the report's `known_on` and the committee snapshot's | everything above, plus committee snapshots from O3 and the SIC mapping | the mapping is an interpretation (published in the spec, changed only by a new version); no committee history before the first snapshot; subcommittees |
| `official.cluster_trade@1` (maybe) | three or more members trade the same issuer the same way within 30 days, like the insider cluster rule | rule, issuer, window start | latest contributing report | `official.trade@1` | many members hold the same large companies; needs a routine-trade filter like `insider.cluster_buy@1` |

Recommendation: `official.trade@1` and `official.late_report@1` first (facts the reports state); `official.committee_overlap@1` last, because it is the one that asserts a link the filings do not make.

#### 3.6 Tasks, in order

New crate **`oe-officials`**: std-only parsers (ADR 0001), like `oe-form144`. Network code (downloads) in `oe-cli` behind `net`, through a rate-limited client with its own limit (1 request a second; the SEC limiter is for the SEC) and the same User-Agent. Database code in `oe-store` (`officials.rs`), as for the other forms. Migration `0007_officials` (0006 is step a).

| # | Task | Network | Size (days) | Done when |
| --- | --- | --- | --- | --- |
| **O0** | Maintainer decisions, no code: legal advice on scope if wanted; members only or candidates too; whether officials come before Phase 2; Senate terms decision. Check every **(unverified)** item above by hand in a browser and correct this ADR | maintainer's browser only | 1 | this ADR updated; open questions 3–5 answered |
| **O1** | `oe-officials`: House index parser (XML), PTR line model, amount-range parser, owner and type codes, asset-text splitter (name, ticker, type code). Synthetic fixtures only | no | 3 | tests on invented index files and lines, every range band and code |
| **O2** | Migration `0007_officials`: `official` (Bioguide id, names), `official_term` (chamber, state, district, start, end), `committee_snapshot` (taken_at, committee id and name, member Bioguide id, role); `official_report` (source `house`/`senate`, document id, filing type, name and state-district as filed, `filed_on`, `first_seen_at`, `known_basis`, `source_url`, `raw_sha256`, `scanned`); `official_report_link` (report → Bioguide id, or held back with reason); `official_transaction` (report, line, owner code, asset text, ticker as written, asset type, type, transaction date, `amount_min`, `amount_max`, comment); `official_asset_match` (line → issuer CIK, basis, ticker list date). All append-only; no address or CUSIP column (extend the ADR 0009 test) | no | 2 | database tests pass; a repeat load writes nothing |
| **O3** | `oe officials-legislators [file]`: load members, terms and committee membership from the `congress-legislators` JSON (a file the user downloaded, or fetched with `net`); each committee load is a new snapshot | optional (GitHub, not the SEC) | 1–2 | every current member and term loaded; a second snapshot of the same day writes nothing |
| **O4** | `oe house-index <year> [--to <year>]` (download the yearly zip with the `oe-bulk` ZIP reader, load the index) and `oe house-ptr <year>` (download each PTR PDF into `data/officials/house/<year>/` with a `.meta.txt`, like the SEC downloads); `first_seen_at` recorded; `OE_OFFICIALS_ACK` required | yes | 2 | a year's PTRs listed with links; count of text-layer vs scanned measured |
| **O5** | Read text-layer House PTRs. First try an own small reader limited to the House's generated PDFs (their streams are Flate-compressed; `miniz_oxide` is already in the build, ADR 0008), measured on real PDFs in `data/`. If that fails, a dependency ADR for a PDF library. Scanned PDFs: `scanned = true`, no lines | no (reads `data/`) | 5–10 | X of Y text-layer PTRs of a year parse, with every line's date, owner, asset, type and range; failures listed |
| **O6** | `oe officials-link`: reports → Bioguide ids, lines → issuers by ticker (and name candidates), SIC codes for linked issuers | SEC only for tickers and SIC, through the SEC limiter | 2–3 | link rates per year measured; every held-back report has a reason |
| **O7** | Rules `official.trade@1` and `official.late_report@1` with specs; alert keys in `oe-alerts`; `oe official-events` | no | 2–3 | events on a real year in the dev database; specs list the weaknesses above |
| **O8** | Officials in the lookup: candidates in the people index (Bioguide id, chamber, state, district, term), each line with its report link, filing date, `known_basis`, range and owner code; shown in `oe lookup` and the extension | no | 1–2 | a member's name highlighted on a news page shows their PTR lines with links |
| **O9** | Senate, **only after O0's Senate decision**: `oe senate-ptr` downloads and parses e-filed HTML PTRs; paper ones listed, not read | yes | 4–5 | one year of e-filed Senate PTRs loaded and checked by hand on 20 reports |
| **O10** | `official.committee_overlap@1`: SIC-to-committee mapping in the spec, rule on committee snapshots | no | 3–4 | spec reviewed by the maintainer before code; events only where a snapshot covers the trade date |
| | OGE 278-T | | not planned | |

Total: about 25 to 35 working days, of which O1, O2, O5, O7, O8 and O10 need no network. O0 to O8 do not need Phase 2 (only exact ticker matches are linked); fuzzy asset matching waits for Phase 2's entity resolution.

**When.** By the master plan, officials are an add-on (Phase 5). Since the maintainer wants to move faster: O0 can happen any time; O1 to O8 after the extension works for SEC people (step c); O9 after the Senate decision; O10 after O7 has run on real data for a while. Start O3's committee snapshots as early as possible, because that history cannot be filled in later (unless the git-history route works).

### 4. Phased plan

Sizes are rough, in working days at this project's pace, and assume Gate 1 is out first.

| Step | What | Size | Done when |
| --- | --- | --- | --- |
| **a. People index** | Migration `0006` with two append-only tables: owner name, flags and officer title per `filing_owner` row; issuer name and ticker per ownership filing. `db-load` fills them for new filings and backfills existing ones (rereading `data/bulk/` zips and the XML folders; about the 31 minutes of the first load). Then a derived `people` table and token table built by `oe people-index`, with the inclusion rules above | 3–4 | counts of candidates per source; namesake rate measured (share of normalised names with more than one CIK); a test that no address or CUSIP column is reachable |
| **b. Lookup endpoint** | `oe serve` with the security rules above; `oe lookup <name>` prints the same answer in the terminal | 2–3 | answers under 100 ms for a full name on the dev database; refuses a wrong `Host`, a missing token and any address other than 127.0.0.1; database tests |
| **c. Extension MVP** | `extension/`: context menu, side panel, options (port, token); SEC people only | 2–3 | checked in Chrome and Edge on real pages (news articles, a proxy statement, a Form 4 on sec.gov): candidates shown, every line with a receipt and date, no console errors, no request other than to 127.0.0.1 |
| **d. Officials module** | tasks O0 to O10 in section 3.6: House index and PTRs, Bioguide ids, ticker matching, `official.trade@1` and `official.late_report@1`, officials in the lookup; Senate only after the maintainer's decision on the eFD page; committee overlap last; OGE not planned | 25–35 | per task in 3.6; nothing published, no real report committed |
| later | static index (option B) after ADR 0003; overlay next to the selection; Phase 2 investor ids grouping candidates; issuer-side lookup (highlight a company, see its insiders) | | |

## Consequences

- The extension stays a thin view: every fact it shows comes from the ledger with its receipt, and the same rules hold as in alerts and the dashboard.
- Only people running the ledger can use the MVP. That is the maintainer today; broader use waits for the data licence decision.
- Storing owner names and roles also helps elsewhere: alerts and the dashboard can name insiders from the database instead of rereading files.
- A namesake can still be shown next to the right person. The candidate list, with CIK, role and company on each line, is how the user tells them apart; the tool does not decide for them until Phase 2 has evidence.
- Officials data can never be part of a published data release. If the project's data is ever offered commercially, the officials module stays a local-only download.

## Open questions for the maintainer

1. Accept A-then-B (local endpoint first, static index after ADR 0003)?
2. The Form 144 and 13D/G inclusion rules above: too strict, or not strict enough?
3. Officials: start O1 to O8 after step c (before Phase 2), or wait for Phase 5 as planned?
4. Senate eFD: after reading its page, may a program fetch from it?
5. Officials: members only, or candidates too? And is legal advice wanted before officials alerts go anywhere but the maintainer's own channels?
