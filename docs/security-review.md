# Security review: `oe serve`, the web app, the extension and the parsers

Done 2026-12-08 (roadmap Phase 5, hardening). A review of the code by Claude, not an outside audit; the maintainer's own read is still welcome. Scope: what a program or web page on the same computer (or, in the container, the same Docker network) can do to `oe serve`, and what a malformed filing can do to the readers.

## What `oe serve` protects

The database holds public filings, but a lookup shows what the user searched for and the token opens the whole API. So the aim: only the user's own browser, the user's own extension and tools holding the token can ask; no web page the user happens to visit can.

## Checked and found sound

| Area | How it works | Where |
|---|---|---|
| Listening address | 127.0.0.1 only; `--container` refuses to run outside Docker/Podman and compose publishes the port on 127.0.0.1 | `serve/mod.rs` |
| DNS rebinding | `Host` must be `127.0.0.1:<port>` or `localhost:<port>` | `auth::check` |
| Cross-origin pages | `Origin` refused unless it is the app's own, a browser extension (well-formed id) or listed with `--allow-origin`; CORS headers only for those | `auth::check`, `origin_allowed` |
| Token | 64 hex from the OS CSPRNG (`getrandom`), file mode 0600 on Unix, compared in constant time; never logged | `auth.rs` |
| Cookie | `oe_session` is a per-run random value, never the token; `HttpOnly; SameSite=Strict`; counts only for the app's own origin | `auth.rs` |
| Login link | single-use code, 32 hex, at most 16 live codes, consumed on use; the query string is never logged | `auth::app_response` |
| Static files | decoded path, no `..`, `\`, `:` or empty segments, canonicalised inside the app folder, at most 25 MB | `http::app_file` |
| Page headers | CSP `default-src 'self'` with no inline script or style, `frame-ancestors 'none'`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, `nosniff`, `Cache-Control: no-store` | `serve/mod.rs`, `http.rs` |
| Input limits | head 16 KB, body 4 KB, names 200 characters, `Content-Type` checked on POST, chunked bodies refused | `http.rs`, `handlers.rs` |
| SQL | the lookup, event-filter and company queries reached from the API use bound parameters and the free-text filters escape `%` and `_` (sampled; every statement in `oe-store` was not read) | `oe-store` |
| Web app | no `innerHTML`, `eval` or `document.write` in `web/src` or `extension/src`; links only through `safeUrl` (sec.gov, disclosures-clerk.house.gov) | `web/`, `extension/` |
| Extension | permissions `storage` and `contextMenus` only; host permission 127.0.0.1 and localhost only; no content scripts; its own CSP; the token goes only to a checked local address | `extension/static/manifest.json`, `text.ts` |
| Logs | method, path (40 characters), status and time only | `serve::log` |

## Found and fixed in this change

1. **A slow client could hold a worker for ever.** The 10-second limit applied to each read, so a client sending one byte every few seconds never timed out; eight such connections stop the API. Fix: the whole request (head and body) must arrive within 15 seconds (`http::read_request`). Test: `a_client_that_drips_bytes_cannot_hold_a_worker_past_the_deadline`.
2. **The cookie was usable from another local port.** A browser sends a `127.0.0.1` cookie to every port, and `SameSite=Strict` treats another port on the same host as "same site". A page served by another local program could therefore make the browser send the session cookie to `oe serve` (a no-CORS GET carries no `Origin`). It could not read the answer, but it could trigger a request. Fix: the cookie counts only when `Sec-Fetch-Site` is absent (a tool), `same-origin` (the app) or `none` (typed address); `same-site` and `cross-site` fall back to needing the bearer token. Test: `the_cookie_is_refused_when_the_browser_says_the_request_is_from_another_port_or_site`.
3. **Repeated security headers.** With two `Host`, `Origin`, `Authorization`, `Cookie`, `Content-Length`, `Content-Type` or `Sec-Fetch-Site` lines the checks read the first one while another reader could read the other. Fix: a repeat of any of these is a 400 (`http::parse_head`). Test: `a_repeated_security_header_is_refused_but_other_repeats_are_kept`.

## Parsers on broken input

`crates/oe-cli/tests/broken_input.rs` damages every fixture (cut off, bytes changed, a piece removed, repeated or swapped, markup characters inserted; seeded, so a failure repeats) and feeds it to the Form 3/4/5, Form 144, Schedule 13D/G and Item 408 readers, the EDGAR readers (JSON, Atom, SGML headers, indexes, full submissions, frames, cover pages), the ZIP reader and the House report PDF reader. It also nests 200,000 levels deep on a 512 KB stack (JSON, XML, HTML). Result: no panic, hang or stack overflow in the default run (40 mutations per fixture, part of `cargo test`) or in a 3,000-per-fixture run (`OE_MUTATIONS=3000 cargo test --release -p oe-cli --test broken_input`, 5 s). `lopdf` (the PDF library) is a dependency this project does not control; the test only shows the reader survives these inputs.

## Not covered, and known limits

- **Real fuzzing.** This is seeded mutation, not coverage-guided fuzzing (`cargo-fuzz` needs a nightly compiler and a libFuzzer build, which is awkward on this Windows machine and adds a tool to the project). Worth a longer run on a Linux machine before v1.0.
- **The token file on Windows** inherits the folder's permissions (`data/serve/` under the user's profile); the 0600 mode applies on Unix only. Anyone who can read the user's files can read the token.
- **Other programs of the same user** can read `data/serve/token.txt` and the session cookie; a local malicious program running as the user is out of scope.
- **Plain HTTP on loopback.** No TLS; a program with raw access to the loopback interface could read traffic. Same trust boundary as above.
- **Docker.** In the container the process listens on all of its interfaces; the compose file publishes the port on 127.0.0.1 only. Someone who publishes the port differently (`-p 8730:8730`) exposes the API to the network; it still needs the token and a matching `Host`, but compose is the supported way.
- **Dependencies.** CI already runs `cargo audit` and `npm audit`.
- **The extension in a store.** Not reviewed for store policies; no store listing exists yet.
