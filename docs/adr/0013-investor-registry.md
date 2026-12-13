# ADR 0013: The investor registry

Status: accepted (2026-12-02), built in slices P4 to P9 (addenda 1 to 8) and summarised in addendum 9 (plan P10). Plan: `docs/plans/phase-2-investor-registry.md`. How to correct the registry: `docs/corrections-guide.md`.

## Decision

One investor id over the name index's candidates (`people_candidate`), built only from evidence, with every link
explained. All derived: `oe registry-build` empties and fills the tables in one transaction (migration
`0018_registry`; the plan called it `0013`, the number was taken). Run `oe people-index` first.

- **Id** = `inv:` + the anchor identity (`inv:cik:1067983`, `inv:bioguide:P000197`, `inv:holder:<name tokens>`), so a
  rebuild never changes an id. A person's or company's SEC number is the anchor because the SEC states it.
- **Rules** (versioned in the link row): `registry.same_cik@1` (tier A: one SEC number is one investor across
  Forms 3/4/5, 13D/G, 13F, contests), `registry.bioguide@1` (A), `registry.holder_name@1` (tier B: a 13D/G
  reporting person that is not an individual and gave no number joins the one investor whose filed names equal its
  name tokens; two or more: not joined, one `review_item`), `registry.correction@1` (tier R), and tier S for an
  identity that stands alone. Never linked by rule: individuals in a 13D/G group, similar names, relatives, text in
  footnotes. The aliases come from the filed names and the SEC's former names (`registry.sec_former_name@1`).
- **Kind** (person or organisation) with the signal that decided it (`kind_by`): official, 13F manager, 13D/G
  person type, entity words in the name, contest filer, else insider default.
