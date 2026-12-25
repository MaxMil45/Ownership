# Contributing

Thanks for considering a contribution. Bug reports, parser fixtures, documentation corrections, and evidence-backed registry fixes are all welcome.

## Before you start

- Search existing issues and pull requests so work is not duplicated.
- Work on a topic branch and open a pull request; do not commit directly to `main`.
- Keep each pull request focused on one topic. Include the relevant code, tests, specifications, and documentation together.
- For substantial changes, open an issue first to agree on the problem and scope.

## Project-specific requirements

- A parser fix should include a small fixture and a regression test. Use invented data where possible; see [fixture guidance](fixtures/README.md).
- A change to an event rule requires a new version and a specification in `events/specs/`.
- New studies and research models must be registered and specified before running them; follow the existing methods in `studies/` and `models/`.
- Do not add credentials, local databases, downloaded datasets, private information, licensed price data, CUSIP lists, or donor data. See [ADR 0003](docs/adr/0003-data-licence.md).
- Keep point-in-time behavior intact: amendments supersede earlier facts; they do not overwrite history.
- Do not include an individual's home address or other private information in fixtures.
- Contributions are licensed under Apache-2.0, consistent with the project licence.

## Run the checks

From the repository root:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p oe-cli --no-default-features --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --no-default-features
```

For web and extension changes, run from each directory:

```powershell
npm ci
npm test
npm run build
```

For Python research changes, run from `research/`:

```powershell
python -m pytest -q
```

Changes to `oe-store` should also run the PostgreSQL tests against a disposable test database:

```powershell
cargo test -p oe-store --test postgres -- --ignored --test-threads=1
```

See the [install guide](docs/guide/install.md) for prerequisites and [CI](.github/workflows/ci.yml) for the checks run on pull requests.

## Disk usage

`target/` keeps separate copies for each profile (`dev`, `release`) and feature set (`default`, `--no-default-features`, `--features net`) and never removes old hashed artifacts on its own. `[profile.dev]` disables `incremental` to keep clean builds smaller and avoid stale caches piling up across branches; set `CARGO_INCREMENTAL=1` in your shell while iterating on one crate, and run `cargo clean` (or `cargo-sweep`) when `target/` grows large.

## Pull requests

Explain the user-visible change and why it is needed. Include the commands used to test it, note any tests you could not run, and link related issues. Do not include downloaded data or secrets in screenshots, logs, or attachments.
