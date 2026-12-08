# Roadmap

The full plan lives in the "Ownership Event Intelligence Engine — Master Plan" doc. This file tracks what is done in the repository.

## Phase 1: insider and activist alerts (Dec 2026 – Feb 2027)

- [x] Cargo workspace, core types, CI
- [x] Form 3/4/5 parser with synthetic edge-case fixtures
- [x] Point-in-time ledger model + PostgreSQL schema draft
- [x] `insider.cluster_buy@1` rule with spec and tests
- [x] Rate-limited EDGAR client with User-Agent checks
- [x] SEC submissions API client; `recent-form4` downloads a company's latest Form 4s with acceptance dates as `known_on`
- [x] First 20 real Form 4 fixtures (24 filings: joint filers, Forms 3 and 5, gifts, tax withholding, amendments; manifest-checked test)
- [x] Follow `filings.files` for history older than the recent list; `known_on` is now the US Eastern date (the SEC timestamp is UTC)
- [x] EDGAR daily index and live feed follower across all companies (`oe daily-form4`, `oe follow`; saves files only, no database yet; alert latency not measured)
- [ ] Bulk backfill of Forms 3/4/5 since 2015 into PostgreSQL
  - [x] Loader: `oe db-migrate`, `oe db-load`, `oe db-status` (crate `oe-store`); `--dry-run` checked on 325 real filings
  - [x] Run the loader and the database tests against a real PostgreSQL server (PostgreSQL 16 in Docker, `docker/compose.yaml`; 6 of 6 tests pass; 332 real filings and 871 rows loaded and cross-checked with `psql`)
  - [x] Download the history: from the SEC's quarterly Insider Transactions Data Sets instead of 2.2 million single downloads (`oe-bulk`, `oe bulk-insider`, migration `0003_bulk`, ADR 0008). Checked on 200 random 2026 Q3 filings against their XML: 197 identical, 3 with joint owners in another order; numbers to two decimals; filing date = Eastern acceptance date in all. Loaded 2015 Q1 to 2026 Q3 into the dev database in 31 minutes: 2.4 million filings, 4.94 million transaction rows.
  - [x] Keep it current: the gap after the last quarterly data set filled from the daily index (`daily-form4 --to`, 6 parallel downloads within the SEC limit), and `oe follow --db` loads new Forms 3/4/5 as they arrive. The database now runs from 2015-01-02 to 2026-11-20.
  - [x] Use the history: `oe dashboard --db` (insider buying and selling over the whole ledger) and `oe alerts --db` / `oe follow --alert --db` (the cluster-buy routine-trader filter sees earlier years).
  - [x] Link amendments (3/A, 4/A, 5/A) to the report they amend and load the rows of restatements; store co-owners of joint filings (migration `0002_amendments`, ADR 0005; checked on 36 real amendments: 30 loaded, 4 held back as supplements, 2 with no matching report; 11 of 11 database tests pass). Supplements (amendments that report only the omitted rows) stay out of the ledger.
