# Release checklist (v0.1.0, Gate 1)

Prepared 2026-11-21. Publishing is done by the maintainer, not by tools.

## Done in the repository

- [x] `LICENSE` is the official Apache-2.0 text, byte for byte (11,358 bytes, SHA-256 `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`, downloaded from https://www.apache.org/licenses/LICENSE-2.0.txt and checked against the copy shown in a browser). The copyright line is in `NOTICE`.
- [x] `Cargo.toml`: `repository = "https://github.com/MaxMil45/Ownership"`; `rust-version = "1.88"`, the real minimum (the dependencies need it; it said 1.75).
- [x] CI runs every project check: format, clippy (with and without the optional features), tests on Linux and Windows, the build without network support, the PostgreSQL tests (40 on 2026-12-11) against a `postgres:16` service, a check with exactly Rust 1.88, the Docker image, the web app and extension builds and tests, and `cargo audit` + `npm audit`.
- [x] `CHANGELOG.md` describes 0.1.0, with its known limits (brought in line with `main` 2026-12-11: a short summary of what ships, later work in its own section, limits rewritten).
- [x] Real fixtures hold no home addresses: every Form 4 fixture's owner address is a company office or a PO box; the Form 144, 13D/G and proxy fixtures were chosen to name no individual's address.
- [x] `data/`, `.env` and the database stay out of git (`.gitignore`).

## Before tagging

- [x] All eight CI jobs green on `main` (2026-12-11, run 48863578062): tests on Linux and Windows, PostgreSQL tests, minimum Rust version, Docker image, web app, browser extension, dependency audit.
- [x] *Release binaries* dry run green (2026-12-11, run 48864389493): all five builds, smoke tests (`oe 0.1.0-dev`) and `SHA256SUMS.txt`; nothing published. It first failed because GitHub retired the `macos-14` image; the macOS builds now use `macos-15`.
- [ ] Gate 1 asks for alerts within 5 minutes of filing. Measured so far: a Form 4 86 s and a Form 144 62 s after acceptance (two filings, 2026-11-20). Run `oe follow --alert` through one full trading day (Monday 2026-11-23 or later) and record the delays.
- [ ] Optional: try one real Discord webhook (`OE_DISCORD_WEBHOOK_URL`).

## Releasing

1. Dry run (done 2026-12-11, repeat if the workflow changes): in GitHub Actions, run *Release binaries* (`.github/workflows/release.yml`) manually (`workflow_dispatch`) to verify all five target builds (`x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) and `SHA256SUMS.txt` as workflow artifacts without publishing a release.
2. In `Cargo.toml`, change `version = "0.1.0-dev"` to `version = "0.1.0"`; run `cargo check` so `Cargo.lock` follows.
3. In `CHANGELOG.md`, replace "(unreleased)" with the date.
4. Commit, then tag and push:

   ```powershell
   git tag -a v0.1.0 -m "v0.1.0"
   git push origin main --tags
   ```

5. Pushing a `vX.Y.Z` tag automatically runs *Release binaries*: it verifies the tag matches `[workspace.package].version` in `Cargo.toml`, builds and smoke-tests `oe` for Windows, macOS (Apple Silicon and Intel) and Linux (x86_64 and ARM64), writes `SHA256SUMS.txt`, and creates (or updates) the GitHub release with all archives attached. Edit the release notes to include the `CHANGELOG.md` section if needed.
6. Afterwards, set the version to `0.2.0-dev`.

## Not part of this release

- Publishing data: the data licence (ADR 0003) is undecided.
- Scanned House reports (OCR) and senators' reports.
- Any claim that an event predicts returns: the studies and models found none that survives their checks.
