# Ownership Engine

<p align="center">
  <strong>Evidence-first tools for understanding US ownership filings.</strong><br>
  A local-first Rust engine for turning public disclosures into a point-in-time ledger,
  explainable events, and alerts with filing receipts.
</p>

<p align="center">
  <a href="https://github.com/MaxMil45/Ownership/actions/workflows/ci.yml"><img src="https://github.com/MaxMil45/Ownership/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="Apache-2.0 license"></a>
  <img src="https://img.shields.io/badge/Rust-1.88%2B-orange.svg" alt="Rust 1.88 or later">
</p>

Ownership Engine helps answer **what changed, who filed it, when it became public, and what the source says**. It is designed to run on your own computer; it is not a hosted data service.

> **Development status:** The first release is in preparation (`0.1.0`, unreleased). Features and requirements may change before a tagged release.

## What it does

- **Collects and parses disclosures:** Forms 3/4/5 and 144, Schedules 13D/G, proxy-contest filings, insider-plan disclosures in 10-Q/10-K reports, Form 13F, Form N-PORT, and typed House PTR reports.
- **Preserves the timeline:** records when a fact applied and when it became knowable; amendments supersede earlier filings instead of rewriting them.
- **Connects identities with evidence:** builds an investor registry, keeps uncertain matches reviewable, and records the evidence for links.
- **Finds and explains events:** versioned rules power alerts, a local web app, an offline dashboard, and a browser extension.
- **Supports careful analysis:** provides historical studies and research tools with registered methods and documented limits.

The amount of history available depends on which sources you choose to download and load. Start with one recent day, then add historical sources as needed.

## Worked example (fictional filings)

> **Fictional data:** The company, people, ticker, CIKs, accession numbers, dates, and share counts below are completely fictional. The screenshots are rendered by the real local web app (`web/`) from static mock API responses to show how the point-in-time ledger, amendments, and coverage reporting work before you install anything.

Suppose CEO and director **Mara Lindholm** files a Form 4 for **Northwind Valve Technologies Inc. (`NWVT`, CIK `9000101`)** on **2026-03-16** reporting a **2026-03-13** open-market purchase plus two indirect trust holdings (one in Common Stock, one in Class B Common Stock). On **2026-03-24**, she files a partial **Form 4/A** that corrects only the direct purchase row and does not repeat the two trust holding rows. Meanwhile, one older insider filing in the three-year window is missing full XML details.

| Question | What the app shows | Source filing & public date |
| --- | --- | --- |
| Balance knowable on **2026-03-17** (direct Common Stock) | **8,200 shares** after buying 1,200 shares at $18.45 on 2026-03-13 | Form `4` `0009000101-26-000012`, row 1 (public **2026-03-16**, 17:08 ET) |
| Balance knowable on **2026-03-25** after amendment (direct Common Stock) | **8,500 shares** after the Form 4/A revises the 2026-03-13 purchase to 1,500 shares at $18.45 | Form `4/A` `0009000101-26-000019`, row 1 (public **2026-03-24**, 16:42 ET; replaces `0009000101-26-000012` row 1) |
| Untouched indirect trust holding, same share class | **4,000 shares** (`Common Stock · owned indirectly · By Cedar Family Trust · Form 4 holding`), kept visible and marked *not repeated in the later filing of 2026-03-24* | Form `4` `0009000101-26-000012` (as of 2026-03-13, public **2026-03-16**) |
| Untouched indirect trust holding, separate share class | **2,500 shares** (`Class B Common Stock · owned indirectly · By Pine Voting Trust · Form 4 holding`), kept on its own line and never summed with Common Stock | Form `4` `0009000101-26-000012` (as of 2026-03-13, public **2026-03-16**) |
| Coverage line & missing-detail gap | *"The insider count comes from 4 SEC Form 3, 4 and 5 filings made public in the last three years (newest 2026-03-24). **1 is missing details, so the insider list may be incomplete.** Filings not loaded here are not counted."* | 4 loaded filings: Mara Lindholm (`4` and `4/A`), director Devon Alverez (`0009000101-26-000007`, public **2026-02-18**, 3,100 direct shares), and CFO Sora Takahashi (`0009000101-25-000004`, public **2025-11-06**, 1,800 direct shares; missing full XML details) |

### 1. Earlier date: balance knowable on 2026-03-17 (`Then vs. now`)

Replaying **2026-03-17** keeps what the public could actually know by the end of that New York day: Mara Lindholm's direct balance stood at **8,200 shares** from Form 4 `0009000101-26-000012` (public 2026-03-16). Underneath, **Corrected later** and **Holdings on that day: then and now** flag that Form 4/A `0009000101-26-000019` (public 2026-03-24) later changed that balance to **8,500 shares**.

