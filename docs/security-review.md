# Security review: `oe serve`, the web app, the extension and the parsers

Reviewed 2026-12-08 (roadmap Phase 5, hardening). This is a code review done by the AI assistant, **not an outside audit**; the maintainer's own read is still welcome.

## In short

- **Verdict:** nothing serious found. Three low-severity weaknesses in `oe serve` were found and fixed. No parser crashed on broken input.
- **What you need to do:** nothing, if you run `oe serve` as documented. Read [What you should do](#what-you-should-do) if you change the Docker port setup or share your computer with other people.
- **Not covered yet:** coverage-guided fuzzing, and a review by someone outside the project.

## What is being protected

`oe serve` runs on your own computer and answers the web app, the browser extension and any tool you give the token to. The filings it holds are public. What is private:

- **what you search for** (names, companies, watchlists), and
- **the token**, which opens the whole API.

The aim is that only you (your browser on the app's own page, your extension, your tools with the token) can use the API, and that **no website you happen to visit can**, even though it runs in the same browser.

### Who this review defends against

| Who | Can they use the API? | Why not |
|---|---|---|
| A website you visit | No | It is a different origin, so `oe serve` refuses it and the browser will not let it read answers |
| A website that points its own domain name at 127.0.0.1 ("DNS rebinding") | No | `oe serve` answers only requests addressed to `127.0.0.1:<port>` or `localhost:<port>` |
| Another program's web page on a different local port (for example a dev server) | No (fixed in this review, see 2 below) | The session cookie no longer counts for it |
| A browser extension other than yours | Only with the token | Extensions never get the cookie; they must send the token |
| Another computer on your network | No | `oe serve` listens on 127.0.0.1 only |
| A program running as you on your computer | **Yes, out of scope** | It can read the token file like any of your files |

## What was fixed

Severity: **Low** means the weakness needed something already running on your computer and could not expose your data.

| # | Problem | Who could use it | What could happen | Severity | Fix |
|---|---|---|---|---|---|
| 1 | Slow requests never timed out. The 10-second limit applied to each read, so a client sending one byte every few seconds was never cut off. | A program on your computer | It could tie up all 8 workers and stop the API. Nothing could be read. | Low | The whole request must now arrive within 15 seconds. |
| 2 | The session cookie worked from other local ports. Browsers send a `127.0.0.1` cookie to every port, and treat other ports on the same host as the "same site". | A web page served by another local program | It could make your browser send a request to `oe serve` as you. It could **not read the answer**. | Low | The cookie is refused when the browser says the request came from another port or site (`Sec-Fetch-Site: same-site` or `cross-site`). The token still works there. |
| 3 | Repeated security headers were accepted. With two `Host` lines (or `Origin`, `Authorization`, `Cookie`, `Content-Length`, `Content-Type`, `Sec-Fetch-Site`), the checks read the first, and a proxy in front could read the second. | Only someone placing a proxy in front of `oe serve` (not a supported setup) | The checks and the proxy could disagree about the request. | Low | A request that repeats any of these headers is refused (400). |

Each fix has a test in `crates/oe-cli/src/serve/mod.rs`:

- `a_client_that_drips_bytes_cannot_hold_a_worker_past_the_deadline`
- `the_cookie_is_refused_when_the_browser_says_the_request_is_from_another_port_or_site`
- `a_repeated_security_header_is_refused_but_other_repeats_are_kept`

## What was checked and found sound

| Protection | What it stops | How | Code |
|---|---|---|---|
| Listens on 127.0.0.1 only | Other computers reaching the API | Binds to loopback. `--container` runs only inside Docker or Podman, and compose publishes the port on 127.0.0.1 | `serve/mod.rs` |
| `Host` check | Websites that point their own domain at your computer | Only `127.0.0.1:<port>` and `localhost:<port>` are answered | `auth::check` |
| `Origin` check | Websites calling the API from your browser | Only the app itself, well-formed extension ids and origins you add with `--allow-origin` are allowed | `auth::check`, `origin_allowed` |
| The token | Guessing or leaking the key to the API | 64 random hex characters from the operating system, compared in constant time, never written to the log; the file is readable only by you on Linux and macOS | `auth.rs` |
| The session cookie | Websites riding on your login | A random value made new on every start, never the token; `HttpOnly` (scripts cannot read it) and `SameSite=Strict` | `auth.rs` |
| The login link | Reuse of an old or copied link | Each code works once, and at most 16 are live; the code is never written to the log | `auth::app_response` |
| App file serving | Reading files outside the web app folder | Paths with `..`, `\`, `:` or empty parts are refused, and the resolved file must lie inside the folder; at most 25 MB | `http::app_file` |
| Page security headers | Injected scripts, framing the app inside another site, content-type tricks, caching | Scripts and styles only from the app's own files; no framing; `nosniff`; `no-referrer`; `no-store` | `serve/mod.rs`, `http.rs` |
| Size limits | Very large requests | Headers up to 16 KB, body up to 4 KB (64 KB for `POST /v1/match` and `POST /v1/watchlist/new`), names up to 200 characters; POST must be JSON; chunked bodies refused | `http.rs`, `handlers.rs` |
| Database queries | SQL injection | Values are sent as parameters, never pasted into the SQL; `%` and `_` in search text are escaped. **Sampled:** the queries the API reaches were read, not every statement in `oe-store` | `oe-store` |
| Web app and extension pages | Script injection through filing text | Text is only ever set as text (no `innerHTML`, `eval` or `document.write`); links are allowed only to sec.gov and disclosures-clerk.house.gov | `web/`, `extension/` |
| Extension permissions | The extension reading or changing websites unasked | `storage`, `contextMenus`, `activeTab`, `scripting`, and optional per-site host permission only when you enable always-on highlighting; it talks only to 127.0.0.1 and localhost, and sends candidate names/tickers (never full page text) | `extension/static/manifest.json`, `scan.ts`, `text.ts` |
| Logs | Your searches ending up in log files | Only method, path (first 40 characters), status and time are logged, never a query or a body | `serve::log` |

## Parsers on broken input

**Why it matters:** if a reader crashes on one malformed filing, a day's download or a live `oe follow` stops.

**What the test does:** `crates/oe-cli/tests/broken_input.rs` takes every fixture and damages it in fixed, repeatable ways: cut short, bytes changed, a piece removed, repeated or swapped, markup characters inserted. It feeds each damaged copy to:

- the Form 3/4/5, Form 144, Schedule 13D/G and Item 408 readers,
- the EDGAR readers (JSON, Atom feed, SGML headers, daily indexes, full submissions, XBRL frames, cover pages),
- the ZIP reader and the House report PDF reader.

It also sends JSON, XML and HTML nested 200,000 levels deep on a small (512 KB) stack, to catch readers that recurse once per level.

**Result:** no crash, hang or stack overflow. This held both in the normal run (40 damaged copies per fixture, part of `cargo test`) and in a longer run of 3,000 copies per fixture.

To run the longer version yourself (about 5 s):

```
OE_MUTATIONS=3000 cargo test --release -p oe-cli --test broken_input
```

**Limits of this test:**

- It damages known-good files at random. It is not coverage-guided fuzzing, which steers inputs towards code not yet reached and finds more. `cargo-fuzz` needs a nightly compiler and libFuzzer, which is awkward on Windows; a run on Linux before v1.0 is worth doing.
- The PDF test uses a small hand-made PDF, since real House reports may not be stored in the repository. `lopdf`, the PDF library, is outside this project's control; the test only shows that this reader survives these inputs.

## What you should do

- **Keep the Docker port on 127.0.0.1.** `docker/compose.yaml` already does this. Publishing it any other way (for example `-p 8730:8730`) puts the API on your network. The token and the `Host` check still apply, but this is not a supported setup.
- **Treat `data/serve/token.txt` like a password.** On Windows the file takes the permissions of its folder under your user profile; it is not locked down further. Anyone who can read your files can read it.
- **To change the token**, run `oe serve --new-token`.
- **Do not put a proxy in front of `oe serve`** or expose it to the internet; it is designed for one person on one computer.

## Not covered by this review

- **A program running as you on your computer.** It can read the token file and the browser's cookies; no local web server can defend against that.
- **Traffic on the loopback interface.** It is plain HTTP, since it never leaves the computer. A program able to capture loopback traffic already falls under the point above.
- **Dependencies.** Not reviewed by hand; CI runs `cargo audit` and `npm audit` on every change.
- **Store listings for the extension.** None exist yet, so store policies were not checked.
- **An outside audit.** Not done.
