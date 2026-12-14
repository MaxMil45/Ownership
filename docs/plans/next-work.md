# Next work, in order of importance (written 2026-12-11)

The engine already reads every planned form, links investors, runs studies and serves a web app.
What it lacks is the last stretch that makes it **useful day to day and releasable**. The order
below follows one rule: first make what exists work for a real person, then keep it running, then
fill data gaps, then polish for v1.0. New research comes last.

Each task is written so another model (Sonnet) can do it alone. Do them **in order**; do not start
the next one until the current one meets its "Done when" list. Ask the maintainer only where a task
says so.

## Rules for whoever does the work

- Read `AGENTS.md` first. Its ground rules apply to every task here.
- Commit straight to `main` (no pull requests, maintainer's decision 2026-12-09). Before each push:
  `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo clippy --workspace --all-targets --no-default-features -- -D warnings`,
  `cargo test --workspace`, and in `web/` and `extension/`: `npm test` and `npm run build`.
  DB tests when the store changed: `cargo test -p oe-store --test postgres -- --ignored --test-threads=1`.
- No the AI assistant co-author or attribution line in commits.
- A new event rule or study = its spec committed **before** any code (`events/specs/`, `studies/specs/`).
- Never set `OE_OFFICIALS_ACK`, never open a model lockbox, never use third-party price, CUSIP or
  donor data in the repo, never bypass the SEC rate limiter.
- Jobs longer than ~10 minutes: write the command or script, then ask the maintainer to run it in
  their own PowerShell window.
- Windows ignores case in file names: never make two files that differ only in case.
- When a task is done: tick it here, add a line to `CHANGELOG.md` and to `AGENTS.md` "Next steps",
  and update `ROADMAP.md`.

---

## Maintainer only (nobody else can do these)

| # | What | Why it matters |
|---|------|----------------|
| M1 | Run the GitHub workflow *Measure alert delays (trading day)* (Actions, Run workflow, `test` first, then `day`) on a weekday morning in New York (before 12:30; 9:00 is best). It needs the secret `OE_USER_AGENT`. No laptop has to stay on. (Local alternative: `scripts/measure-trading-day.ps1`.) | The last missing proof for Gate 1 (alerts within 5 minutes). So far only a short check on 2026-11-23 (50 deliveries) has run. |
| M2 | MOSTLY DONE 2026-12-11 in headless Edge (see `extension/README.md`); still by hand: right-click menu, `oe` keyword, site permission. Load `extension/dist` in Chrome or Edge (`chrome://extensions` → Developer mode → Load unpacked) and go through the checklist in task 1. | No one has run the extension in a real browser. |
| M3 | Spot-check about 20 rows of `registry/gold.tsv` and of `data/review/gate3-worksheet-checked.tsv`. | Gates 2 and 3 are waiting only on this. |
| M4 | Decide: open the `company.bankruptcy@1` lockbox (yes/no); try `house.scan@2` (yes/no); ADR 0003 data licence; whether to read the Senate eFD terms. | These are the maintainer's decisions. Gate 5 needs ADR 0003. |
| M6 | Try email with a real account: set `OE_SMTP_URL` (an app password), `OE_ALERT_EMAIL_FROM`, `OE_ALERT_EMAIL_TO`, run `oe alerts --dry-run`, then `oe alerts --max-age 1` and `oe digest --to email` (`docs/how-to-run.md`, section 3b). | The TLS handshake is checked against a real server, but a login and delivery need your account. |
| M7 | DONE 2026-12-11: full backup 304 s / 4.6 GB, restore + compare 774 s, every row count equal (`docs/how-to-run.md`). When no update or load is running: `.\scripts\backup.ps1`, then `.\scripts\restore.ps1 -From <file> -Compare`; send the two times and sizes so they go into `docs/how-to-run.md` ("Size and backups"). | The scripts are checked on a small database only; a backup must not run beside `update.ps1`. |
estore.ps1 -From <file> -Compare`; send the two times and sizes so they go into `docs/how-to-run.md` ("Size and backups"). | The scripts are checked on a small database only; a backup must not run beside `update.ps1`. |
| M8 | Run the 10-step screen-reader check in `docs/accessibility-check.md` (Narrator: Ctrl+Windows+Enter; about 20 minutes) and send the results table. | Contrast, labels and keyboard focus are checked by tests; whether the app makes sense when heard needs a person. |
| M5 | After M1 and task 3: tag v0.1.0 (`docs/release-checklist.md`, "Releasing"). | Releasing is the maintainer's. |

---

## 1. Extension: recognise names and tickers on the page you are reading  (highest) - CODE DONE 2026-12-11, waiting for M2 (real Chrome/Edge check)

**Today:** the extension does **not** spot names on its own. You have to select a name, right-click
and choose the lookup (or type `oe <name>` in the address bar, or use the popup). It has no content
scripts and has never been loaded in a real browser. The maintainer's main wish is: a name appears on
a page and you see who that person is.

**Decision (taken, do not reopen):** on demand first, always-on only per site and only if the user
allows it.
- A button in the popup, "Find people and companies on this page", using `activeTab` +
  `scripting` (the browser asks for nothing extra; the extension sees the page only when clicked).
- In the options page, "Always do this on these sites": a list of sites the user adds; each one asks
  for that site's permission through `optional_host_permissions` (`https://*/*` listed as optional, never
  granted at install). No `<all_urls>` permission at install, ever.