![Then vs. now replay for fictional Northwind Valve Technologies Inc. (NWVT) on 2026-03-17 showing Mara Lindholm's original Form 4 (0009000101-26-000012, public 2026-03-16) with 1,200 shares bought at $18.45 on 2026-03-13 and 8,200 shares held after, alongside Corrected later and Holdings on that day comparing 8,200 then against 8,500 after Form 4/A 0009000101-26-000019 became public on 2026-03-24.](docs/images/worked-example-1-earlier-date.png)

### 2. Later date: Form 4/A receipt and field-by-field diff (public 2026-03-24)

Every accession number opens its filing receipt. Here Form 4/A `0009000101-26-000019` records its New York acceptance time (**2026-03-24 at 16:42**), links to the original Form 4 (`0009000101-26-000012`, public **2026-03-16 at 17:08**), and lists each changed field (`shares: 1,200 → 1,500` and `holding after: 8,200 → 8,500`) without overwriting the earlier row.

![Filing receipt for fictional Form 4/A 0009000101-26-000019 (public 2026-03-24 at 16:42 New York time) amending Form 4 0009000101-26-000012 (public 2026-03-16 at 17:08 New York time), showing 1 row changed for Mara Lindholm (shares 1,200 to 1,500 and holding after 8,200 to 8,500 on trade date 2026-03-13) and row 1 linked back to the original filing.](docs/images/worked-example-2-amendment-receipt.png)

### 3. Company holders: untouched trust/class rows and a missing-detail gap (`Who holds it`)

In **Who holds it**, Mara Lindholm's direct line updates to **8,500 shares** (`newest`), while the partial amendment leaves her two untouched holding rows from the original Form 4 visible on separate lines (**4,000 shares** in `Cedar Family Trust`, labelled *not repeated in the later filing of 2026-03-24*, and **2,500 shares** of `Class B Common Stock` in `Pine Voting Trust`). Right above the table, the coverage line states the three-year filing count and flags the one filing missing details so the reader knows the insider list may be incomplete.

![Who holds it table for fictional Northwind Valve Technologies Inc. showing the coverage line ("The insider count comes from 4 SEC Form 3, 4 and 5 filings made public in the last three years (newest 2026-03-24). 1 is missing details, so the insider list may be incomplete. Filings not loaded here are not counted.") above two 13F managers and three insiders, including Mara Lindholm's updated 8,500 direct Common Stock shares alongside her untouched 4,000 Common Stock Cedar Family Trust holding (marked not repeated in the later filing of 2026-03-24) and 2,500 Class B Common Stock Pine Voting Trust holding.](docs/images/worked-example-3-holders-coverage.png)

To regenerate these three screenshots from the local web build without a database or SEC access, run `npm run build` inside `web/` and then `node scripts/capture-worked-example.mjs`.

## Try it

The quickest path on Windows is the guided setup. Install [Git, Docker Desktop, Rust 1.88+, and Node.js 22.12+](docs/guide/install.md), add your SEC contact line as described there, then run:

```powershell
git clone https://github.com/MaxMil45/Ownership.git
cd Ownership
.\scripts\start.ps1 -Update -Quick
```

The script starts PostgreSQL, builds the app, fetches the newest SEC daily index available, and opens the local web app. `-Quick` skips the larger 13F/N-PORT history downloads.

- [Install and requirements](docs/guide/install.md)
- [First run](docs/guide/first-run.md)
- [Daily use](docs/guide/daily-use.md)
- [Command reference](docs/how-to-run.md)
- [Docker-only setup](docs/guide/install.md#docker-only-any-system)

The main workflow is PowerShell on Windows. The Docker-only guide and command reference cover other systems.

## Privacy and data

- The app and database run locally. The API binds to loopback by default.
- SEC downloads, databases, imported price files, House reports, and other local datasets belong in `data/`, which is ignored by Git.
- SEC requests use the required contact User-Agent and the built-in rate limiter.
- Alert contents leave your computer only when you configure a destination such as email, Discord, or a webhook.
- Do not commit downloaded datasets, credentials, database dumps, or private information. The code licence does not grant rights to redistribute source data; see [ADR 0003](docs/adr/0003-data-licence.md).

## Important limits

This project is not affiliated with the SEC and does not provide investment advice or buy/sell recommendations. Historical observations and research estimates are not promises about future results. Published research has not established a result that survives all of its registered checks; read each method and result before drawing conclusions.

House reports, price histories, and some other sources have additional acquisition or use conditions. Follow the relevant documentation and terms. Scanned House reports are not extracted, and Senate disclosures are not supported.

## Develop

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p oe-cli --no-default-features --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --no-default-features
```

For the web app, extension, Python research tests, and database-backed tests, use the commands in [Contributing](CONTRIBUTING.md). The CI workflow runs these checks on pull requests.

## Project map

| Path | Contents |
| --- | --- |
| `crates/` | Rust parsers, SEC client, ledger, event rules, storage, research, and CLI |
| `migrations/` | PostgreSQL schema migrations |
| `events/specs/`, `studies/`, `models/` | Versioned event, evidence-study, and research-model specifications |
| `web/`, `extension/` | Local web app and browser extension |
| `fixtures/` | Synthetic and selected filing fixtures for tests |
| `docs/` | Guides, API reference, field guide, architecture decisions, and plans |

## Contributing

Parser edge cases, careful documentation fixes, and evidence-backed identity corrections are especially useful. Please read [Contributing](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md) before opening a pull request. For problems, see [Support](SUPPORT.md); for security concerns, see [Security](SECURITY.md).

## Licence

The software is licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) for attribution. This licence does not cover third-party datasets or grant permission to redistribute downloaded filings or reports.