- **Corrections** are a reviewed file, `registry/corrections.tsv` (`link` / `split`, two identities, a proof that is
  an accession number or an https://www.sec.gov/, https://disclosures-clerk.house.gov/ or
  https://bioguide.congress.gov/ address, reviewer, `YYYY-MM-DD` date, note); a line without a proof fails the
  build and `cargo test --workspace`. A `link` keeps the older investor's id and records a redirect (`investor_redirect`), so old ids still
  resolve; a `split` stops a name join. Corrections naming an identity the registry lacks are reported, not applied.
- Surfaces: `oe investor <id|key>`, `GET /v1/investor?id=`. No address, CUSIP or birth data in any table (database
  test).

## Measured (2026-12-02, full history)

204,004 investors from 209,497 identities in 17 s: 184,281 same-CIK, 12,770 Bioguide, 5,493 name joins at tier B,
6,953 standing alone; 222,015 aliases (1,546 SEC former names); 1 item for review; kinds: 148,478 insiders default
to person (a trust filing as an insider may still be an organisation), 17,429 organisations by name words.

## Addendum 1 (2026-12-02): relationships (plan P5, first part)

Migration `0019_relationships`, table `investor_relationship` (derived, rebuilt by `oe registry-build` after the
investors; pairs stored once, `from_investor < to_investor` in byte order, tier B = stated in a filing, the
latest filing as proof, filing count, first and last day). A relationship is never identity: the two stay two
investors. Rules: `registry.joint_filer@1` (owners of one Form 3/4/5; filings with more than 12 owners left out),
`registry.group_member@1` (13D/G persons that tick box a, "member of a group"; box b disclaims a group and is not
read as one), `registry.co_reporter@1` (persons of one 13D/G; more than 30 persons left out). A 13D/G person is
resolved by its SEC number or by its name tokens; individuals without a number are not in the name index and stay
unresolved. Shown in `oe investor` and `GET /v1/investor` (up to 100, most filings first).

Measured: 126,156 relationships (70,353 joint filer, 6,593 group member, 49,210 co-reporter), 62 filings left out
for size, 19,524 13D/G persons without an identity. Berkshire Hathaway: Warren Buffett (190 joint filings), National
Indemnity, GEICO, and its insurance and pension-trust subsidiaries as co-reporters.

## Addendum 2 (2026-12-02): 13F fund families

`oe f13-families` reads the two other-manager tables of every kept 13F data-set zip (`OTHERMANAGER` = cover page,
`OTHERMANAGER2` = summary page; name and SEC number only; `oe_bulk::f13::read_other_managers`) into the
append-only `f13_other_manager` (migration `0020_f13_other_manager`; rows of filings not loaded are skipped; safe to
repeat). Relationship kind `reports_for`, tier B, with a direction (`investor_relationship.parent`: the investor
whose 13F reports contain the other's holdings): `registry.f13_included_manager@1` (the summary page lists the
other managers whose holdings the filing includes: the filer is the parent) and `registry.f13_notice@1` (the
cover page lists the managers that report this filer's holdings, on a 13F notice or combination report: the
listed manager is the parent). A manager named by SEC number that the name index does not know becomes an
investor too (`kind_by` `13f_named_manager`, tier A same-number link), since the family is the point; managers
named without a number stay unlinked (matching them by name is a tier-C suggestion, not done). Direction shows in
`oe investor` ("13F: reports for ..." / "reported by ...") and `GET /v1/investor` (`other_is_parent`).

Measured (23 data sets, 2020 Q1 to 2024): 168,109 other-manager rows (68,204 filings), 104,342 with a number;
9,465 fund-family pairs; 823 new investors; 63,615 rows without a number (5,217 names) unlinked. JPMorgan Chase
reports for its asset-management, securities and trust subsidiaries in 29 filings.

## Addendum 3 (2026-12-02): Form 144 sellers and Item 408 people

`oe_store::mentions` (run inside `oe registry-build`, before the registry is written) ties the name a filing gives
next to a company to the insider the SEC already knows. Identities `f144:<company CIK>:<name tokens>` and
`i408:<company CIK>:<name tokens>`, links tier B with the filing as proof: `registry.f144_filer_cik@1` (the Form 144's
filer number is a Form 3/4/5 owner of the same company: the SEC states the number, spelling does not matter),
`registry.f144_insider@1` and `registry.i408_insider@1` (the name tokens equal those of exactly one Form 3/4/5 owner of the
same company). Two filer numbers or two owners with the name: a `review_item`, no link. Names of more than 8 words
(a title, a sentence) are not names. Nothing is matched across companies or by similar spelling.

Measured (2026-12-02): of 33,389 distinct Form 144 seller names per company, 27,527 tie to an insider by the filer's
number and 9 more by name (the number settles nearly all); of the Item 408 people, 4,751 tie by name; 43 + 3
for review, 6,152 not matched (people who never filed a Form 3/4/5 for that company, and trusts). A spot check of 14
links read right. The identities make "Form 144 notices and plan adoptions on the insider's profile" possible; the
pages do not show them yet.

Shown (2026-12-02): `oe_store::investor_notices` finds an investor's Form 144 notices and Item 408 plans through
the `f144:` / `i408:` identities (newest first, 50 of each), `GET /v1/investor/notices?id=`, and the profile page's
"Planned sales (Form 144)" and "Trading plans named in reports (Item 408)" sections (`web/src/InvestorNotices.tsx`),
each line with the SEC filing as proof and a note that the match is by the filer's number or an exact name at the
same company. A tagged termination date after the report was filed is shown as the plan's planned end ("set the plan
to end on"), not as an ending. Amounts are as filed (one 2023 plan states 576,047,000 securities: shown as filed).

Still open in P5: tier-B links of Form 144 sellers and Item 408 plan
holders to insiders (`registry.f144_insider@1`, `registry.i408_insider@1`).

## Addendum 4 (2026-12-02): the review page (plan P6, first part) and fixes found in review

**Questions, not guesses.** Everything the rules would not decide on their own is a `review_item`, now with the filing
that shows the name (`evidence_accession`, migration `0021_review_evidence`): a 13D/G name without an SEC number that
fits several investors, a Form 144 seller or an Item 408 person whose name fits several Form 3/4/5 owners of the company,
and Form 144 notices under one name with two different owner filer numbers. Before this change the first kind never
reached the queue (the name index had already kept those names apart and the registry skipped them): 1 item became
571 on the real data (528 13D/G names, 40 filer-number conflicts, 3 Item 408 names).

**Decisions stay lines in the repository.** The page (`#/review`, `GET /v1/review`, read only) shows each question with
its candidates (name, kind, filings, years, a link to the profile) and the filing. The reviewer picks "This is the one"
(`link`) or "Not this one" (`split`); the page writes the exact line for `registry/corrections.tsv` to copy (proof
prefilled with the filing, reviewer remembered in the browser, a line without a proof is never offered). The server
never writes the file: a web request that edits a repository file is a larger risk than one copy and paste, and the
diff of the file is the review. The next build applies the line and the question disappears: a `link` closes it, a
`split` removes one candidate (one left is still shown until it is accepted or ruled out; none left closes it).

**What a correction can do now.**
* `link` of a notice or report identity (`f144:...`, `i408:...`) to an insider (`cik:N`) attaches it as
  `registry.correction@1`, tier R, with the proof (it does not merge investors).
* `split` works in either order, also for the Form 144 / Item 408 rules, and for a 13D/G name that the name index would
  join to a CIK by name: `oe people-index` reads the corrections file too (`--corrections`), so a split also keeps the
  name apart in `oe lookup`. Run `oe people-index` and then `oe registry-build` after a split of a 13D/G name.

**Fixes from the code review of the same day.** Company ownership over time stops at the newest complete quarter (a
quarter still being filed made every manager that had not reported look like a seller); `registry-build` empties
`investor_relationship` in the same transaction as the registry (a failed relationship build leaves none rather than
ids that no longer exist); `TRUSTEE` no longer makes a name an organisation; the notices of a merged investor id
resolve; `update.ps1` no longer cuts `registry-build` short with `Select-Object -First 1`; numbers in the new JSON are
finite or `null`.

Still open for P6: tier-C suggestions beyond exact names (middle initials: 6,152 Form 144 / Item 408 names found
nobody), a decision history on the page, House members linked to officers.

## Addendum 5 (2026-12-03): Tier-C suggestions and decision history (plan P6 finished)

* **Near-name Form 144 / Item 408 suggestions (`registry.f144_near_name@1`, `registry.i408_near_name@1`, tier C —
  review only, never auto-linked).** When a Form 144 seller or Item 408 plan holder at a company has no reviewed
  `link`, no owner filer-CIK match, and no exact-token match (including ambiguous ones, so no duplicate queue items
  are emitted), `oe_store::mentions::near_name_match` checks that company's Form 3/4/5 owners:
  * requires at least two core words (length >= 2) and rejects any name containing an organisation word
    (`ENTITY_WORDS`);
  * rejects conflicting generational suffixes (`JR` vs `SR`, `II` vs `III`, etc. — father and son at the same
    company); a suffix on one side only is allowed;
  * matches either (a) the same number of core words with non-conflicting initials (unordered set; one is a subset of
    the other) and at most one core word differing via `oe_core::text::name_alternatives` (nicknames), or (b) one
    side having one extra core word whose first letter matches an initial on the other side ("John A Smith" vs "John
    Andrew Smith") with non-conflicting remaining initials;
  * double surnames ("Smith-Jones" vs "Smith") have an unmatched extra word with no initial and are intentionally not
    suggested; candidate lists are capped at 5 per item.
* **Members of Congress and insiders (`registry.official_insider@1`, tier C — review only).** `suggest_official_insiders`
  matches each unlinked `bioguide:` official's clean names (`official_full`, `first + last`, `nickname + last`) by
  exact `name_key` against person Form 3/4/5 insiders whose filing span overlaps within 10 years of the official's
  congressional service (or when the official has House PTR reports). Generational suffix conflicts are skipped;
  candidates are capped at 5 per official, carry each insider's top Form 3/4/5 roles and companies (`detail`), and
  prefill `evidence_accession` with the top candidate's latest Form 3/4/5 filing. Known limit: exact `name_key` only,
  so insiders filed with an extra middle initial ("ROE JANE A" vs "Jane Roe") are not yet suggested.
* **Proofs and decision history (migration `0022_review_history`).** `parse_correction_lines` validates `YYYY-MM-DD`
  dates, joins extra tabs in the note, and accepts `https://disclosures-clerk.house.gov/` and
  `https://bioguide.congress.gov/` alongside SEC accession numbers and `https://www.sec.gov/` addresses (matching the
  web app's `safeUrl`). `oe registry-build` writes every parsed line into the derived `registry_correction` table with
  its exact `applied` status and `outcome` (`applied`, `identity not in registry`, `not linked`, or `still joined`).
  `GET /v1/review` returns `history` (newest 200) and `history_total`, and `#/review` renders a **Past decisions**
  section while `oe serve` stays read-only.

## Addendum 6 (2026-12-03): App, API and extension grouped by investor (plan P7)

* **Investor-grouped lookup (`oe_store::people`).** `lookup` groups matched candidates by `investor_id` before
  ranking, counting (`Lookup::Many.total`) and truncating (also in `Lookup::Related`), keeping each card's `key` set
  to a searchable matched key, using `investor.filings` so merged identities never double-count, and falling back
  unchanged when the registry is empty or stale. On the final page, `hydrate_investors` loads all searchable
  identities (`cik:`, `bioguide:`, `holder:`, capped at 50 with `linked_total`), unions their `kinds`, and computes
  exact relationship counts and any primary 13F parent name (`RelationshipSummary`) in one grouped query. `fill()`
  queries across every linked identity (no early return on `bioguide:`), deduplicates joint trades and contests, and
  picks the newest/largest 13F manager summary without summing across CIKs or family members.
* **Direct profile endpoint (`GET /v1/investor/card?id=`).** Shares `oe_store::resolve_investor` with `investor_view`
  (following `investor_redirect` and working for `13f_named_manager` investors not in `people_candidate`, with
  `people_candidate` fallback if the registry is empty). `investor_view` resolves SEC receipt URLs (`evidence_url`)
  for both links and relationships by looking up `filer_cik` in both `filing` and `f13_filing`.
* **Web app and extension.** `Lookup.tsx` resolves `#/lookup?id=<investor_id>` (and legacy `?key=`) directly via
  `/v1/investor/card` + `/v1/investor`, shows redirect banners, passes `investorKey` to `InvestorNotices`, and mounts
  `InvestorPanel.tsx` (former SEC names, grouped relationships — 13F fund families split into Reported by / Reports
  for, 13D/G groups, joint filers, co-reporters — and a **"Why these are linked"** panel showing tier, rule and
  evidence links). `Search.tsx` and the browser extension (`extension/`) link directly by `investor_id` and show the
  linked-identity and relationship summary from the lookup response with no extra per-row requests.

## Addendum 7 (2026-12-03): Quality tooling, gold sample and build-drift guard (plan P8)

* **Gold sample format (`registry/gold.tsv`) and repo tests.** Tab-separated `identity_a`, `identity_b`, `verdict`
  (`same`, `different`, `unsure`), `rule_hint`, optional `proof` (validated by `valid_proof`), and `note` (identity
  keys may contain names as in `registry/corrections.tsv`; keep `note` free of addresses, CUSIPs or personal details).
  `cargo test --workspace` validates both `registry/corrections.tsv` and `registry/gold.tsv` on every run.
* **Deterministic stratified sampling (`oe registry-sample`).** Draws up to `--per-rule` pairs (default 30) per
  tier-B automatic rule, per open tier-C review rule, and among unlinked same-name person `cik:` pairs (group size
  2..=20, one deterministic pair per group via `md5`, excluding entity words and pairs already in `gold.tsv` or
  `corrections.tsv`) into a local worksheet under `data/review/` (git-ignored).
* **Scoring (`oe registry-score [--strict]`).** Resolves each gold pair against `identity`, `investor_link`,
  `review_item` (both directions), and ledger presence (unmatched mentions count as `Unlinked`, not `Missing`),
  attributing links on the non-anchor side (tier rank `R > B > A > S`, or weaker side when neither is the anchor).
  Reports precision per rule & tier, flags any wrong tier-A/B link (Gate 2 target: 0; `--strict` exits non-zero),
  tier-C acceptance rate per rule, recall (`auto`, `linked`, `linked + tier C`), and circular pairs already listed in
  `corrections.tsv`.
* **Build-drift guard (`oe registry-build [--allow-jump]`).** Before `TRUNCATE`, `build_registry_checked` compares
  every tier-A/B rule count against the latest committed `registry_build.summary` of the same `VERSION`. If any rule
  exceeds `max(prev, 20) * 3` (catching small rules exploding) or — when `prev >= 20` — drops below `prev / 3`
  (including disappearing to 0), it aborts with `StoreError::Drift` so the previous registry stays intact; tiers R/S
  and tier-C review counts are not guarded. Pass `--allow-jump` when a large data load or rule-version bump is
  expected. `scripts/update.ps1` checks the exit code without passing `--allow-jump`, advances `last-day.txt` when
  downloads succeeded, and exits non-zero if `registry-build` failed.

## Addendum 8 (2026-12-03): Fund-position events and watchlists by investor (plan P9)

* **Three versioned 13F event rules (`crates/oe-events/src/fund_position.rs`, specs in `events/specs/fund.*.v1.md`):**
  `fund.new_position@1`, `fund.exit@1`, and `fund.big_change@1` compare consecutive calendar quarters per
  `(filer_cik, issuer_cik)` summed over long common shares (`put_call IS NULL`, `share_type = 'SH'`, excluding
  positions marked `shares_suspect` in either quarter), only for managers who filed a `13F HOLDINGS REPORT` or
  `13F COMBINATION REPORT` (not `13F NOTICE`) in both quarters.
* **Materiality and false-event guards:** requires `$25M+` (`amount_usd`, using quarter-end `price_after` for adds
  and cuts) and either `>= 1.0%` of the manager's 13F equity portfolio (after for new/add, before for exit/cut),
  `$250M+`, or `>= 2.0%` of shares outstanding on single-class issuers. Suppresses delistings/acquisitions
  (`holders_after == 0`), newly listed/linked companies (`holders_before == 0`), company-wide churn (`>= 30%` of
  holders entering or exiting), filer restructurings (included `other_managers` changed, or total value/position
  count moved `> 50%`), stock splits/reverse splits (market-median share ratio across common holders), and
  multi-class conversions (split-adjusted market price ratio check). Exits read "no longer reports" to stay honest
  about SEC confidential treatment.
* **Point-in-time `known_on` and receipts:** `known_on` is the latest `filed_on` across the current base report and
  all position rows used from either quarter; receipts cite the manager's CIK folder and include any `NEW HOLDINGS`
  amendment accessions that carry the position.
* **Watchlists by investor and event feed (`migration 0023_event_feed_investors`):** `Watchlist` adds `investor <id>`
  (matching enriched `Alert.people[].investor_id` across all 9 rules, with canonical redirect resolution under `--db`
  and `inv:cik:` fallback offline) and rule-family matching (`rule fund.new_position`). Quarterly 13F alerts anchor
  freshness to `f13_data_set.loaded_at` for filings within 150 days so newly loaded quarters alert once without
  flooding backfills (explicit `--today`/`--max-age` replays use `known_on`). `event_feed.investor_ids TEXT[]` (GIN)
  powers `GET /v1/events?investor=<id>`, `oe fund-events` lists fund-position events directly, and `scripts/update.ps1`
  rebuilds `event_feed` after `bulk-13f` and `registry-build` (a standalone `oe registry-build` that splits an investor
  needs a subsequent `oe events-build` to refresh `event_feed.investor_ids`).

## Addendum 9 (2026-12-04): Docs and the corrections guide (plan P10)

* **What the registry is, in one place.** Every name in the filings is an *identity* (`cik:`, `bioguide:`, `holder:`,
  `f144:`, `i408:`); every identity belongs to one investor id (`inv:` + its anchor); every link has a rule id, a tier
  (A stated by the SEC, B stated by a filing, R reviewed by a person, S standing alone; tier C suggestions exist only
  as review items) and a proof. Relationships (joint filers, 13D/G groups, fund families, co-reporters) are a separate
  table and never identity. Everything is derived: `oe people-index`, then `oe registry-build`, then `oe events-build`.
* **Corrections guide.** `docs/corrections-guide.md` explains the identity keys, `link` and `split`, which proofs are
  accepted, what counts as evidence, the workflow, how to read the outcome of a line (`applied`, `identity not in
  registry`, `not linked`, `still joined`), how to undo one, and how the gold sample checks the whole registry.
  `CONTRIBUTING.md` points to it and `docs/how-to-run.md` lists the accepted proofs.
* **Decision on wrong links.** A wrong automatic link (tier A or B) is fixed twice: a `split` line for the case, and,
  if the rule is at fault, a new rule version (`registry.holder_name@2`); never a silent change.

## Addendum 10 (2026-12-04): Wrong links found by the gold sample, and the @2 rules

A first full gold sample (281 pairs, checked by the AI assistant against the filings and public records, not yet by the
maintainer) found five wrong automatic links:

* Lightyear Fund III GP, L.P. (13D/G) joined to Lightyear Fund II GP, L.P.; MSD Aqua Partners L.P. joined to the LLC.
  Cause: the name key dropped fund numbers (II, III, IV) and legal forms, so two entities of one family had one key.
* A family trust, a corporation "c/o" the insider, and Mark J. Weikel, LP: Form 144 sellers joined to the insider
  because the notice was filed under the insider's SEC number. Cause: `registry.f144_filer_cik@1` did not look at the
  seller's name.

Decisions:

* **Identity key for organisations.** `oe_core::text::identity_tokens` keeps fund numbers and the legal form for
  organisation names (`is_organisation_name`), with LIMITED→LTD, CORPORATION→CORP, INCORPORATED→INC, COMPANY→CO and
  THE dropped; people keep `name_tokens`. Used by the registry name key, the people index holder keys and the holder
  view.
* **The seller must be the filer.** `mentions::seller_is_filer`: never for a "C/O" seller; person vs organisation must
  agree; organisations only on an equal key; people on an equal key, a near-name match, at most one extra word, or the
  same surname (3+ letters) with the other words sharing a two-letter prefix or a nickname. A filer number whose owner
  names do not fit becomes a review item (`registry.f144_filer_cik@2`) instead of a link.
* New rule versions, since the results change: `registry.f144_filer_cik@2`, `registry.f144_insider@2`,
  `registry.holder_name@2`, `registry.i408_insider@2` (the first build after them needs `--allow-jump`).

Measured on the real database: Form 144 links by filer number 27,655 → 26,142; 13D/G name links 5,516 → 6,426
(names that shared a key now have one each); 13D/G names sent for review 529 → 56; Form 144 review items 1,558.

Gold sample after the fix: 0 wrong automatic links. Because the rules were fixed on that same sample, a second
sample the fixes never saw was drawn (`oe registry-sample --seed holdout-2026-12-04`, 90 tier-B links, 30 per rule)
and checked by hand: 90 right, 0 wrong (one "Jeff" vs "Jeffrey", 14 fund names with numbers and legal forms checked
against the filing's own list). Both are in `registry/gold.tsv` (371 pairs): tier B 216/216 right; recall 80.6%
automatic, 98.9% with tier-C suggestions. Gate 2 still needs the maintainer's own spot-check of these verdicts.

## Not in this slice

Gate 2 itself: the maintainer's hand-checked verdicts in `registry/gold.tsv` (`oe registry-score --strict` must show
no wrong automatic link), registry use in the studies (links only from their own `known_on`), company-page 13F
fund-family rollup without double counting (Phase 3), older 13F quarters (P3) and the rest of P1 (renamed companies
from the submissions names).
