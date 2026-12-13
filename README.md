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