- [x] Form 144 parser and `insider.planned_sale@1` (`oe-form144`, `oe daily-form144`, `oe planned-sales`; run on 274 real filings; the insider test misses 28% of large notices, see the spec; not in the database yet)
- [x] Item 408 extraction from 10-Q/10-K Inline XBRL and `insider.plan_terminated@1` (`oe-item408`, `oe daily-periodic`, `oe plan-terminations`; one full day crawled: 647 reports, 25 events; 10 real fixtures; only one day and one 10-K checked; not in the database yet)
- [x] Schedule 13D/13G parser; `activist.new_13d@1`, `activist.passive_to_active@1` (`oe-sched13`, `oe daily-13dg`, `oe activist-events`; 382 real filings parse; 31 new_13d and 3 passive_to_active events in the sample; 14 real fixtures; the passive-to-active rule trusts the filer's own flag and does not look up earlier 13Gs; not in the database yet)
- [x] Proxy contest filings; `activist.proxy_contest@1` (`oe daily-proxy`, `oe proxy-contests`; reads the SGML header, not the documents; 70 real filings, 26 contests; one event per company per batch, so it repeats across days until the history is in the database)
- [x] Form 144, Schedule 13D/G, contested-proxy and Item 408 filings in the ledger (migration `0005_other_forms`, ADR 0009); `db-load` and `follow --db` take every kind. History downloaded and loaded (2026-11-23): 130,904 Form 144s since 2023, 63,714 13D/Gs since 2024-12-23, 10,108 contest filings since 2015, 4,409 trading arrangements from 75,516 10-Qs/10-Ks checked since 2023-10; about 20 hours of downloading at 8 requests a second.
- [x] `activist.passive_to_active@2`: also an earlier 13G from the same holder in the ledger (`--db`); 302 events instead of 237 over the 13D/G history, every `@1` event kept
- [x] `activist.proxy_contest@2`: one event per contest (a company's run of contest filings with no gap over 90 days), with its start, from the ledger (`--db`); replayed daily since 2015, `@1` gave 1,398 alerts for 1,135 contests and missed 131
- [x] `insider.planned_sale@2`: each sale says whether it is the seller's first Form 144 for the company in a year or routine (6+ months of notices), from the ledger (`--db`); notices with impossible amounts (12 typos) are left out
- [x] `insider.plan_terminated@2`: the plan's adoption (tagged in the report, or an earlier report in the ledger) and length; flags plans ended within the 90-day cooling-off (102 of 1,886 terminations since late 2023)
- [x] Keep 10-Q/10-Ks that disclose only adoptions too, as small excerpts (ADR 0009): saved reports 3.4 GB to 17 MB; on 2026-11-05, 104 adoption-only reports against 18 with terminations
- [ ] Recheck the 10-Q/10-K history for adoption-only reports (`--recheck-none`, about 57,000 reports, 7 to 8 hours), locally or with the GitHub workflow `recheck-periodic.yml` (ready; checked end to end on this machine for one day: 406 reports, 73 kept, 167 s, imported with `scripts/import-periodic-recheck.ps1`)
- [ ] Alerts: email, webhook, Discord; watchlists by ticker and insider
  - [x] `oe alerts` and `oe follow --alert` (crate `oe-alerts`, ADR 0006): every rule's events become alerts with receipts, filtered by watchlist (ticker, issuer, insider, name, rule) and age, delivered once per destination to Discord and JSON webhooks, logged in `data/alerts/sent.tsv`. Checked on real data: 51 alerts delivered to a local stand-in for Discord and a webhook, a second run sent none; one live cluster buy alerted from the feed (alert pass 44 ms). Not yet tried against a real Discord channel.
  - [x] Feed delay measured once (2026-11-20, 10:21–10:28 am Eastern, 4 filings): 34 to 66 s from acceptance, with 30 s polling.
  - [x] Live feeds for Form 144, 13D/G and proxy filings: `oe follow` polls all four kinds by default (`--forms` to pick). Run live for 9 minutes: 50 Form 4s, 50 Form 144s, 26 13D/Gs and 6 proxy headers saved, 31 alerts; a new Form 4 and a new Form 144 arrived 86 s and 62 s after acceptance. 10-Q/10-K plan terminations still come from the next-day index.
  - [ ] Email
- [x] Dashboard (`oe dashboard`, ADR 0007): one offline HTML page from the downloaded folders, with headline numbers, events over time, insider buying vs selling, top companies, largest planned sales and trades, and a searchable event list with SEC receipt links. Checked in a browser on 143 real events and 500 trades.
- [x] Clean-up (2026-11-19): shared helpers for flags, numbers, dates, entities, tags, sidecars and CLI arguments (one copy each); `insider.cluster_buy@1` routine filter indexed (96,000 trades: 8.98 s to 17 ms); outputs on all real data unchanged
- [ ] **Gate 1:** public v0.1 release; alerts within 5 minutes of filing; fixture suite green
  - [x] Release prepared (2026-11-21): official licence, metadata, CI covering every check, changelog, `docs/release-checklist.md`
  - [x] Delay measurement ready (2026-11-23): `oe alert-delays`, `scripts/measure-trading-day.ps1`; the live follower reads only the last 14 days of filings (an alert pass over the full history took 15 to 90 s per form)
  - [ ] A full trading day of alert delays; CI green; tag and publish

## Phase 2: investor registry (Mar – May 2027)

Plan: [`docs/plans/phase-2-investor-registry.md`](docs/plans/phase-2-investor-registry.md) (draft, 2026-11-28). One investor id over the name index's candidates, built only from evidence (tiers A, B and reviewed C), with relationships kept apart from identity.

- [ ] P0 Maintainer decisions (plan, section 11) and the gold-sample design
- [x] P1 Issuer side (2026-12-04): former names (`oe aliases`, 2026-12-02), and `oe company-directory` (migration `0025_issuer_directory`): one name and ticker per company the ledger or the funds know (14,818 on the real data; before, search skipped 4,454 companies with Forms 3/4/5 but no events, such as delisted Pier 1 Imports and Zayo), so company search and company pages cover every issuer
- [x] P2 13F relink: companies that appear only in funds' reports (2026-11-28: `oe sec-companies` + `oe bulk-13f --relink`; linked value now 86-88%, and the wrong links of the first load (Shopify to Blackstone, Vanguard funds to Coca-Cola and others) are gone; company pages and search for them). The rest of P1 (renamed companies, submissions names) is open
- [x] P3 Older 13F quarters (incremental position rebuild and `bulk-13f --since` DONE 2026-12-02; data sets 2020 Q1 to 2026 Q3 loaded the same day, 27 quarters of positions from 2019-12-31 to 2026-06-30 on the dev database, 27 zips of about 2 GB kept in `data/13f/`; the set for Sep-Nov 2026 is not published yet)
- [x] P4 Registry schema, `oe registry-build`, tier-A rules, stable investor ids with redirects (2026-12-02, ADR 0013)
- [ ] P5 Tier-B link rules and relationship rules (13D/G groups, joint filers: done 2026-12-02, ADR 0013 addendum 1; 13F fund families and notices: done 2026-12-02, ADR 0013 addendum 2; Form 144 and Item 408 links to insiders: done 2026-12-02, ADR 0013 addendum 3)
- [x] P6 Review queue for tier-C suggestions; decisions saved as correction lines in the repository (review page DONE 2026-12-02, ADR 0013 addendum 4; tier-C near-name suggestions for Form 144 / Item 408, House-member-to-insider suggestions `registry.official_insider@1`, candidate role summaries, and decision history in `registry_correction` DONE 2026-12-03, ADR 0013 addendum 5)
- [x] P7 App, API and extension grouped by investor, with "Why these are linked" (2026-12-03, ADR 0013 addendum 6: lookup grouped by investor before ranking/counting, `GET /v1/investor/card?id=`, direct `#/lookup?id=` profiles with redirects, `InvestorPanel.tsx` relationships & "Why these are linked", and extension investor summaries)
- [ ] P8 Quality: hand-checked gold sample, precision and recall report (tooling DONE 2026-12-03, ADR 0013 addendum 7: `oe registry-sample`, `oe registry-score --strict`, `registry/gold.tsv`, repo file validation tests, and 3x build-drift guard in `oe registry-build`; verdicts DONE 2026-12-04 by Claude, ADR 0013 addendum 10: 371 pairs incl. a 90-pair holdout, 0 wrong automatic links after the `@2` rules; awaiting the maintainer's spot-check)
- [x] P9 Fund-position events and alerts (moved from Phase 3; DONE 2026-12-03, ADR 0013 addendum 8, migration `0023_event_feed_investors`): `fund.new_position@1`, `fund.exit@1` and `fund.big_change@1` with specs, split/delisting/restructuring/multi-class guards, `oe fund-events`, `oe alerts --db [--f13]`, `investor <id>` watchlists across all rules, `GET /v1/events?investor=`, and web/extension support
- [x] P10 ADR 0013, docs, corrections guide (2026-12-04: ADR 0013 addendum 9, `docs/corrections-guide.md`, CONTRIBUTING and how-to-run point to it)
- [ ] **Gate 2:** every candidate in one investor; no wrong automatic link in the gold sample; corrections applied from the repository

## Phase 3: institutions (Jun – Aug 2027)

Who the large holders are, how much of each company they own, and how that changes. Builds on the 13F work already done and on Phase 2's investor ids and relationships (fund families).

- [x] Form 13F holdings (started early, 2026-11-28, ADR 0012): `oe bulk-13f` loads the SEC's quarterly data sets; holdings linked to companies without storing CUSIPs (86-88% of value); positions per manager and quarter as amended; "Funds that own it" on company pages and "Holdings" on fund profiles. Loaded 2025-06 to 2026-08: 56,206 filings, 11.9 M positions of 11,556 managers.
- Moved to Phase 2: older quarters (P3), 13F-only companies (P2), events and alerts from 13F changes (P9)
- [x] Share of the company (2026-12-01, ADR 0012 addendum 2): `oe shares-outstanding` from the SEC's XBRL frames; funds held 66.4% of Apple on 2026-06-30, BlackRock 8.0%; the counts also check 13F links and flag impossible share counts. Was: shares outstanding from the SEC's company facts (`dei:EntityCommonStockSharesOutstanding`, point in time by filing date), so holdings read as "BlackRock holds 7.1% of Apple" and the page shows the institutional share and the top-10 share per quarter
- [x] One holder view per company (2026-12-02, ADR 0012 addendum 4; joined by SEC number or exact name, fund families wait for Phase 2): 13D/G stakes (with their percent and intent), 13F positions and Form 3/4/5 10% owners of the same investor (Phase 2 ids) in one table, each line with its receipt and date, and which source is the most recent
- [x] Fund families, as the filings state them (2026-12-04, ADR 0012 addendum 6): a combination report split by whose accounts each line is for (`oe f13-members`, `GET /v1/holdings/family`, "Whose accounts" on fund pages, "by account" on holder rows): BlackRock's $6.6 T by its 30 included managers, no line counted twice. Not built, on purpose: a parent over separately filing managers; the other-manager lists mix corporate families with sub-adviser arrangements (measured in the ADR), so a rollup would claim ownership the filings do not state
- [x] Manager pages (2026-12-02, ADR 0012 addendum 5; longest-held is limited to the quarters loaded until Phase 2 P3 adds history): holdings count and value per quarter, turnover (share of value bought or sold each quarter), concentration (top 10 as a share), sector mix (SIC codes from SEC submissions), longest held positions; facts only
- [x] Ownership changes over time on the company page (built 2026-12-02, `GET /v1/holdings/changes`, `OwnershipOverTime.tsx`): holders and shares per quarter back to the chosen year, largest buyers and sellers each quarter, managers who opened or closed positions
- [x] Form N-PORT (2026-12-04, ADR 0014): holdings of each mutual fund and ETF, stock in shares only, last 8 quarters (107,197 reports, 14.6 M holdings, 72-74% of value linked), `oe bulk-nport`, a "Mutual funds and ETFs that hold it" card beside the 13F view (never added to it) and a fund page. Not built, on purpose: a guessed fund-to-manager join
- [ ] Not planned: short interest and positions (not in SEC filings; FINRA data has its own terms), and any data from paid vendors
- [ ] Gate 3 tooling DONE (2026-12-04): `oe gate3-check` measures the coverage claims (6,535 companies with holders on 2026-06-30: 84.1% with a shares-outstanding count, 100% named, 96.8% also held the quarter before, no holder line without a filing receipt, all 26 quarters since 2020-03-31 loaded) and writes `data/review/gate3-worksheet.tsv`: 30 companies in three size bands, each with its 5 largest holders, shares, percent and the SEC filing links; cross-checked by Claude 2026-12-04: 150 of 150 holder lines match the filings after one fix (a NEW HOLDINGS amendment that repeats its report was counted twice, ADR 0012 addendum 7; 3 lines were exactly double), verdicts in `data/review/gate3-worksheet-checked.tsv`, awaiting the maintainer's spot-check. Measured gap (2026-12-04): 1,041 companies have no shares-outstanding count, but they hold only 1.05% of the held value (95.4% of companies with 20+ holders are counted); they are banks that file with their regulators (Bank OZK, Preferred Bank), funds and ETFs (SPY, MDY) and foreign issuers whose cover pages carry no tagged count (Brookfield, Thomson Reuters, Nutrien); the SEC data cannot fill them, so they show holders and shares without a percent
- [ ] **Gate 3:** every listed company with 13F holders has a holder view with shares, percent of the company and quarterly changes back to 2020; every number links to its filing; checked by hand on 30 companies against the filings

## Phase 4: evidence studies (Jul – Sep 2027)

What happened after each kind of filing, measured the same way every time, reproducible by anyone with the ledger and their own prices. History and pre-registered research estimates, never advice or trade signals (ADR 0003: bring-your-own prices; nothing priced is published; ADR 0016: an estimate is a study with a fitted part). The History page (2026-11-25) is the start: outcomes at 1, 3, 6 and 12 months against SPY and a yardstick of ordinary months.

- [x] Study specs, versioned like rules (2026-12-04, ADR 0015: `studies/method.v1.md` and five specs committed before the first run, `oe study <name>|all`, migration `0028_studies`, runs stored with the spec SHA-256, ledger date and price end): `studies/specs/<name>.v1.md` (question, population, entry day, horizons, comparison, exclusions), one command per study (`oe study <name>`), results stored with the spec version and the ledger date
- [x] Point-in-time checks (2026-12-04; registry links not used by method@1, so the last part waits for a study that needs them): entry only from the first close after `known_on`; a test that no study reads a filing, price or link known after its entry day; Phase 2 registry links used only from their own `known_on`
- [ ] Survivorship (counting DONE 2026-12-04; delisting source DONE 2026-12-05: the SEC's own Form 25, Form 15 and 8-K Items 3.01 and 1.03, counted per group under `method@3`; delisting-return sensitivity DONE 2026-12-06: a Shumway-style -100% / -30% / 0% assumed return for delisted cases under `method@4`, ADR 0015 addendum 4; every return figure stays labelled survivors only, since the sensitivity bounds the delisted cases and does not replace a price source that includes them): count and show the cases with no price after entry (delisted, merged, renamed) instead of dropping them silently
- [x] Better comparisons (2026-12-04: month × size band is the primary yardstick, month × SIC division secondary; size known from the end of 2018): a yardstick matched by month and company size (shares outstanding × close, Phase 3), and by sector (SIC codes), next to the market and the ordinary-month yardstick
- [x] Uncertainty (2026-12-04: bootstrap by entry month, 2,000 seeded draws, 95% and Bonferroni-adjusted ranges, counts on every figure; a company-concentration diagnostic added after the first run; the five insider studies rerun as `@2` leave no finding; `method@2` adds a two-way month × cluster bootstrap and no finding when one company, member or manager holds over 20% of a group): bootstrap ranges for medians and shares that beat, the number of cases on every figure, and a warning when many groups are compared at once
- [x] First studies (all run 2026-12-04, ADR 0015 and addendum 1: insider buys by role and by size, cluster buys by number of buyers, first vs routine Form 144 sellers, plans ended in the cooling-off under `method@1`; new 13Ds by Item 4 intent, House members by committee oversight (2025-02 on, one committee snapshot), 13F new positions by manager type under `method@2`): insider buys by role (CEO, CFO, director, 10% owner) and by size; cluster buys by number of buyers; first versus routine Form 144 sellers; plans ended within the cooling-off period; new 13Ds by stated intent (Item 4); members of Congress by whether a committee oversees the company's industry; 13F new positions by manager type
- [x] Study pages in the web app (2026-12-04, ADR 0015 addendum 2, `#/studies`): method, population, figures with their ranges, caveats in plain words, the cases behind each figure with their receipts; the study's own results downloadable as CSV (no prices)
- [x] Rule review (2026-12-06, ADR 0015 addendum 3): no study finds a difference its adjusted range can separate from chance, so no event rule changes and no new rule version; an absence of evidence under short histories and survivor-only prices, not evidence that the filters do nothing. Where a study shows a rule's filters change little or a lot, a new rule version may follow (never a silent change); studies and estimates never produce buy or sell signals (ADR 0016)
- [x] **Gate 4** (2026-12-06; reviewed and ticked by Claude at the maintainer's request, record in `docs/gate4-review.md` section 5): each study runs from one command on a fresh ledger and the same price file with the same result (`oe study verify`: all eight latest studies `same`); method and caveats reviewed (`docs/gate4-review.md`); no figure without its count and range (unit-tested). No finding survives the `method@4` delisting sensitivity.

## Phase 4b: research estimates (ADR 0016)

Pre-registered, calibrated local research estimates ("a study with a fitted part"). Never buy/sell/hold signals, never in alerts, webhooks, the extension, or cross-company ranked lists.

- [x] Phase 0 (built 2026-12-05; clean pipeline & `method@3`): `price_adjustment` + `ok_adjusted` + `M̂(t)` size bands, SPY-calendar horizons, split `no_series` + delisting loader (Form 25/15 and 8-K 3.01/1.03), `companyfacts` point-in-time share counts, `cluster_buy_by_buyers@3` cumulative milestones, as-first-reported filings, future-mutation invariance test, all eight studies rerun under `method@3` (the results stay local)
- [x] Phase 1 (Track 1 MVP; run 2026-12-05, lockbox opened once, verdict `kill`; written result committed in `models/results/insider.next_buyer.v1.md`, ADR 0016 addendum 3): std-only `oe-model` (coordinate-descent L2 logistic regression with sign constraints, out-of-fold Platt scaling, empirical-Bayes shrinkage), `models/method.v1.md`, `models/specs/insider.next_buyer.v1.md`, `as_of` feature functions, `oe model-train`, `model_run`/`model_score` tables; walk-forward 2019–2024 and single-look lockbox 2025-01..2026-10 against persistence baseline
- [x] Phase 2a (Track 2; run 2026-12-05, walk-forward only, verdict `not_shown`, lockbox unopened; `survivors only` caps it there): `insider.beat_yardstick.v1` at 63 and 252 trading days against no-ownership baseline, `#/models` research page; Stooq results labelled "survivors only"
- [x] Phase 2b (Track 1b, DONE 2026-12-06, ADR 0016 addendum 2: `@1` retired without a lockbox look (walk-forward ECE 0.031); `@2` = isotonic calibration (`model_method@2`) with a pre-registered lockbox-opening rule checked by the program; lockbox opened once: `LL_skill` +0.073 [+0.044, +0.102] but ECE 0.0212 > 0.02, verdict `not_shown`, window spent; written result `models/results/insider.sale_follows_notice.v2.md`): `insider.sale_follows_notice.v1`: Form 144 notice -> Form 4 sale by the same person within 30 days (90 days descriptive), against the seller's own notice-to-sale record (`oe model-train insider.sale_follows_notice`)
- [ ] Phase 3 (later): pooled shrinkage across event types, filings-only distress target, 13F/N-PORT features, pre-2025 `SC 13D` text parser, live scorecard and `"No live edge"` badge (evaluated on walk-forward OOS and promoted only on a fresh forward lockbox)
- [x] **Gate 4b** (2026-12-06, ADR 0016 addendum 3): Track 1 passes its pre-registered lockbox thresholds or is retired with a written result in `models/`: `insider.next_buyer@1` retired, `models/results/insider.next_buyer.v1.md` (Track 1b result: `insider.sale_follows_notice.v2.md`)

## Phase 5: add-on modules and v1.0 launch (Sep – Nov 2027)

More sources where the terms allow, a way in for people without a Rust toolchain or a database, and a stable v1.0.

Add-on sources (each needs its own decision and ADR first):

- [ ] Senators' trade reports (eFD): only after the maintainer reads and accepts the site's terms personally and decides whether a program may fetch after acceptance (ADR 0010); electronically filed reports only
- [ ] Scanned House reports (2,462 PDFs): OCR or leave as links; accuracy measured on a hand-checked sample before anything is shown
- [ ] Amended House reports: de-duplicate transactions repeated by amendments
- [ ] Form 8-K item 5.02 (directors and officers leaving or joining) as events next to the insiders' trades
- [ ] Executive branch reports (OGE 278-T): only if OGE publishes them in bulk; today they are per request with the requester's name (not planned)

For people without a database:

- [ ] Published data (needs ADR 0003, the data licence): a static name and event index the extension can download whole (ADR 0010 option B), never a hosted lookup that sees what people search
- [x] Prebuilt `oe` binaries for Windows, macOS and Linux on GitHub releases, and one `docker compose up` for the database, the API and the web app
  - [x] One `docker compose up` (2026-12-07): `docker/Dockerfile`, compose profile `app`, `oe serve --container`; docs in `docs/how-to-run.md`, "With Docker only"
  - [x] Prebuilt binaries on GitHub releases (2026-12-07): `.github/workflows/release.yml` builds and smoke-tests `oe` for Windows (`x86_64-pc-windows-msvc`), macOS (`aarch64-apple-darwin`, `x86_64-apple-darwin`) and Linux (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) with `SHA256SUMS.txt` on `v*` tag pushes (plus `workflow_dispatch` dry runs), and adds `oe --version`
- [ ] The extension in the Chrome Web Store and Edge Add-ons (the maintainer's accounts), and a Firefox version

Alerts and reach:

- [ ] Email alerts, a daily digest, one real Discord channel checked; watchlists by investor id (Phase 2) and by company

Hardening and release:

- [x] Security review of `oe serve` and the extension (token handling, origins, cookie, CSP); fuzzing of the parsers on real and broken filings (2026-12-08, `docs/security-review.md`: three fixes in `oe serve` (whole-request deadline, cookie refused from other ports by `Sec-Fetch-Site`, repeated security headers refused); seeded mutation tests of every parser in `crates/oe-cli/tests/broken_input.rs` found no panic; coverage-guided fuzzing and an outside audit are not done)
- [ ] Performance and size: partitions or archiving for the largest tables (13F history, insider transactions), backups and restore tested, a database size budget in the docs
- [ ] A clearer home page ([plan](docs/plans/home-page.md)): steps 1-4 done 2026-12-08 ("the last 7 days" digest per kind of filing, cleaner event rows grouped by company and day, `GET /v1/events?sort=largest`, buys and sales in two panels with their own scales, events per month moved to Latest events, totals in one line below the data); left: keyboard and screen-reader pass
- [ ] Accessibility check of the web app (keyboard, screen reader, contrast in light and dark)
- [x] API documented and frozen as `/v1` (2026-12-07): `docs/api-v1.md` documents all 38 `/v1` endpoints, parameters, JSON/CSV fields, auth/CORS rules and error codes; `crates/oe-cli/src/serve/api_docs_tests.rs` checks routes, `405`/`404` dispatch, status codes, serialized JSON keys and study CSV headers against the server on every `cargo test`
- [ ] Documentation site from `docs/` (how to run, field guide, ADRs, study methods)
- [ ] **Gate 5 (v1.0):** a new user goes from download to a working app on real data by following the docs alone; all checks green; the API and data formats stable; the data licence decided; release tagged and published by the maintainer

Each phase gets a plan document like Phase 2's ([`docs/plans/`](docs/plans/)) when it starts; the items above are the outline (2026-11-28).
