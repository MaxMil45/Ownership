# Ownership Engine: instructions for the AI assistant Code

Open-source Rust project. It reads US ownership filings (SEC Form 3/4/5, 144, 13D/G, 13F...), resolves investors, detects meaningful events with versioned rules, and alerts with evidence ("receipts").

## Ground rules
- Work ONLY inside this repository folder (the one holding this file). Do not touch anything outside it.
- Follow `ROADMAP.md` and the ADRs in `docs/adr/`. Phase 1 = insider + activist alerts.
- Core crates are std-only (ADR 0001). Network code lives behind the `net` feature in `oe-edgar` (ureq).
- The ledger is append-only and point-in-time: `valid_on` vs `known_on` (SEC acceptance date). Amendments supersede, never overwrite (ADR 0002).
- Event rules are versioned (`insider.cluster_buy@1`); specs live in `events/specs/`. Change a rule = new version.
- SEC fair access: User-Agent with name+email (`OE_USER_AGENT` env var), at most 8 req/s. Never bypass the rate limiter.
- Never use real third-party price data, CUSIPs lists or donor data in the repo (licensing; see ADR 0003, undecided).
- Keep `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test --workspace` green, plus a build without the `net` feature.
- **One topic, one branch, one pull request.** Do not commit to `main`. For each topic (a finished piece of the roadmap): note the task, make a branch (`feat/...`, `docs/...`, `fix/...`), put every change the topic needs on it (code, tests, specs, docs, roadmap and changelog), open one pull request when the topic is complete, then merge it into `main` and delete the branch. Pre-registered specs and methods are the first commit of their branch, before any code or run. Commits and pull requests carry no the AI assistant co-author or attribution line.

## Layout
crates/oe-core (dates, ids, models), oe-form4 (XML tokenizer + parser), oe-ledger, oe-events, oe-edgar (JSON, submissions API, rate limiter, client), oe-cli.
Fixtures: `fixtures/form4/synthetic/` (invented), `fixtures/form4/real/` (real filings, add with `.meta.txt`).

## Where things stand
- Steps 1-17 are built, some with parts left open. The full record is `docs/project-log.md`. It is long: search it for the crate, command, form or rule you are about to change, and read that entry first. It holds measured results, user decisions and "do not loosen this" notes.
- The work list is `docs/plans/next-work.md`. Other plans are in `docs/plans/`, decisions in `docs/adr/`.
- To list unfinished parts: `grep -noE "(NOT done|Still open|NOT yet)[^.;]*" docs/project-log.md`.
- When a topic is done, add its entry to `docs/project-log.md`, not here. Change this file only when a rule or the layout changes.
- How to run things: `docs/how-to-run.md`. On this machine use `docker-compose` with a hyphen; the compose file is `docker/compose.yaml`.

## Rules carried over from the log
- Only the user may set `OE_OFFICIALS_ACK=1`. Never set it yourself, and never register an API key yourself.
- House reports and price files stay in `data/`: never committed, published or redistributed, and never sent to Colab without the user's word.
- Strategy Lab prices, results, recommendations and the paper book stay local (no commits, CI or Colab). Never feed the lab into alerts, digest, extension or `event_feed`.
- Never use a lockbox case in a model export. Read `research/EVALUATION.md` before research work.
- Never start and kill `docker exec` helpers inside `oe-postgres`: a killed backend restarts the whole database. Never run another copy's compose step.
- Never pipe `oe` into `Select-Object -First N` when its file output matters.
- Do not loosen a name-linking rule (13F, N-PX, lobbying, contracts) without reading its log entry and checking links by hand.
- Reuse the shared helpers in `oe-core/src/text.rs`, `oe-edgar/src/markup.rs`, `oe-edgar/src/sgml.rs` and `oe-cli/src/args.rs`.

Do not start a new step without the user confirming.