- The page's text never leaves the computer: candidate names go only to `oe serve` on 127.0.0.1.

**Steps**
1. Server: `POST /v1/match` in `crates/oe-cli/src/serve/` (same token, Origin and size rules as
   `/v1/lookup`; body ≤ 64 KB; at most 300 candidates per request; each ≤ 200 chars; never log the
   candidates). Request `{"names":[...],"tickers":[...]}`. Answer one entry per candidate that has
   **exactly one** clear match (person/fund via `oe_store::people::lookup`, ticker via
   `find_companies` exact ticker), with `id`, display name, a one-line role (`describe` words: e.g.
   "Director at Tesla; 12 trades since 2019"), and the app link path. Ambiguous or no match → left
   out (no guessing on a stranger's page). Add a store helper that runs the lookups in one connection;
   target < 1 s for 300 candidates (measure and write the number down).
   Document it in `docs/api-v1.md`; extend `api_docs_tests.rs`.
2. Extension, pure and tested in `text.ts`: `findCandidates(text)` returns
   - person-like names: 2-4 capitalised words in a row (allow initials `J.`, particles `de`, `van`,
     suffixes `Jr.`), skip sentence-start single words, skip a stop list (days, months, "United
     States", "New York", common headline words), de-duplicated, at most 300;
   - tickers: `$TSLA` style, and `(NASDAQ: TSLA)` / `(NYSE: X)` patterns only (bare upper-case words
     give too many false hits).
   Unit tests with real-looking news paragraphs, including false-positive cases.
3. Content script `extension/src/scan.ts` (injected with `chrome.scripting.executeScript`):
   walk text nodes with a `TreeWalker` (skip `script`, `style`, `textarea`, `input`, editable
   elements), send candidates to the background worker (the background calls the API; the content
   script never sees the token), wrap matches in `<mark class="oe-hit">` built with DOM methods only
   (`textContent`, never `innerHTML`), show a small hover/focus card (name, role line, "Open in
   Ownership Engine" link through `safeUrl`/`appPath`). Styles in a Shadow DOM so pages cannot break
   them and they cannot break pages. Keyboard reachable (`tabindex=0`, Escape closes). A second click
   removes the marks.
4. Manifest: add `"scripting"`, `"activeTab"`, `"optional_host_permissions": ["https://*/*",
   "http://*/*"]`. For always-on sites, register the content script with
   `chrome.scripting.registerContentScripts` only for the granted sites; removing a site removes the
   registration and the permission.
5. Update `extension/README` (or create it) and `docs/how-to-run.md`: how to load it, what it can
   see, what it sends where.

**Done when**
- Unit tests for `findCandidates`, the match JSON and the API checks pass; `npm run build` makes a
  `dist` that loads.
- On a saved news page (`extension/test-pages/*.html`, invented text with real public names such as
  Elon Musk, Nancy Pelosi, Warren Buffett, $AAPL) the results-page test with the stand-in `chrome`
  object marks the expected names and nothing in the stop list.
- A checklist for the maintainer (M2) is in the README: popup lookup, right-click lookup, omnibox
  `oe`, "Find on this page" on a news site, adding one always-on site, removing it.

## 2. Email alerts and a daily digest - CODE DONE 2026-12-11, waiting for M6 (real account check)

Phase 1 promises email; Discord and webhooks exist, email does not.

**Steps**
1. Check first: `cargo tree -i rustls` — `ureq` already brings TLS into the build. Write a small SMTP
   client in `oe-alerts` behind the `net` feature (EHLO, AUTH PLAIN/LOGIN, MAIL FROM, RCPT TO, DATA,
   QUIT; implicit TLS on 465 and STARTTLS on 587) using that TLS crate. No new heavy dependency
   (`lettre` is not allowed: ADR 0001 keeps dependencies small). If the TLS crate cannot be reused
   cleanly, stop and write down why in an ADR addendum before adding anything.
2. Settings: `OE_SMTP_URL` (`smtps://user:pass@host:465` or `smtp://...:587`), `OE_ALERT_EMAIL_FROM`,
   `OE_ALERT_EMAIL_TO` (comma list). The URL and password are never printed or logged (same as the
   webhook URLs).
3. Destination `email` next to `discord`/`webhook` in `oe alerts` and `oe follow --alert`; the sent
   log keys per destination as today. Plain-text body with the receipts (SEC links), subject = the
   alert headline. Batch: one email per alert pass, not one per alert.
4. `oe digest [day] [--to email|console]`: every alert of that Eastern day grouped by rule family,
   biggest amounts first, watchlist hits on top. Add it to `scripts/update.ps1` as an optional step
   (`-Digest`).
5. Test with a stand-in SMTP server in the test (plain TCP, no TLS) that records the conversation.

**Done when** the stand-in test passes, a repeat run sends nothing, `--no-default-features` still
builds, and `docs/how-to-run.md` explains the settings with a common provider as an example.

## 3. Release v0.1 paperwork - DONE 2026-12-12 (CHANGELOG in line, release dry run green after moving macOS to macos-15; delay figures from the M1 day run 48823047062 recorded: 26 alerts, all within 5 minutes, slowest 1m59s; tagging is M5)

After M1 has produced a full day of delays:
- Run `oe alert-delays` for that day; write the median, 95th percentile and worst delay per form into
  `docs/release-checklist.md` and the CHANGELOG. If the 95th percentile is over 5 minutes, find out
  why (feed delay vs alert pass) before anything else and fix it.
- Make the CHANGELOG 0.1.0 section match what actually ships (it was written 2026-11-21; much has
  been added since — move later work into the 0.2.0-dev section or say it is included).
- Run the *Release binaries* workflow by hand once (dry run). Then hand over to the maintainer (M5).

## 4. Backups, restore and a size budget - DONE 2026-12-11 (full-size timing measured)

The database holds weeks of downloads and loads (13F alone 5.8 GB). Losing it would cost days.

- `scripts/backup.ps1`: `pg_dump -Fc` from the Docker container into `data/backup/<date>.dump`,
  keep the last 3, print size and time. `scripts/restore.ps1 -From <file> [-Database ownership_test]`.
- Test the restore into `ownership_test` and compare row counts of the 15 biggest tables
  (write a small `oe db-status --counts` if needed).
- `docs/how-to-run.md`: a "Size and backups" section with the measured sizes per table group and a
  budget (what to drop or rebuild when disk runs low: derived tables are rebuildable; list which).
- Partitions/archiving: **measure first** (query times on `insider_transaction` and 13F tables). Only
  build partitions if a real query is slow; otherwise write the numbers down and stop.

## 5. Data gaps that users will notice

Do one at a time; each is small.
1. **Form 144 notices with several security classes** show only the first. DONE 2026-12-11 (profile line, `/v1/investor/notices` `classes`; alerts already summed them). Parse and store all
   classes (`form144_security` already exists), show them on the profile page and in the alert text.
2. **Registry P1: renamed companies.** CODE DONE 2026-12-11 (former names now link in `issuer_name_index`; relinked 2026-12-11: linked value 86-87% in the latest sets, unchanged within the earlier 86-88%; exact before figure not kept). Use `issuer_alias` (former names) and the submissions names
   so a search for an old name finds the company, and 13F rows filed under the old name link.
   Measure linked 13F value before and after.
3. **Fund-family totals** DONE 2026-12-11 (`families=1`, checkbox on the company page) in ownership over time (group by `investor_relationship.parent`).
4. **8-K Item 5.02: who joined or left.** DONE as a measurement 2026-12-11, NOT adopted: the pre-registered acceptance test failed (kind 67%, person 52%, role 67%, 21 of the 88+ changes missed); see the spec's "Result". `@3` needs a better reader and a new sample. Pre-register `company.leadership_change@2` first. Read the
   8-K's main document (cached, rate-limited), keep only the person's name and role words, link to
   the insider by name within that company. Measure on a hand-checked sample of 50 before showing.

## 6. Documentation site and the fresh-install test (Gate 5) - DONE 2026-12-11 (publishing on GitHub Pages waits for the maintainer: Settings > Pages > GitHub Actions, then variable OE_PAGES = true)

Result: `docs/guide/` (home, install, first run, daily use) + `scripts/docs-site/` (renderer, tests, builder that fails on a broken link) -> `target/site/`, 88 pages; workflow `docs.yml`. Fresh clone + empty database, following `first-run.md`: 3 min 14 s to a working app on 2026-12-04 filings (56 events). Found and fixed on the way: an empty database made `update.ps1` throw; the last weekday can have no SEC daily index yet (the SEC had not published 12-07..12-10): it now probes back to the newest published day; a first run would have downloaded ~2 GB (13F, N-PORT, every company's filing list): `-Quick` leaves them out; `start.ps1` could not run beside another copy (`-Port`, `-Database`, port check instead of "any oe serve"). Test detail: the compose step was replaced by a no-op for the test, because the copy's `./initdb` mount would have recreated the live database container.

- Build a static site from `docs/` (plain HTML generated by a small script, no new toolchain unless
  needed; GitHub Pages workflow). Sections: install, first run, daily use, the extension, field
  guide, glossary, ADRs, study methods.
- Then follow it yourself on a clean folder (fresh clone, empty database) and fix every step that
  does not work as written. Record the time from clone to a working app.

## 7. Accessibility leftovers - DONE 2026-12-11 (the screen-reader run itself is M8)

Result: every text colour measured in both themes on the page, cards and cards under the wash. 16 pairs failed (14 light: the chart colours used as text, 3.0-4.3:1; 2 dark), plus the dark muted grey under the wash (4.27:1) and in the extension the old light muted grey (3.4:1), a hard-coded orange (3.04:1) and the page card's button (4.42:1). Fixed with `--s1-text`...`--sell-text` tokens (charts keep their colours), dark `--text-muted` #8f8d87, extension tokens to match. Kept fixed by `web/src/contrast.test.ts` and `extension/src/contrast.test.ts` (tokens read from the stylesheets; every `color:` rule must use a text token). Script for the person: `docs/accessibility-check.md` (10 steps, Narrator or NVDA).

- Dark-theme contrast: measure every text/background pair in `web/src` tokens (WCAG AA, 4.5:1 for
  text) and fix failures.
- The screen-reader run (NVDA or Narrator) needs a person: write a 10-step script for the maintainer.

## 8. Later research (only after 1-7)

Started 2026-12-12 at the maintainer's request: research program and playground in `docs/plans/research-program.md`, round 1 (`research.model_capacity@1`) done, evaluation in `research/EVALUATION.md` (its "Priorities" are the order of the next research tasks).


- Parser for pre-2025 `SC 13D` text filings (opens 13D history before 2024-12-23).
- Phase 4b phase 3: pooled shrinkage, 13F/N-PORT features, live scorecard.

## Not doing (decided)

- Buy/sell recommendations or predictions for users (investment advice). Exception: the personal local Strategy Lab (ADR 0018, 2026-12-14).
- Senate eFD, OGE 278-T, published data or a hosted lookup until the maintainer decides (M4).
- Short interest or any paid-vendor data.
