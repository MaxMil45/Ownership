# Ownership Engine: working in this repo

Local-first open-source Rust engine for US ownership filings (SEC Forms 3/4/5, 144, 13D/G, contested proxies, 10-Q/10-K Item 408, 13F, N-PORT, Form D, 8-K items, N-PX, typed House PTRs, plus optional lobbying/federal contracts). Maintains a point-in-time PostgreSQL ledger, investor registry, versioned event rules and alerts, local `/v1` API, web app, browser extension, pre-registered studies/models, and personal local Strategy Lab.

## Ground rules

### Workflow & scope
- Work **only** inside this repository folder. Follow `ROADMAP.md` and `docs/adr/`.
- **One topic, one branch, one PR.** Do not commit to `main`; bundle code, tests, specs, docs, roadmap, and changelog on a topic branch (`feat/...`, `docs/...`, `fix/...`).
- Pre-registered specs/methods (`events/specs/`, `studies/specs/`, `models/specs/`, `research/specs/`) must be the first commit of their branch, before any code or run.
- Never include AI co-author, attribution, or credit lines in commits, PRs, or files.
- Jobs over ~10 min: write the command/script for the user to run in their own PowerShell window.
- Do not start a new step without the user confirming.

### Architecture & ledger
- Core crates are std-only (ADR 0001); network code lives behind `net` (`oe-edgar` via `ureq`, `oe-alerts`). Reuse shared helpers (`oe-core/src/text.rs`, `oe-edgar/src/{markup,sgml}.rs`, `oe-cli/src/args.rs`).
- Ledger is append-only and point-in-time: `valid_on` vs `known_on` (US Eastern SEC acceptance date); amendments supersede, never overwrite (ADR 0002).
- Event rules (`insider.cluster_buy@1`), studies, and models are versioned; changing one requires a new version.
- Every parser failure gets a real fixture plus test; never put personal contact details (home addresses, phones, signer names) in fixtures.

### External sources, secrets & privacy (ADR 0003)
- **SEC:** `OE_USER_AGENT` with name + email, max 8 req/s; never bypass the rate limiter.
- **Non-SEC** (`EdgarClient::other_site`, `oe federal-contracts`, House Clerk): plain product User-Agent; never send the SEC personal User-Agent.
- **`OE_OFFICIALS_ACK=1` is user-only:** never set it yourself. House PTR PDFs stay in `data/` (non-commercial use only, 5 U.S.C. 13107), never committed or redistributed.
- **`OE_LDA_API_KEY` is user-only:** never register a key yourself (`oe lda-reports` runs anonymously at 15/min, or 120/min with the user's key).
- Never commit third-party prices, CUSIP lists (in-memory only; never persist), donor/FEC/OpenSecrets data, credentials, DB dumps, or personal contact fields (addresses, phones, lobbyist names, DUNS, signer names).
- Never print/log webhook/SMTP URLs, passwords, serve tokens, `/v1/events` query strings, or `/v1/match` candidates.
- `oe serve` binds `127.0.0.1`, uses a per-run random `oe_session` cookie (never the bearer token), and never writes the repo (Review outputs copyable `registry/corrections.tsv` lines).

### Name linking & review gates
- **Contract recipients:** never accept `data/contracts/to-review.tsv` unchecked; only `yes` rows in `registry/contract-recipients.tsv` are used.
- **Lobbying (`name_link`) & Form N-PX linking** are stricter than 13F's: never loosen either without hand-checking (`data/npx/linked.tsv`, `refused.tsv` for N-PX).
- `registry/corrections.tsv` requires verifiable proof (accession or SEC/House/Bioguide URL).
- Form N-PX / N-PORT: never sum funds and managers. Congress committee filters reflect only the 2026-11-24 snapshot, not membership at trade time.

### Research, lockboxes & Strategy Lab
- **Never open a model lockbox without the maintainer's word:**
  - `company.bankruptcy@1` lockbox (`2024-01..2025-09`) stays unopened.
  - Forward check v2 (`model_method@4`, `insider.next_buyer@3`, `insider.sale_follows_notice@4`, window `2027-01-01..2027-12-31`) has **no early opening**; opens once at ledger `2028-02-13` after coverage/chain/re-score checks.
  - `models/results/` stores aggregates only; per-case scores stay local.
- Never send prices or House reports to Colab without the user's word.
- **Strategy Lab (ADR 0018):** personal local use only. Prices, results, recommendations, and paper book stay local (never committed, no CI, no Colab) and never feed alerts, digest, extension, or `event_feed`. No investment advice or buy/sell recommendations outside the personal local lab.

### Database, Docker & Windows traps
- **`oe-postgres`:** never start and kill `docker exec` helpers inside `oe-postgres` (a killed backend restarts the database), and never run another checkout's compose `./initdb` mount against live `oe-postgres` (it recreates it).
- Compose lives at `docker/compose.yaml` (root `.env` is PowerShell syntax); use `docker-compose -f docker/compose.yaml up -d` where the v2 plugin is absent.
- **PowerShell piping:** never pipe `oe` into `Select-Object -First N` when file output matters (stops `oe` early).
- **Windows case-insensitivity:** never create two files in one folder differing only in case.

### Checks before pushing
- Rust: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy -p oe-cli --no-default-features --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --workspace --no-default-features`, `cargo check -p oe-cli --no-default-features --features net`.
- Postgres (when `oe-store` changes): `cargo test -p oe-store --test postgres -- --ignored --test-threads=1`.
- Web (`web/`) & extension (`extension/`): `npm run build` and `npm test` (incl. `contrast.test.ts`).
- Docs site: `node --test scripts/docs-site/markdown.test.mjs` and `node scripts/docs-site/build.mjs`.
- Research (`research/`): `python -m pytest -q`.

## Layout
- `crates/` (17): `oe-core`, `oe-form4`, `oe-form144`, `oe-item408`, `oe-sched13`, `oe-ledger`, `oe-events`, `oe-edgar`, `oe-store`, `oe-bulk` (3/4/5, 13F, N-PORT, Form D, N-PX), `oe-alerts`, `oe-officials`, `oe-prices`, `oe-ptr`, `oe-model`, `oe-lab`, `oe-cli`.
- `migrations/` (49 SQL migrations, `0001`–`0049_ownership_details.sql`), `web/`, `extension/`, `research/`, `events/specs/`, `studies/`, `models/`, `lab/`, `registry/`, `fixtures/` (`edgar`, `form4`, `form144`, `item408`, `proxy`, `sched13`), `docs/`, `docker/`, `scripts/`.

## Current state
- On `main` (`d2763ed`, Dec 2026): verified end-to-end on real SEC, House, LDA, and USAspending data across 17 crates, 49 migrations, frozen `/v1` API, web app, extension, research suite, and static docs site.
- Recent additions: Form 3/4/5 amendment field comparisons, watchlist "new since you last looked", per-class/trust insider holdings with loaded-filing coverage (`0049_ownership_details`), and a fictional worked example in `README.md`.
- Release `0.1.0` is prepared and unreleased (tagging is maintainer-only).

## What is next & history
- Open work & maintainer gates (M1–M8): `docs/plans/next-work.md`; phases/gates: `ROADMAP.md`; recent changes: `CHANGELOG.md`; plans: `docs/plans/`.
- Archived chronological development log (items 1–17, Nov–Dec 2026), moved word for word from this file: `docs/project-history.md`.
