# Ownership Engine Local HTTP API (`/v1`)

Status: **Frozen for v1.0** (verified automatically against `oe serve` by `cargo test -p oe-cli`).

This document specifies every `/v1` endpoint, query parameter, request body, response field, and error served by `oe serve` (`crates/oe-cli/src/serve/`). Breaking changes (removing or renaming an endpoint, removing or renaming a response field, or changing an existing field's type) require a new prefix (`/v2`). Additive fields that keep existing clients working are allowed.

## Transport, Addressing, and Security

- **Protocol:** Plain HTTP/1.1 (`Connection: close`, one request per TCP connection, 8 worker threads, 10 s read/write timeout).
- **Address:** Binds `127.0.0.1:8730` by default (`--port <1..65535>`). With `--container` (allowed only inside a Docker or Podman container), binds `0.0.0.0` while `docker/compose.yaml` publishes port `8730` on `127.0.0.1` only.
- **`Host` header (required):** Must equal `127.0.0.1:<port>` or `localhost:<port>` (case-insensitive). Missing or other hosts return `403`.
- **`Origin` and CORS:**
  - Requests with no `Origin`, or whose `Origin` is `http://127.0.0.1:<port>` or `http://localhost:<port>`, are treated as same-origin and receive no CORS headers.
  - Browser extension origins (`chrome-extension://<32 chars a-p>` or `moz-extension://<uuid>`) and local dev origins passed via `--allow-origin http://localhost:<port>` or `http://127.0.0.1:<port>` are allowed and receive `Access-Control-Allow-Origin: <origin>` and `Vary: Origin`.
  - Any other `Origin` returns `403`.
  - `OPTIONS /v1/*` from an allowed cross-origin returns `204 No Content` with `Access-Control-Allow-Methods: GET, POST`, `Access-Control-Allow-Headers: Authorization, Content-Type`, and `Access-Control-Max-Age: 600`. `OPTIONS` without an allowed `Origin` returns `400`.
- **Authentication:** Every `/v1/*` endpoint except `GET /v1/health` requires one of:
  1. `Authorization: Bearer <token>`, where `<token>` is the 64-character hex token in `data/serve/token.txt` (compared in constant time).
  2. Cookie `oe_session=<64-hex>` set by `GET /login?code=<32-hex>`, accepted **only** on same-origin requests (never from extensions or cross-origin dev servers; a request whose `Sec-Fetch-Site` is `same-site` or `cross-site` does not count the cookie either). A repeated `Host`, `Origin`, `Authorization`, `Cookie`, `Content-Length`, `Content-Type` or `Sec-Fetch-Site` header is `400`; the whole request must arrive within 15 seconds.
- **Limits:**
  - Request headers: max `16384` bytes (`400` if exceeded).
  - Request body: max `4096` bytes (`65536` bytes for `POST /v1/match` and `POST /v1/watchlist/new`; `413` if exceeded). Chunked `Transfer-Encoding` is rejected with `400`; send `Content-Length`.
  - Static web-app files: max `25 MiB`.
- **Standard response headers:**
  - `X-Content-Type-Options: nosniff`
  - `Cache-Control: no-store` (except immutable `/assets/*` static web-app files)
  - `Content-Encoding: gzip` and `Vary: Accept-Encoding` on `200` JSON, CSV, HTML, JS, CSS, or SVG responses of at least `1024` bytes when `Accept-Encoding` permits `gzip` (respecting `q=0`).
- **In-memory cache:** Whole-ledger and slow endpoints noted below are cached in memory for 10 minutes (up to 256 entries / 64 MiB).
- **Privacy:** Server logs record only UTC timestamp, HTTP method, path (truncated to 40 chars), status code, and elapsed milliseconds. Query strings, headers, tokens, and `POST /v1/lookup`, `POST /v1/match` and `POST /v1/watchlist/new` bodies are never logged.

## Errors and Status Codes

Every `/v1/*` error returns JSON with `Content-Type: application/json; charset=utf-8`:

```json
{"error": "<human-readable message>"}
```

| Status | Reason | When returned |
| --- | --- | --- |
| `200` | OK | Successful JSON or CSV response. Note: several lookup endpoints return `200` with a null wrapper (`{"fund":null}`, `{"holders":null}`, `{"investor":null}`, `{"card":null}`, `{"profile":null}`, `{"family":null}`, `{"funds":null}`, `{"changes":null}`) or `{"symbol":null,"days":[]}` when no data exists for a valid ID. |
| `204` | No Content | Valid CORS `OPTIONS` preflight. |
| `303` | See Other | `GET /login?code=<valid>` redirects to `/` and sets `oe_session`. |
| `400` | Bad Request | Malformed HTTP/1.x request, bad percent-escape, chunked encoding, invalid/missing query parameters, invalid UTF-8 or JSON body, or `OPTIONS` without an allowed `Origin`. |
| `401` | Unauthorized | Missing or wrong Bearer token / session cookie on an authenticated `/v1/*` route. |
| `403` | Forbidden | Disallowed `Host` header, disallowed `Origin` header, or invalid/used `/login` code. |
| `404` | Not Found | Unknown `/v1/*` path (`"no such endpoint"`), missing resource on `/v1/company`, `/v1/app-link` (when `--no-app`), `/v1/studies/*.csv` (unrun study), `/v1/models/run`, or missing static file. |
| `405` | Method Not Allowed | Known `/v1/*` path called with the wrong HTTP method (or non-`GET` on web-app paths). |
| `413` | Payload Too Large | Request body exceeds `4096` bytes (`65536` for `POST /v1/match` and `POST /v1/watchlist/new`). |
| `415` | Unsupported Media Type | `POST /v1/lookup`, `POST /v1/match` or `POST /v1/watchlist/new` without `Content-Type: application/json`. |
| `500` | Internal Server Error | Database query failure (`"database error (see the oe serve window)"`) or recovered worker panic (`"internal server error"`). |
| `503` | Service Unavailable | `DATABASE_URL` not set or PostgreSQL unreachable. |

## Shared Object Shapes

### Receipt

```json
{
  "accession": "0000320193-26-000010",
  "url": "https://www.sec.gov/Archives/edgar/data/320193/000032019326000010/",
  "known_on": "2026-11-18",
  "filing_date_only": false
}
```

### Alert (elements of `/v1/events` `events[]`)

Fields: `key` (string), `rule_id` (string), `known_on` (`YYYY-MM-DD` or `null`), `issuer_cik` (integer or `null`), `issuer_name` (string or `null`), `ticker` (string or `null`), `headline` (string), `details` (`string[]`), `people` (`{cik, name, investor_id}[]`), `receipts` (`{accession, form, url}[]`), `text` (string), `amount_usd` (number or `null`), `percent` (number or `null`), and optional `buyers_by_day` (`[date, count][]`, omitted when empty).

### PersonCard (elements of `/v1/lookup` `candidates[]` and `/v1/investor/card` `card`)

Fields:
- `key` (string), `investor_id` (string or `null`), `investor_kind` (string or `null`), `redirected_from` (string or `null`), `linked_keys` (`string[]`, capped at 20), `linked_total` (integer), `display_name` (string), `kinds` (`string[]`), `other_names` (`string[]`), `filings` (integer), `first_on` (`YYYY-MM-DD` or `null`), `last_on` (`YYYY-MM-DD` or `null`), `exact` (boolean).
- `roles`: `{issuer_cik, issuer_name, ticker, director, officer, ten_percent_owner, other, titles, first_on, last_on, filings}[]`.
- `trades`: `{transaction_date, code, shares, price, value, issuer_name, ticker, receipt}[]` (`value` is `null` if amounts are implausible).
- `holdings` (13D/G): `{issuer_cik, issuer_name, class_title, submission_type, percent, receipt}[]`.
- `contests`: `{subject_name, form, receipt}[]`.
- `official` (`null` or object): `{bioguide, name, terms, committees: {name, title, as_of}[], reports, scanned_reports, first_filed, last_filed, recent_reports: {filed_on, doc_id, scanned, url}[], use_limits}`.
- `fund` (`null` or object, Form 13F summary): `{cik, latest_period, latest_filed_on, positions, value_usd}`.
- `relationships` (`null` or object): `{total, reports_for, reported_by, group_member, joint_filer, co_reporter, parent_name}`.

### FlowDay

`{day, buy_value, buys, sell_value, sells}`.

### ModelRun (elements of `/v1/models` `models[].latest_run` and `/v1/models/run`)

`{run_id, model_id, track, method, spec_sha256, ledger_date, price_end, train_start, train_end, lockbox_start, lockbox_end, lockbox_opened, survivors_only, no_live_edge, verdict, metrics, reliability, weights, ran_at}`.

### StudyFigure (elements of `/v1/studies` `run.figures[]` and `run.sensitivity[]`)

`{scenario, kind, grp, horizon, population, no_series, not_in_file, series_mismatch, series_unchecked, no_ticker, no_entry, too_recent, ended, delisted, measured, no_cell, median_m, m, share_beat, share, median_x, median_r, median_sector_m, sector_n, ended_median_r63, ended_r63_n, clusters, top_cluster_share, finding, concentrated}` (`m` and `share` are `null` or `[lo, hi, adj_lo, adj_hi]`).

---

## Endpoints

### `GET /v1/health`

- **Auth:** None (only unauthenticated `/v1` route).
- **Response (`200`):** `{"ok": true, "service": "ownership-engine", "version": "<semver>"}`.

### `GET /v1/app-link`

- **Auth:** Required.
- **Purpose:** Issues a fresh single-use `/login?code=<32-hex>` path for the browser extension to open the web app signed in.
- **Response (`200`):** `{"login": "/login?code=<32-hex>"}`.
- **Errors:** `404` when no web app is served (`--no-app` or missing `web/dist`).

### `GET /v1/status`

- **Auth:** Required. **Cached:** 10 minutes (warmed at startup).
- **Response (`200`):** `{filings, bulk_filings, transactions, transactions_known_now, form144_notices, schedule13_filings, contest_filings, trading_arrangements, earliest_accepted, latest_accepted, migrations}` (`earliest_accepted` and `latest_accepted` are nullable strings; `migrations` is `string[]`).

### `GET /v1/sources`

- **Auth:** Required. **Cached:** 10 minutes (warmed at startup). Added 2026-12-11 (additive).
- **Purpose:** Data health: how recent each source is and whether each derived view was built after its newest input. The same figures as `oe data-health`.
- **Response (`200`):** `{today, checked_at, sources: SourceHealth[], builds: BuildHealth[]}`. `today` is the US Eastern date; `checked_at` is UTC `YYYY-MM-DDTHH:MM:SSZ`.
  - `SourceHealth`: `{key, label, rows, earliest, latest, loaded_at, expect_days, state, days_behind, detail, lag, coverage}`. `key` is one of `form345`, `form144`, `schedule13`, `proxy`, `item408`, `form13f`, `nport`, `house`, `lobbying`, `contracts` (added 2026-12-21), `prices`. `earliest`/`latest` are the US Eastern dates the oldest and newest item became public (nullable); `loaded_at` is when the newest item was loaded (UTC, nullable). `state` is `current` (newest item at most `expect_days` old), `behind`, or `empty`; `days_behind` is a nullable integer. `detail` is a nullable string (for example the latest 13F quarter); `lag` and `coverage` describe the source in words.
  - `BuildHealth`: `{key, label, built_at, newest_input, outdated, command}`. `key` is `events`, `registry` or `outcomes`; `built_at` and `newest_input` are nullable UTC texts; `outdated` is `true` when the view was built before its newest input was loaded (or never built while there is input); `command` rebuilds it.

### `GET /v1/flow`

- **Auth:** Required. **Cached:** 10 minutes (warmed at startup).
- **Response (`200`):** `{"days": FlowDay[], "implausible_rows_left_out": integer}`.

### `POST /v1/lookup`

- **Auth:** Required.
- **Headers:** `Content-Type: application/json` required (`415` otherwise).
- **Request body:** `{"name": "<1 to 200 characters>"}` (max 4 KB; `400` if not UTF-8, invalid JSON, missing `name`, empty/whitespace, or > 200 chars).
- **Response (`200`):**
  - When the input has no full word: `{"result": "needs_a_name", "message": "...", "candidates": []}`.
  - Otherwise: `{"result": "found", "count": integer, "message": string, "candidates": PersonCard[]}` (at most 10 candidates returned; `count` may exceed `candidates.length` for broad single-word matches).

### `POST /v1/match`

Used by the browser extension's "find on this page". Names and tickers found on a web page are matched against the people index and the company directory. Only clear matches come back: a name that fits several investors, or none, and a ticker that belongs to two companies, are left out. A name needs at least two full words (one word or initials never label a stranger). The page itself never reaches the server, only the candidate words; the body is never logged.

- **Auth:** Required.
- **Headers:** `Content-Type: application/json` required (`415` otherwise).
- **Request body:** `{"names": string[], "tickers": string[]}` (max 64 KB; each list at most 300 entries, each name at most 200 characters; at least one entry in all; `400` otherwise).
- **Response (`200`):** `{"people": {"text": string, "card": PersonCard}[], "companies": {"ticker": string, "cik": integer, "name": string}[]}`. `text` is the name exactly as sent.

### `POST /v1/watchlist/new`

- **Auth:** Required. Never cached. Added 2026-12-25 (additive). It only reads: the caller keeps the markers.
- **Purpose:** The filings loaded for each pinned company or investor since the caller last marked it as seen, whether or not an event rule fired. Filings are found by number (CIK, or Bioguide id for House reports), never by name.
- **Headers:** `Content-Type: application/json` required (`415` otherwise).
- **Request body:** `{"items": Pin[]}`, 1 to 8 pins, max 64 KB; `400` for anything malformed. `Pin`: `{key, kind, cik, id, since, seen}`. `key` is the caller's own and comes back unchanged. `kind` is `company` (with `cik`) or `investor` (with `id`: a registry id, `cik:<n>` or `bioguide:<id>`). `since` is the `read_at` of the answer last marked as seen, or absent for a pin never marked (then: filings public in the last 30 days). `seen` is that answer's `recent` for the pin (at most 300).
- **Marking as seen:** keep `read_at` and the pin's `recent`, both from the answer that was shown, never the time of the click. The next answer lists everything loaded since 24 hours before `since` except the filings in `seen`. A filing's load time is the start of its batch, which can commit after a read; the 24 hours cover that, and `seen` keeps already shown filings out.
- **Response (`200`):** `{read_at, newest, items}`. `newest`: the newest filing date loaded per kind, `{ownership, form144, schedule13, contest, house}`, each `null` when none is loaded. `items`, one per pin in order: `{key, checked, problem, files_13f, any_loaded, first_look, total, rows, recent, markable}`.
  - `checked`: what was looked at: `ownership` (Forms 3/4/5), `form144`, `schedule13` (13D and 13G), `schedule13d` (13D only: a 13G gives no holder number), `contest`, `house`. Empty: the pin is not covered, which is not the same as nothing new.
  - `problem`: `null`, `no_number` (known by name only), `unknown_id` (no longer in the registry) or `no_house_reports` (a member with no House report loaded, such as a senator).
  - `files_13f`: the investor files 13F reports, which this endpoint does not list. `any_loaded`: at least one filing of the kinds looked at is loaded, of any age. `first_look`: no `since` was sent.
  - `total`: new filings; `rows` holds the newest 300. `markable` is false when `rows` or `recent` would be cut short; do not mark such a pin.
  - Filings public more than 90 days before the read are left out, unless they became public after `since`.
  - `rows`, newest first: `{id, kind, form, amendment, public_on, filing_date_only, url, issuer_cik, issuer_name, ticker, who, trades, notices, percent, shares, house, read}`. `id` is the accession number, or a House report's document id. `kind` is `ownership`, `form144`, `schedule13`, `contest` or `house`. `who` names the filers as filed.
  - `trades` (Forms 3/4/5), rows of one code added up as filed: `{code, derivative, acquired_disposed, rows, shares, price_min, price_max, price_missing, first_trade, last_trade}`. `shares` is `null` when a row states none. `notices` (Form 144): `{class_title, units}[]`. `percent` and `shares` (13D/G): the largest one reporting person states.
  - `house`: `{tx_type, asset, amount, tx_date, owner}[]`, as in `GET /v1/officials/trades`. `read` is false for a House report whose lines were not read (scanned, or not yet).

### `GET /v1/events`

- **Auth:** Required.
- **Query parameters (all optional; unknown parameters return `400`):**
  - `since`, `until`: `YYYY-MM-DD` (inclusive).
  - `rule`: lowercase letters, digits, `.`, `_`, `@`, max 60 chars (e.g. `insider.cluster_buy` or `insider.cluster_buy@1`).
  - `ticker`: ASCII alphanumeric, `.`, `-`, max 12 chars.
  - `cik`: integer issuer CIK.
  - `investor`: registry investor ID (max 200 chars, no control chars; redirects resolved server-side).
  - `min_amount`: finite number (USD).
  - `q`: text search over headline/company name, max 100 chars.
  - `limit`: integer `1..=500` (default `50`).
  - `offset`: integer `0..=1000000` (default `0`).
  - `sort`: `newest` (default: newest first, then largest) or `largest` (largest dollar amount first, events without an amount last, then newest); `400` otherwise.
- **Response (`200`):** `{"total": integer, "limit": integer, "offset": integer, "built_at": string|null, "events": Alert[]}`.

### `GET /v1/events/counts`

- **Auth:** Required. **Cached:** 10 minutes.
- **Response (`200`):** `{"counts": {day, rule_id, events}[]}`.

### `GET /v1/insider-trades`

- **Auth:** Required. **Cached:** 10 minutes. Added 2026-12-20 (additive).
- **Purpose:** The market-wide list of open-market insider trades: Form 3/4/5 non-derivative purchases (code `P`, not disposed) and sales (code `S`, not acquired) as the ledger holds them now (an amended row once), one row per filing, reporting owner and code, with shares summed and the value-weighted average price. Trades dated after their filing or more than a year before it are left out; amounts that cannot be real (see `oe_core::plausible_amounts`) are not added to `value`. It lists what was filed; it is not a recommendation.
- **Query parameters (all optional):**
  - `since`, `until`: filing date (US Eastern), `YYYY-MM-DD`; `since` defaults to 30 days ago; `400` for a bad date.
  - `side`: `buy`, `sell` or `both` (default).
  - `role`: comma-separated list of `ceo`, `cfo`, `officer`, `director`, `ten_percent`; a row matches when any owner of the filing is in any of them. `ceo` and `cfo` come from the words of the officer title (`CEO`, `chief executive`, `principal executive`; `CFO`, `chief financial`, `principal financial`).
  - `min_value`, `max_value`: dollars, 0 or more. Rows without a plausible value, and suspect rows, never pass a value filter.
  - `ticker` (as filed), `cik` (company CIK).
  - `exclude_plan`: `1` leaves out rows the filing marks as a Rule 10b5-1 plan trade.
  - `sort`: `value` (default, largest first, rows without a value and suspect rows last), `filed` (newest first) or `pct_change` (largest change of the holding first).
  - `limit` (1 to 200, default 50), `offset` (0 to 1,000,000). Unknown parameters give `400`.
- **Response (`200`):** `{total, limit, offset, since, trades: {accession, filed, first_trade, last_trade, issuer_cik, issuer_name, ticker, owner_cik, owner_name, investor_id, director, officer, ten_percent_owner, other, title, roles, code, shares, avg_price, value, shares_after, pct_change, plan, amended, suspect, suspect_reason, owners: {cik, name, investor_id, director, officer, ten_percent_owner, other, title, roles}[], receipt}[]}`.
  - `filed` is the US Eastern date the SEC accepted the filing. `code` is `P` or `S`. `roles` lists the groups above the insider belongs to. `avg_price` and `value` are null when no row of the group has a plausible amount.
  - `pct_change`: percent of the holding before the trade (buy: shares / (after - shares); sale: shares / (after + shares)); null for a first purchase, a missing figure, or a filing that mixes direct and indirect holdings.
  - `suspect`: true when the filing's figures are probably a typo; `suspect_reason` says why (null otherwise), checked in this order: `shares_over_outstanding` (the shares traded exceed the company's latest known shares-outstanding count, `issuer_shares`, newest quarter on or before the filing date, or the shares owned after exceed 1.5 times it); `implausible_rows` (value of $10 million or more while some of the filing's rows were left out of the value as impossible amounts); `price_far_from_company` (value of $10 million or more and, with at least 3 other priced open-market buy or sale rows of the same company from other filings accepted in the 365 days before, the average price is over 5 times or under 0.2 times their median); `price_far_from_market` (value of $10 million or more, the company has a price series in the local price file (`oe prices-import`) that passed its own check (for rows of $100 million or more also one marked `mismatch`, where the company's filed prices disagree with the market), and the close on or up to 7 calendar days before the last trade day is over 3 times above or below the average price; the file's adjusted close is used, so a stock split inside the year can raise a false mark; never applies when no price file is loaded); `unverifiable_size` (value over $1 billion and none of the checks had anything to compare with: no share count, fewer than 3 comparison prices, no market close). A suspect row is still listed with its `value`, but that value is left out of `sort=value`, `min_value` and `max_value` (it sorts as having no value).
  - `plan`: `true` when a row ticks the Rule 10b5-1 box, `false` when the filing has the box and it is not ticked, null when the filing does not say (the box exists from April 2023). `amended` is true when a row replaced an earlier filing's row. `owners` lists every reporting owner of the filing, the headline owner (the top-level `owner_cik`, `owner_name`, ...) first. The CSV joins their names with `; ` in `insider` and counts them in `reporting_owners`. `investor_id` is the registry id of the owner's CIK, or null.

### `GET /v1/insider-trades.csv`

- **Auth:** Required. Not cached. Added 2026-12-20 (additive).
- **Query parameters:** as `GET /v1/insider-trades`, except `limit` is 1 to 10,000 (default 10,000).
- **Response (`200`):** `text/csv; charset=utf-8` with `Content-Disposition: attachment; filename="insider-trades.csv"`. Cells that start with `=`, `+`, `-` or `@` get a `'` in front so a spreadsheet does not run them as formulas; cells with a comma, quote or line break are quoted.
  - Columns: `filed,first_trade,last_trade,ticker,company,issuer_cik,insider,owner_cik,roles,title,side,shares,avg_price,value_usd,shares_after,pct_of_holding,plan_10b5_1,amended,suspect,suspect_reason,reporting_owners,accession`.

### `GET /v1/company`

- **Auth:** Required.
- **Query parameters:** `cik` (required, positive integer; `400` otherwise).
- **Response (`200`):** `{cik, name, ticker, former_names: {name, from, to}[], filings, first_on, last_on, insiders: {owner_cik, name, director, officer, ten_percent_owner, other, titles, first_on, last_on, filings}[], trades: {transaction_date, code, owner_name, shares, price, value, receipt}[], flow: {days: FlowDay[], implausible_rows_left_out}}`.
- **Errors:** `404` when no company record exists for `cik`.

### `GET /v1/company/as-of`

- **Auth:** Required. Not cached. Added 2026-12-11 (additive).
- **Purpose:** Then vs. now. The company's Form 3/4/5 rows dated in the year up to `date`, and its structured Schedule 13D/G stakes (from `2024-12-23`), as the public could see them at the end of that US Eastern day (accepted before it, not yet superseded by an amendment accepted before it: the ledger function `insider_transaction_as_of`), set against what is known about the same day today. The same answer as `oe as-of`.
- **Query parameters:** `cik` (required, positive integer), `date` (required, `YYYY-MM-DD`, 2001-01-01 or later; `400` otherwise, and `400` when it is after today in US Eastern time).
- **Response (`200`):** `{cik, as_of, window_from, cutoff, then_total, then: AsOfRow[], late_total, late: AsOfRow[], corrections_total, corrections: {before: AsOfRow, after: AsOfRow, changed: string[]}[], restated_unchanged, holdings_total, holdings: {owner_cik, owner_name, direct_indirect, then: HoldingPoint | null, now: HoldingPoint | null}[], holdings_same, held_back_total, held_back: {amendment: Receipt, original_accession, outcome, reason}[], stakes, list_cap}`.
  - `window_from` is the first trade date covered; `cutoff` is the end of the day in US Eastern time written as UTC (`YYYY-MM-DDTHH:MM:SSZ`): rows accepted before it were public then.
  - `AsOfRow`: `{id, accession, row, owner_cik, owner_name, derivative, transaction_date, code, shares, price, acquired_disposed, shares_after, direct_indirect, form_type, known_at, receipt}`; `known_at` is the SEC acceptance time in UTC (for bulk-loaded filings 23:59:59 US Eastern of the filing date, with `receipt.filing_date_only` true); `owner_name`, `shares`, `price`, `acquired_disposed`, `shares_after`, `direct_indirect` are nullable.
  - `late`: rows dated on or before the day that became public after it and are not corrections, longest wait first. `corrections`: a version public on the day and the version standing today, with the changed fields (`transaction_date`, `code`, `shares`, `price`, `acquired_disposed`, `shares_after`, `direct_indirect`, `derivative`; numbers within 0.006 count as equal), including rows whose old date lay outside the window. `restated_unchanged` counts rows an amendment repeated with the same values.
  - `holdings`: each insider's latest non-derivative `shares_after` dated on or before the day, per direct/indirect, then and now; listed only when they differ (`holdings_same` counts the rest). `HoldingPoint`: `{shares, transaction_date, receipt}`.
  - `held_back`: amendments accepted after the day that the ledger did not apply (`outcome` `held_back` or `ambiguous`) with the linker's `reason`.
  - `stakes`: `{coverage_from, then_total, then: StakePoint[], exited_then, changes_total, changes: StakeChange[], unchanged, undated_after}` (additive 2026-12-24). Structured XML Schedule 13D/G filings start at `coverage_from` (`2024-12-23`); joint filers on one filing are collapsed to one stake using the largest stated percentage and share count. `StakePoint`: `{holder_name, holder_cik, reporting_persons, submission_type, schedule, class_title, event_date, shares, percent, days_after_event, receipt}` (`holder_cik`, `event_date`, `shares`, `percent`, `days_after_event` are nullable). `StakeChange`: `{holder_name, holder_cik, kind, then: StakePoint | null, now: StakePoint}` with `kind` `new`, `exited` (below 5%) or `changed`, for events dated on or before `as_of` that were accepted after it; `undated_after` counts later 13D/G filings with no `event_date` (left out rather than guessed).
  - Each list holds at most `list_cap` (200) entries; the `*_total` fields count all.

### `GET /v1/company/private-raises`

- **Auth:** Required. Not cached. Added 2026-12-20 (additive).
- **Purpose:** The private offerings a company (as issuer) filed a Form D or Form D/A for (ADR 0019), each as last stated: all statements of one offering share the SEC file number, and the latest one filed on or before `as_of` is shown. Facts as filed (the SEC data set is "as filed" and not guaranteed accurate); the receipt opens the filing.
- **Query parameters:** `cik` (required, positive integer), `as_of` (optional `YYYY-MM-DD`, 2008-01-01 or later: what was known on that day; `400` otherwise).
- **Response (`200`):** `{cik, offerings_total, offerings: PrivateOffering[], years: {year, offerings, amount_sold, amount_offered}[]}`. `offerings` is newest first by the offering's first Form D, at most 50; `years` covers every offering, bucketed by the year of its first Form D (`amount_sold` and `amount_offered` are sums of the latest statements; an indefinite offering counts nothing toward `amount_offered`).
  - `PrivateOffering`: `{accession, url, file_number, filed_on, first_filed_on, statements, submission_type, issuer_name, entity_type, industry_group, fund_type, exemptions, first_sale_on, total_offering, total_offering_indefinite, amount_sold, remaining, remaining_indefinite, investors, minimum_investment, related}`. `filed_on` is the latest statement's filing date (`known_on`), `statements` counts the Form D and its amendments. `exemptions` are as filed (`06b` = Rule 506(b), `06c` = Rule 506(c), `04` = Rule 504, `3C` and `3C.7` = Investment Company Act exclusions). Amounts are dollars, `null` when not filed. `related`: `{name, relationships, clarification, investor_id}[]`, the related persons of that statement (executive officers, directors, promoters); `investor_id` is set when the registry tied the name to an investor (rule `registry.form_d_related@1`), else `null`. No address or phone number is stored.

### `GET /v1/company/washington`

- **Auth:** Required. Cached 10 minutes. Added 2026-12-21 (additive).
- **Purpose:** A company's lobbying reports (Lobbying Disclosure Act, from LDA.gov) and federal contract obligations (from USAspending.gov), as separate facts (ADR 0020). Nothing here ties a trade to a contract or a report; no score and no ranking. An unknown or unmatched company gives status `not_loaded` or `none_found`, not an error. A name is matched exactly, so a company lobbying or contracting under another name is missed: say "none found under this name", never "none".
- **Query parameters:** `cik` (required, positive integer; no other parameter; `400` otherwise).
- **Response (`200`):** `{cik, note, lobbying, contracts}`. `note` says the records are separate.
  - `lobbying`: `{status, periods, accessed_on, quarters, issues, firms, latest, client_names, reports_total, notice}`. `status` is `not_loaded` (no period read in full), `none_found` or `found`. `periods`: `{year, quarter, read_on}[]`, the periods read in full after their reports were due (the 20th of the month after the quarter); figures use only those. `accessed_on` is the latest day reports were read. `quarters`: one per loaded period, oldest first, `{year, quarter, own, firms, total, basis, own_reports, firm_reports, reports_without_amount}`. `own` is what the company itself spent (`expenses`, which already includes what it pays outside firms) and `firms` the outside firms' `income`; `total` is `own` when there is one, else `firms`, and `basis` (`own`, `firms` or `none`) says which; the two are never added. A missing amount (`null`) means under $5,000 or none reported, not zero. Each figure uses the latest report posted for the same registrant, client, year and period; registrations are not reports. `issues`: the most reported issue areas `{code, name, reports}` (at most 8). `firms`: outside firms `{name, reports, income}` (at most 10). `latest`: the newest posted current reports (at most 15) `{uuid, url, filing_type, year, quarter, posted_on, registrant, client, own, amount, lobbyists, covered_positions, issues}`; `posted_on` is `known_on`, `covered_positions` how many named lobbyists state a former government position. `client_names` are the names the company was found under. `reports_total` counts current reports in loaded periods. `notice` is the statement LDA.gov's terms require.
  - `contracts`: `{status, fetched_on, years, agencies, recipients, notice}`. `status` is `not_loaded` (no full run yet), `none_found` or `found`. `fetched_on` is the oldest day the shown figures were fetched: they are today's totals on that day and revised by the source. `years`: `{fiscal_year, amount, unfinished}[]` (the US fiscal year starts on 1 October; `unfinished` marks the year that was not over when fetched), contract awards only (no grants, loans or umbrella vehicles), from FY2008. `agencies`: `{name, amount}[]` over all years, the largest of each matched recipient's top ten. `recipients`: `{name, uei, level, url}[]` matched under this name and confirmed on the reviewed list `registry/contract-recipients.tsv` (`P` a parent with its subsidiaries, `R` neither).
- **Errors:** `400` for a bad or extra parameter.

### `GET /v1/votes/company`

- **Auth:** Required. Cached 10 minutes. Added 2026-12-22 (additive).
- **Purpose:** How funds and institutional managers voted at one company's shareholder meetings, from Form N-PX (ADR 0021). Facts as filed; no grade and no judgement of a vote.
- **Query parameters:** `cik` (required, positive integer); at most one of `season` (the year of the 30 June that ends it, `2000`-`2099`) or `meeting` (`YYYY-MM-DD`, one meeting with all its matters). Without either, the latest season that has at least a tenth as many reports as the fullest one. `400` otherwise.
- **Response (`200`):** `{cik, name, note, coverage, seasons, season, meetings}`. `note` says what the figures are. `coverage`: `{season, fund_reports, manager_reports, last_filed}[]`, what is loaded in all, per season. `seasons` are those with votes for this company; `season` is the one shown (`null` when none). `meetings`, newest first: `{date, fund_reports, manager_reports, groups, matters, matters_total}`. `fund_reports` counts fund series reports and `manager_reports` manager reports.
  - `groups`: `{group, matters, funds, managers}[]`, `group` being `say_on_pay`, `directors`, `shareholder` (proposed by a shareholder, whatever its category) or `other`.
  - `matters`: at most 25 (all with `meeting`), most reported first: `{matter_id, wording, categories, by_holder, group, funds, managers}`. `wording` is one filer's text; two wordings of one proposal stay two matters. `categories` are the form's own.
  - `funds` and `managers` are never added. Each is `{reports, reports_against, reports_against_mgmt, for, against, abstain, withhold, other, with_mgmt, against_mgmt}` (`null` for a matter that kind did not vote; the three report counts are `null` in `groups`). Figures are shares; `with_mgmt` and `against_mgmt` count only filings whose recommendation column is usable. `reports_against_mgmt` counts the reports with more shares against management than with it. `other` covers choices like "1 YEAR" on a say-on-pay frequency.
- An unknown company gives no meetings, not an error. Only companies matched to the SEC's list are found, so a company filers name another way is missed.
- **Errors:** `400` for a bad or extra parameter.

### `GET /v1/votes/matter`

- **Auth:** Required. Not cached. Added 2026-12-22 (additive).
- **Purpose:** Who voted how on one matter.
- **Query parameters:** `id` (required, a `matter_id`); `side` (`all`, default, or `against_management`).
- **Response (`200`):** `{matter_id, cik, name, meeting_date, wording, note, voters_total, voters}`. `voters`: at most 100, the most shares first: `{filer_cik, filer_name, kind, series_id, series_name, for, against, abstain, withhold, other, against_mgmt, with_mgmt, mgmt_unknown, known_on, url}`. `kind` is `fund` or `manager`; `series_id` and `series_name` are null for a manager. `mgmt_unknown` says the filing's recommendation column is not usable. `known_on` is the US Eastern date the filing became public and `url` its index on sec.gov.
- **Errors:** `400` for a bad parameter; `404` for an unknown matter.

### `GET /v1/votes/fund`

- **Auth:** Required. Cached 10 minutes. Added 2026-12-22 (additive).
- **Purpose:** How one fund series or one manager voted in a season.
- **Query parameters:** exactly one of `series` (an N-PORT series id, `S` and nine digits) or `cik` (the filer, as a 13F manager's CIK); `season` (the year of the report period, default the latest loaded), `company` (a company CIK: every matter there), `offset` (meetings to skip, `0`-`100000`).
- **Response (`200`):** `{votes}`, `null` when nothing is loaded for this filer. Otherwise `{filer_cik, filer_name, kind, series_id, series_name, note, seasons, season, meetings_total, matters_total, against_mgmt_total, meetings, against_mgmt, company, filings}`. The totals count meetings and matters of matched companies; `against_mgmt_total` counts matters where most of the shares in at least one report (a fund's, or the manager's) went against management; some funds split their votes, so a smaller part against does not count. `meetings`: 25 from `offset`, newest first: `{cik, name, ticker, date, matters, against_mgmt_matters}`. `against_mgmt`: at most 100 of those matters, newest meeting first; `company`: every matter at `company` (at most 500). Both hold `{matter_id, cik, name, date, wording, for, against, abstain, withhold, other, against_mgmt, with_mgmt}`. `filings`: the reports counted `{url, filed_on, amendment, mgmt_unknown}`; a report a later restatement replaced is not listed.
- **Errors:** `400` for a bad or extra parameter.

### `GET /v1/filing`

- **Auth:** Required. Not cached. Added 2026-12-11 (additive).
- **Purpose:** One filing as the database holds it, so a receipt can be read in the app next to the claim it supports. The same answer as `oe filing`.
- **Query parameters:** `accession` (required, `0000000000-00-000000`; `400` otherwise).
- **Response (`200`):** `{accession, form_type, kind, filer_cik, accepted_at, accepted_time_et, known_on, filing_date_only, source, source_url, fetched_at, raw_sha256, url, issuer_cik, issuer_name, ticker, owners: {cik, name, roles}[], rows: {row: AsOfRow, replaces: LinkedRow | null, replaced_by: LinkedRow | null}[], held_rows: AsOfRow[], amends: AmendmentRef | null, amended_by: AmendmentRef[], comparisons: AmendmentComparison[], sections: {title, columns: string[], rows: string[][]}[], events: {key, rule_id, known_on, headline}[]}`.
  - `kind`: `ownership` (Forms 3/4/5), `form144`, `schedule13`, `contest`, `item408`, `13f` or `other`. Forms 3/4/5 fill `owners`, `rows`, `held_rows`, `amends`, `amended_by` and `comparisons`; the other kinds fill `sections` with the stored values as text.
  - `accepted_at` is the SEC acceptance in UTC and `accepted_time_et` its time of day in US Eastern (`HH:MM:SS`); both are null when only the filing date is known (`filing_date_only`: SEC bulk data sets and 13F). `known_on` is the US Eastern date it became public.
  - `source` is `xml` (read from the filing), `bulk` (an SEC quarterly data set; `source_url` names the zip and the accession) or `13f`. `raw_sha256` is the SHA-256 of the filing's XML, of a stable text of the bulk rows (`oe_bulk::canonical_text`), or null for 13F; `fetched_at` is when `oe` stored it (UTC, nullable). `url` is the filing's folder on sec.gov.
  - `rows` are the ledger rows (`AsOfRow`, as in `GET /v1/company/as-of`: `{id, accession, row, owner_cik, owner_name, derivative, transaction_date, code, shares, price, acquired_disposed, shares_after, direct_indirect, form_type, known_at, receipt}`); `LinkedRow` is `{row: AsOfRow, changed: string[]}`: the row this one supersedes, or the row that supersedes it, with the fields that differ. `held_rows` are an amendment's rows as filed when the ledger did not apply it. `AmendmentRef`: `{amendment: Receipt, form_type, original_accession, replaces_accession, outcome, reason}` with `outcome` `loaded`, `held_back` or `ambiguous`.
  - `comparisons` (additive 2026-12-25): row-level comparisons for directly linked (`outcome` `loaded` via `replaces_accession`) Form 3/4/5 versions only; empty when links are `held_back` or `ambiguous`. Each `AmendmentComparison` is `{earlier: VersionRef, later: VersionRef, reason, changed: {before: AsOfRow, after: AsOfRow, changed: string[]}[], unchanged, added: AsOfRow[], not_repeated: AsOfRow[]}`. `VersionRef`: `{receipt: Receipt, form_type, accepted_time_et}` (`accepted_time_et` is null when `filing_date_only`). `changed` lists linked row pairs with differing fields (`changed_fields`, same 0.006 rounding tolerance as `GET /v1/company/as-of`); `unchanged` counts linked pairs with identical fields (footnotes and remarks are not stored or compared); `added` lists rows in `later` that supersede no row of `earlier`; `not_repeated` lists rows of `earlier` not superseded by any row of `later` (never described as removed, since an amendment may repeat only part of a filing).
  - `events`: up to 50 events whose receipts cite this filing, newest first.
- **Errors:** `404` when the filing is in neither the ledger nor the 13F tables.

### `GET /v1/company/context`

- **Auth:** Required. Not cached. Added 2026-12-20 (additive).
- **Purpose:** What surrounds a company, from data already in the database: its industry and peers, the size of its balance sheet and income as filed, delisting or bankruptcy filings, its 8-K items of the last three years, and company-level lists of proxy fights, Form 144 notices and Rule 10b5-1 plans. Facts as filed, each with a receipt; never why. An unknown company gives empty lists, not an error.
- **Query parameters:** `cik` (required, positive integer; `400` otherwise).
- **Response (`200`):** `{cik, industry, peers, former_names, financials, status, badge, eight_k, contests, form144, plans}`.
  - `industry`: `{sic, description, division, division_name}` or null. `sic` is the SEC's four-digit industry code, `description` its title, `division` the letter of the SIC division (`A` to `J`) and `division_name` its name. Null when the SEC lists no code.
  - `peers`: `{basis, period, total, items: {cik, name, ticker, managers, shares}[]}`. `items` are up to 12 other companies with the same SIC code. `basis` is `managers` (ranked by how many 13F managers hold them as shares, no options, in the latest complete 13F quarter `period`), `shares` (ranked by the latest share count on file) or `none`. `managers` is null for a peer no manager is known to hold. `total` counts all companies with the code. Same code is a rough match, not a judgement of what competes.
  - `former_names`: `{name, from, to}[]`, as in `GET /v1/company`.
  - `financials`: `{metrics, annual, shares_outstanding}`. `metrics` has one entry per key (`revenue`, `net_income`, `total_assets`, `total_liabilities`, `cash`, `equity`) with `label`, `latest` and `annual`, each null or `{concept, kind, period_start, period_end, filed, value, receipt}`. Values are US dollars as first filed (companyfacts, earliest `filed` per period; a later restatement is not used). `kind` is `year` (a full fiscal year), `quarter` (about three months) or `balance` (a balance-sheet date). `latest` is the most recent period; `annual` the latest full fiscal year (income) or fiscal-year-end balance. `concept` is the us-gaap tag used. For one period the first tag in this order that the company filed is used: revenue `Revenues`, `RevenueFromContractWithCustomerExcludingAssessedTax`, `RevenueFromContractWithCustomerIncludingAssessedTax`, `SalesRevenueNet`, `SalesRevenueGoodsNet`; net income `NetIncomeLoss`, `ProfitLoss`; cash `CashAndCashEquivalentsAtCarryingValue`, then the line with restricted cash; equity `StockholdersEquity`, then the line with noncontrolling interest. Only US-dollar facts are loaded. A figure the company did not file under these tags is null, never estimated or derived (revenue stays null for a company until `oe companyfacts-financials` has been run again, because the revenue tags were added to the loader on 2026-12-20). `annual` is up to five fiscal years, oldest first: `{period_end, revenue, revenue_concept, net_income, net_income_concept}`. `shares_outstanding` is the newest count in `issuer_shares`: `{shares, period, as_of, concept, receipt}`. The receipt of a financial figure names the filing by its accession number; the filing's form (10-K or 10-Q) is not stored.
  - `status`: up to 30 rows, newest first, `{kind, label, known_on, form, item, receipt}`. `kind` is `bankruptcy` (8-K Item 1.03), `listing_notice` (8-K Item 3.01), `delisting` (Form 25 or 25-NSE) or `deregistration` (Form 15). A Form 25 or Item 3.01 can concern one class of securities (a warrant, a note), not the common stock; `label` says what was filed.
  - `badge`: null, or `{kind, label, known_on, receipt}` for the one status worth a badge in the page header: the newest bankruptcy report (Item 1.03), else the newest Form 25 or Form 15 that is at least 90 days old and after which the company filed no 8-K more than 30 days later (a company that keeps filing 8-Ks is still reporting, as with a Form 25 for one class of notes; a newer form is too recent to tell). Listing notices never get a badge.
  - `eight_k`: `{total, filings}`. `filings` are up to 200 8-K and 8-K/A filings of the last three years, newest first: `{form, known_on, items: {item, name}[], receipt}`. `name` is a plain-words name of the item number; `total` counts all of them.
  - `contests`: `{total, filings}`. Up to 20 proxy-contest filings about the company, newest first: `{form, known_on, filers, receipt}`; `filers` are the names of the filing persons.
  - `form144`: `{total, notices}`. Up to 20 Form 144 notices of planned sales, newest first: `{notice_date, filed_on, seller, investor_id, relationships, classes: {class_title, units, market_value}[], receipt}`. `investor_id` is the registry id of the seller when the seller is linked.
  - `plans`: `{total, rows}`. Up to 20 trading arrangements named in 10-Q and 10-K reports (Item 408), newest first: `{filed_on, report_type, period_end, person, title, investor_id, adopted, terminated, rule_10b5_1, adoption_date, termination_date, receipt}`. `person` is null when only the company is named.

### `GET /v1/companies`

- **Auth:** Required.
- **Query parameters:** `q` (required, 1 to 100 non-whitespace characters; `400` otherwise).
- **Response (`200`):** `{"companies": {cik, name, ticker, former_name}[]}` (up to 10 items; up to 3 reserved for former-name matches).

### `GET /v1/trades`

- **Auth:** Required.
- **Query parameters:** Exactly one of `cik` (positive integer company CIK) or `owner` (positive integer insider CIK); `400` if both or neither.
- **Response (`200`):** `{"marks": {day, issuer_cik, issuer_name, ticker, owner_cik, owner_name, code, trades, shares, value, priced_shares, plan_trades, plan_known, receipt}[]}`.

### `GET /v1/history`

- **Auth:** Required. **Cached:** 10 minutes.
- **Response (`200`):**
  - `prices`: `{imported_at, source, symbols, first_day, last_day, series_ok, series_mismatch, series_unchecked, outcomes, benchmark}`.
  - `groups`: `{kind, family, count, horizons: {days, n, median_return, median_excess, mean_excess, share_up, share_beat}[]}[]`.

### `GET /v1/history/insiders`

- **Auth:** Required. **Cached:** 10 minutes per `(best, min, limit)`.
- **Query parameters (optional):**
  - `best`: `"0"` for worst, anything else (default) for best.
  - `min`: integer clamped to `10..=100` (default `10`).
  - `limit`: integer clamped to `1..=200` (default `25`).
- **Response (`200`):** `{"caveat": string, "insiders": {owner_cik, name, buys, measured, months, companies, median_return_12m, median_excess_12m, shrunk_excess_12m, ci_low_12m, ci_high_12m, share_beat_12m, last_buy}[]}`.

### `GET /v1/history/extremes`

- **Auth:** Required.
- **Query parameters:**
  - `family` (required; lowercase letters, `.`, `_`, max 60 chars; `400` otherwise).
  - `best`: `"0"` for worst, else best (default).
  - `limit`: integer clamped to `1..=100` (default `10`).
- **Response (`200`):** `{"outcomes": {kind, ref, family, issuer_cik, issuer_name, ticker, owner_cik, traded_on, known_on, value, entry_day, r, x}[]}` (`r` and `x` are 4-element arrays of nullable numbers for 21, 63, 126, 252 trading days).

### `GET /v1/history/outcomes`

- **Auth:** Required. **Cached:** 10 minutes per query target.
- **Query parameters:** Exactly one of `owner` (positive integer insider CIK) or `cik` (positive integer company CIK); `400` otherwise.
- **Response (`200`):** Same `{"outcomes": [...]}` shape as `GET /v1/history/extremes`.

### `GET /v1/prices`

- **Auth:** Required. **Cached:** 10 minutes per `cik`.
- **Query parameters:** `cik` (required, positive integer; `400` otherwise).
- **Response (`200`):**
  - When a verified series exists: `{"symbol": string, "source": "stooq", "adjusted": true, "days": [date, close][]}`.
  - Otherwise: `{"symbol": null, "days": []}`.

### `GET /v1/holdings/fund`

- **Auth:** Required.
- **Query parameters:** `cik` (required, positive integer), optional `period` (`YYYY-MM-DD`), optional `limit` (`1..=500`, default `100`). Invalid values return `400`.
- **Response (`200`):**
  - `{"fund": {cik, name, period, prev_period, filed_on, receipt, positions, value_usd, periods: {period, positions, value_usd}[], rows: {issuer_cik, issuer_name, class_title, put_call, share_type, shares, value_usd, prev_shares, prev_value_usd, pct_of_company, shares_suspect}[]}}`
  - Or `{"fund": null}` if none.

### `GET /v1/holdings/company`

- **Auth:** Required. **Cached:** 10 minutes per `(cik, period, limit)`.
- **Query parameters:** `cik` (required, positive integer), optional `period` (`YYYY-MM-DD`), optional `limit` (`1..=500`, default `100`).
- **Response (`200`):**
  - `{"holders": {cik, period, prev_period, count, shares, value_usd, new_holders, sold_out, left_out, outstanding: {shares, as_of, concept, receipt}|null, history: {period, holders, shares, value_usd, outstanding}[], rows: {cik, name, shares, value_usd, prev_shares, filed_on, has_members, receipt}[]}}`
  - Or `{"holders": null}` if none.

### `GET /v1/holdings/periods`

- **Auth:** Required. **Cached:** 10 minutes.
- **Response (`200`):** `{"latest_complete": string|null, "periods": {period, managers, positions, value_usd}[]}`.

### `GET /v1/holdings/profile`

- **Auth:** Required.
- **Query parameters:** `cik` (required, positive integer manager CIK), optional `period` (`YYYY-MM-DD`).
- **Response (`200`):**
  - `{"profile": {cik, period, loaded_quarters, sic_coverage_pct, quarters: {period, positions, value_usd, top1_pct, top10_pct, half_value_positions, change: {prev_period, new_positions, closed_positions, added_to, trimmed, bought_usd, sold_usd, turnover_pct}|null}[], long_held: {issuer_cik, issuer_name, quarters, value_usd}[], sectors: {division, name, value_usd, pct, prev_pct}[], industries: {description, value_usd, pct}[]}}`
  - Or `{"profile": null}` if none.

### `GET /v1/holdings/family`

- **Auth:** Required.
- **Query parameters:** `cik` (required, positive integer manager CIK), optional `period` (`YYYY-MM-DD`), optional `issuer` (positive integer company CIK; `400` if invalid).
- **Response (`200`):**
  - `{"family": {cik, period, total_value_usd, own_value_usd, listed, receipt, parts: {managers, who: {number, cik, name}[], value_usd, holdings}[]}}`
  - Or `{"family": null}` if none.

### `GET /v1/holdings/changes`

- **Auth:** Required.
- **Query parameters:** `cik` (required, positive integer company CIK), optional `families` (`0` default, or `1`: managers whose 13F reports include or are reported by each other, from the registry's `reports_for` relationships, are added together under the top manager; `400` otherwise).
- **Response (`200`):**
  - `{"changes": {cik, quarters: {period, holders, shares, outstanding, prev_period, new_holders, closed_holders, increased, decreased, bought_shares, sold_shares, top_buyers: {cik, name, before, after, family_size}[], top_sellers: {cik, name, before, after, family_size}[]}[]}}` (`family_size` is 1 unless `families=1` added several managers together; `holders` and the counts then count families)
  - Or `{"changes": null}` if none.

### `GET /v1/holdings/managers`

- **Auth:** Required. **Cached:** 10 minutes per query. Added 2026-12-22 (additive).
- **Query parameters:** all optional. `q` (at most 100 chars; every word must be part of the manager's name), `sort` (`value` default, `positions`, `name`), `limit` (1 to 100, default 50), `offset`.
- **Response (`200`):** `{period, total, managers: {cik, name, period, positions, value_usd, quarters}[]}`.
  - `period` is the latest quarter most managers have reported (null when no 13F data is loaded). Without `q` the list holds the managers that reported stock in that quarter; with `q` every manager that matches, each at its own latest quarter (the row's `period`).
  - `positions` and `value_usd` count stock only: no options, no bonds, no share counts marked as wrong. `quarters` is how many quarters are loaded for the manager. Read from `f13_manager_quarter` (migration 0047; `oe f13-moves` fills it).

### `GET /v1/holdings/compare`

- **Auth:** Required. **Cached:** 10 minutes per query. Added 2026-12-22 (additive).
- **Query parameters:** `cik` (required, manager CIK); optional `from`, `to` (quarter ends `YYYY-MM-DD`; default the manager's latest loaded quarter and the calendar quarter before it), `kind` (comma-separated `new`, `added`, `trimmed`, `closed`, `unchanged`, `not_comparable`), `q` (part of the company's name), `sort` (`size` default: the largest estimated trade either way; `traded`, `value_from`, `value_to`, `value_change`, `share_change`, `company`), `order` (`asc` or `desc`; default `asc` for `company`, else `desc`), `limit` (1 to 500, default 50), `offset`.
- **Response (`200`):**
  - `{"compare": {cik, name, from, to, problem, missing, quarters: {period, positions, value_usd}[], splits_unchecked, other_lines, counts: {new, added, trimmed, closed, unchanged, not_comparable}, unlinked: {positions, value_to_usd}, total, rows: {issuer_cik, issuer_name, ticker, class_title, class_before, change, shares_from, shares_to, value_from_usd, value_to_usd, value_change_usd, share_change_pct, split_factor, traded_estimate_usd, matched_by_name}[]}}`
  - Or `{"compare": null}` when no holdings of the manager are loaded.
  - `problem` is null when the two quarters were compared; otherwise `rows` is empty and it says why: `one_quarter` (only one quarter loaded), `no_earlier_report`, `no_later_report` (no holdings report for that quarter), `gap` (a quarter in between has none; `missing` lists them), `wrong_order` (`from` is not before `to`). Quarters are never compared across a gap.
  - Stock only; `other_lines` counts the option and bond lines of both quarters left out. `counts` and `unlinked` describe the whole comparison, `total` the rows matching `kind` and `q`.
  - A position is one security (company and class). The same company's security written differently in the two quarters (`COM`, `COM SHS`) is one position when the class letter and kind agree; `class_before` then holds the earlier text. Securities no company could be linked to have `issuer_cik` null and are matched by name. Where every line of a name is linked to one company in one quarter and none in the other, the unlinked ones are taken as that company (`matched_by_name` true).
  - `change`: `added` or `trimmed` when the shares moved by more than 0.5%. `not_comparable`: a share count of one of the quarters cannot be right, so nothing is read from the pair.
  - `split_factor`: a share split read between the two quarters from all managers' holdings (new shares per old share; at least five managers, a ratio such as 2, 3, 4 or 10 with the value per share moving the other way). `shares_from` stays as filed; `change` and `share_change_pct` are measured after it. Smaller splits and stock dividends are not detected. `splits_unchecked` lists quarters in the range that could not be checked.
  - `value_change_usd` includes price moves. `traded_estimate_usd` is the change in shares at the later quarter's price (a closed position at the earlier value): an estimate.

### `GET /v1/holdings/compare.csv`

- **Auth:** Required. Not cached. Added 2026-12-22 (additive).
- **Query parameters:** as `GET /v1/holdings/compare`, without `limit` and `offset` (every matching row).
- **Response (`200`):** `text/csv; charset=utf-8` with `Content-Disposition: attachment; filename="fund-compare.csv"`; cells are quoted and guarded as in `insider-trades.csv`.
  - Columns: `manager,manager_cik,from_quarter,to_quarter,company,ticker,issuer_cik,class,class_before,change,shares_from,shares_to,share_change_pct,split_factor,value_from_usd,value_to_usd,value_change_usd,traded_estimate_usd,matched_by_name`.
- **Errors:** `404` when the two quarters cannot be compared.

### `GET /v1/holdings/moves`

- **Auth:** Required. **Cached:** 10 minutes per query. Added 2026-12-22 (additive).
- **Purpose:** across all managers, the companies with the most new, added, trimmed or closed positions in a quarter.
- **Query parameters:** all optional. `period` (a compared quarter end; default the latest), `kind` (`new` default, `added`, `trimmed`, `closed`), `by` (`managers` default: most managers; `value`: most value), `min_managers` (only companies at least this many counted managers held in either quarter), `min_value` (only moves of this kind worth at least this many dollars), `limit` (1 to 200, default 50), `offset`.
- **Response (`200`):** `{quarter: {period, prev_period, managers_both, managers_only_now, managers_only_prev, companies, unlinked_positions, unlinked_value_usd, linked_value_usd, suspect_left_out, splits, matched_by_name} | null, periods, total, rows: {issuer_cik, issuer_name, ticker, holders_prev, holders_now, new_managers, added_managers, trimmed_managers, closed_managers, new_value_usd, added_value_usd, trimmed_value_usd, closed_value_usd, value_usd, largest: {cik, name} | null, split_adjusted}[]}`
  - Only managers that reported holdings in both quarters are counted (`managers_both`; the two "only" figures were left out), and only quarters where both are complete (at least half as many managers as the best-covered quarter). `quarter` is null when nothing is compared yet (`oe f13-moves`) or `period` is not a compared quarter.
  - Positions are per company, share classes added together; new means none of the company before, closed none after. Added and trimmed compare the two quarters at the same price per share (more than 0.5% either way), after any split read. A manager and company with a share count marked as wrong in either quarter is left out (`suspect_left_out`). A name that at least 4 in 5 lines of one quarter link to one company, while at least 4 in 5 of the other quarter's carry no link, is that company in both (`matched_by_name` counts those positions). Securities linked to no company are not in the lists (`unlinked_positions`, `unlinked_value_usd` of the later quarter).
  - `new_value_usd` is the value of the new positions, `added_value_usd` and `trimmed_value_usd` the shares added or removed at this quarter's price, `closed_value_usd` the value at the earlier quarter. `largest` is the manager with the largest move of the listed `kind`.

### `GET /v1/holdings/moves/positions`

- **Auth:** Required. **Cached:** 10 minutes per query. Added 2026-12-22 (additive).
- **Purpose:** the largest single new positions or additions (one manager, one company) of a quarter.
- **Query parameters:** all optional. `period`, `kind` (`new` default, or `added`), `min_value`, `limit` (1 to 200, default 50), `offset`.
- **Response (`200`):** `{quarter, periods, total, rows: {cik, manager, issuer_cik, issuer_name, ticker, value_prev_usd, value_now_usd, amount_usd, split_adjusted}[]}` (`quarter` as in `/v1/holdings/moves`: `{period, prev_period, managers_both, managers_only_now, managers_only_prev, companies, unlinked_positions, unlinked_value_usd, linked_value_usd, suspect_left_out, splits, matched_by_name}`, and `periods` the compared quarters). At most the 500 largest of each kind per quarter are kept, and only companies at least five managers reported, since a value filed in the wrong unit cannot be noticed otherwise.

### `GET /v1/holders`

- **Auth:** Required. **Cached:** 10 minutes per `(cik, limit)`.
- **Query parameters:** `cik` (required, positive integer company CIK), optional `limit` (`1..=100`, default `30`).
- **Response (`200`):**
  - `{"holders": {cik, period, outstanding: {shares, as_of}|null, total_lines, managers_13f, stakes_listed, stakes_exited, insiders_listed, insider_filings, insider_latest_filed_on, insider_details_missing, insider_amendments_held_back, insider_amendments_ambiguous, insider_amendments_unlinked, rows: {name, ciks, linked_by, roles, shares, sources: {kind, as_of, filed_on, shares, percent, detail, receipt, security_title, not_repeated_in, from_holding}[]}[]}}`
  - Or `{"holders": null}` if none.
  - `insider_filings` counts this company's Forms 3, 4 and 5 in the database, including amendments, accepted in the last three years (US Eastern date). `insider_latest_filed_on` is the newest such public date or null if none were loaded. `insider_details_missing` counts those filings without loaded details. `insider_amendments_held_back`, `insider_amendments_ambiguous`, and `insider_amendments_unlinked` count Form 3/4/5 amendments in that window excluded from holdings because they did not restate the original report, could amend more than one report, or are still waiting for their original report. Zero means none of the loaded filings lack details or are excluded. An omitted figure is unknown. These counts cannot establish that every SEC filing was loaded or that every filing contributed a balance.
  - For Schedules 13D and 13G (`kind: "13d"` or `"13g"`), the latest filing per reporting person and normalized share class is kept (so separate classes reported by the same holder stay separate, and `detail` includes the class title when it names a class or preferred series). A filing under 5% — or with `shares <= 0` and no stated percentage — counts in `stakes_exited`.
  - For insiders (Forms 3/4/5, `kind: "form4"`), each non-derivative line is `(owner, share class, direct/indirect, nature of ownership)` at its latest non-null balance from a trade or holding row (`from_holding` true when from `nonDerivativeHolding`, dated by the period of report; ordering and omission checks use the holding row's own filing latest date). Lines are never added together; `HolderLine.shares` is the largest single unmarked line (or largest overall if every source is marked `not_repeated_in`). A latest balance of `0` removes only that line; value-only rows are not shown as `0`; derivatives are not listed as shares held. If a later filing by the same owner reports the same share class without repeating a line, it is kept with `not_repeated_in` set to that later filing's date (and noted in `detail`). For `loaded` amendments, trade rows use `supersedes_id` and holding rows are kept from both the original and the amendment so a partial `3/A` or `4/A` never hides untouched holdings (the amended line takes the newer number, omitted lines of a repeated class get `not_repeated_in`, unrepeated classes stay unmarked, nothing is counted twice). Joint filings are listed under the first owner named on the filing. Filings loaded before migration `0049_ownership_details` keep the older per-direct/indirect rule and are counted in `insider_details_missing`.

### `GET /v1/network`

- **Auth:** Required. Added 2026-12-20 (additive). **Cached:** 10 minutes per `(centre, depth, all_time)`.
- **Query parameters:** exactly one of `id` (1 to 200 chars: investor ID or identity key) or `cik` (positive integer company CIK; `400` otherwise); optional `depth` (`1` default, or `2`) and `all_time` (`0` default, or `1`: lifts the 3-year window on roles, 13D/G stakes, House trades and the 5-year window on Form D, and lists exited 13D/G stakes).
- **Response (`200`):**
  - `{"network": {center, depth, all_time, as_of, period_13f, truncated, node_limit_hit, nodes: {id, kind, label, ticker, cik, summary, depth, more}[], edges: {from, to, kind, label, why, on, since, accession, url, weight}[]}}`
  - `nodes[].id` is `inv:...` (an investor) or `co:<cik>` (a company); `kind` is `person`, `fund`, `company` or `official`; `depth` is 0 (the centre), 1 or 2; `more` is the number of neighbours found but not shown (null for nodes that were not expanded); `truncated` is their sum; `node_limit_hit` is true if the 120-node limit stopped the second hop.
  - `edges[].kind` is `director`, `officer`, `ten_percent`, `other_insider` (the latest Form 3/4/5 of the person at the company), `holds_13f` (latest complete quarter, common stock), `holds_13dg` (latest Schedule 13D/G of each reporting person), `form_d_related`, `congress_trade` (House periodic transaction reports) or `relationship:<kind>` (`joint_filer`, `group_member`, `co_reporter`, `reports_for`: from the registry). `why` says in words why the edge exists; `on`, `since`, `accession` and `url` (sec.gov, or the House Clerk's PDF) are the evidence; `weight` is 0 to 1, for drawing.
  - Or `{"network": null}` if the centre is unknown.

### `GET /v1/network/interlocks`

- **Auth:** Required. Added 2026-12-20 (additive). **Cached:** 10 minutes.
- **Query parameters:** `cik` (required, positive integer company CIK).
- **Response (`200`):**
  - `{"interlocks": {cik, name, ticker, as_of, board_people, companies: {cik, name, ticker, people: {investor_id, name, role_here, role_there, here_on, there_on, here_accession, here_url, there_accession, there_url}[]}[]}}`: the other companies where the same person (a registry investor of kind person) was reported as director or officer on the latest Form 3/4/5 filed in the last 18 months; `board_people` counts such people at this company. Most shared people first.
  - Or `{"interlocks": null}` if the company is unknown.

### `GET /v1/network/leaders`

- **Auth:** Required. Added 2026-12-20 (additive). **Cached:** 10 minutes.
- **Query parameters:** optional `limit` (`1..=100`, default `25`).
- **Response (`200`):**
  - `{"leaders": {as_of, multi_board_people, people: {investor_id, name, companies_total, companies: {cik, name, ticker, role, on}[]}[], companies: {cik, name, ticker, connected, shared_people}[]}}`: people reported as director or officer at two or more companies (companies whose names say fund, trust, portfolio, income, muni, bond or ETF are left out), most companies first (`companies` lists at most 8, newest first), and the companies sharing people with the most other companies (`connected`).

### `GET /v1/funds/company`

- **Auth:** Required.
- **Query parameters:** `cik` (required, positive integer company CIK), optional `limit` (`1..=500`, default `100`).
- **Response (`200`):**
  - `{"funds": {cik, latest_report, counted_from, count, shares, value_usd, short_funds, short_shares, outstanding: {shares, as_of}|null, rows: {id, name, registrant_cik, registrant, report_date, filed_on, shares, value_usd, pct_of_fund, net_assets, receipt}[]}}`
  - Or `{"funds": null}` if none.

### `GET /v1/funds/series`

- **Auth:** Required.
- **Query parameters:** `id` (required, 1 to 300 chars N-PORT series key/ID), optional `limit` (`1..=500`, default `100`).
- **Response (`200`):**
  - `{"fund": {id, series_id, name, registrant_cik, registrant, report_date, filed_on, net_assets, holdings, stock_value_usd, receipt, reports: {report_date, net_assets, holdings}[], rows: {issuer_cik, issuer_name, title, short, shares, value_usd, pct_of_fund, country}[]}}`
  - Or `{"fund": null}` if none.

### `GET /v1/funds/search`

- **Auth:** Required.
- **Query parameters:** `q` (required, 3 to 100 chars; `400` otherwise).
- **Response (`200`):** `{"funds": {id, name, registrant, report_date}[]}` (up to 20 results).

### `GET /v1/investor`

- **Auth:** Required.
- **Query parameters:** `id` (required, 1 to 200 chars: canonical investor ID, redirected old ID, or identity key).
- **Response (`200`):**
  - `{"investor": {id, redirected_from, kind, kind_by, name, first_on, last_on, filings, identities: {key, kinds}[], links: {identity, rule, tier, evidence_url, evidence_accession, known_on, note}[], aliases: {name, source, from, to}[], relationships: {id, name, kind, rule, evidence_accession, evidence_url, filings, first_on, last_on, other_is_parent}[]}}`
  - Or `{"investor": null}` if not found.

### `GET /v1/investor/card`

- **Auth:** Required.
- **Query parameters:** `id` (required, 1 to 200 chars, must start with `inv:`, `cik:`, `bioguide:`, or `holder:`; `400` otherwise).
- **Response (`200`):** `{"card": PersonCard}` or `{"card": null}`.

### `GET /v1/investor/notices`

- **Auth:** Required.
- **Query parameters:** `id` (required, 1 to 200 chars: investor ID or identity key).
- **Response (`200`):**
  - `form144_total` (integer), `form144`: `{accession, url, company_cik, company, ticker, notice_date, filed_on, class_title, units, market_value, classes, plan_adoption_dates, relationships}[]`. `class_title`, `units` and `market_value` are the notice's first class; `classes` is every class it names, in order: `{class_title, units, market_value}[]` (a notice can name common and preferred stock, or two series).
  - `plans_total` (integer), `plans`: `{accession, url, company_cik, company, ticker, report_type, period_end, filed_on, title, adopted, terminated, rule_10b5_1, adoption_date, termination_date, securities_amount, duration_days}[]`.

### `GET /v1/investor/form-d`

- **Auth:** Required. Added 2026-12-20 (additive).
- **Query parameters:** `id` (required, 1 to 200 chars: investor ID or identity key).
- **Response (`200`):** `{total, roles: FormDRole[]}`: the private offerings that name the investor as related person, one row per offering (its latest statement that names them), newest first, at most 50. `FormDRole`: `{accession, url, issuer_cik, issuer_name, file_number, filed_on, name_as_filed, relationships, clarification, total_offering, total_offering_indefinite, amount_sold, first_sale_on}`. Found only through links the registry made on an exact name at an issuer that also files Forms 3/4/5.

### `GET /v1/review`

- **Auth:** Required. Read-only (decisions are written by hand in `registry/corrections.tsv`).
- **Query parameters (optional):**
  - `rule`: must start with `registry.`, max 60 chars (`400` otherwise).
  - `limit`: integer `1..=50` (default `20`).
  - `offset`: integer `0..=10000000` (default `0`).
- **Response (`200`):** `{total, rules: {rule, open}[], built_at, corrections_applied, items: {id, rule, identity, subject, context, note, accession, url, candidates: {investor_id, anchor, name, kind, filings, first_on, last_on, detail}[]}[], history_total, history: {action, identity_a, name_a, identity_b, name_b, proof, proof_url, reviewer, decided_on, note, applied, outcome}[]}`.

### `GET /v1/officials/trades`

- **Auth:** Required.
- **Query parameters (all optional):**
  - `bioguide`: ASCII alphanumeric, max 10 chars (e.g. `P000197`; `400` if invalid).
  - `ticker`: ASCII alphanumeric, `.`, `-`, max 12 chars (`400` if invalid).
  - `cik`: integer issuer CIK.
  - `side`: `buy` or `sale` (`400` otherwise).
  - `since`: `YYYY-MM-DD` (`400` if invalid).
  - `owner`: whose account the trade is in: `self`, `spouse`, `joint` or `child` (`400` otherwise).
  - `committee`: a committee or subcommittee id such as `HSAG` (ASCII alphanumeric, max 10 chars; `400` otherwise). Selects members who sit on it at the date of the stored committee snapshot (`/v1/officials/committees` → `as_of`), not when they traded.
  - `limit`: integer clamped to `1..=500` (default `50`).
  - `offset`: integer clamped to `0..=1000000` (default `0`).
- **Response (`200`):** `{total, limit, offset, trades: {bioguide, member, doc_id, line_no, filed_on, report_url, owner, asset, ticker, asset_type, tx_type, tx_date, amount, amount_min, amount_max, description, issuer_cik}[], use_limits}`.

### `GET /v1/officials/active`

- **Auth:** Required. **Cached:** 10 minutes per `(since, limit, owner, committee)`.
- **Query parameters (optional):**
  - `since`: `YYYY-MM-DD` (`400` if invalid).
  - `owner`, `committee`: as in `/v1/officials/trades`; the counts and totals then cover only that kind of account or those members.
  - `limit`: integer clamped to `1..=200` (default `25`).
- **Response (`200`):** `{"members": {bioguide, name, trades, buys, sales, low_total, high_total, first_trade, last_trade, top_tickers}[]}`.

### `GET /v1/officials/rankings`

Companies ranked by the trades House members reported, with a sector summary. Read from the reports at query time (no stored ranking). Facts only: it says what was reported, never why anyone traded, and a committee filter does not link a trade to a committee's work.

- **Auth:** Required. **Cached:** 10 minutes per full set of parameters.
- **Query parameters (all optional):**
  - `side`: `buy` (default) or `sale`; the side the companies are ranked on (`400` otherwise). Exchanges are neither.
  - `order`: `members` (default; distinct members on that side, then trades), `trades`, or `value` (sum of the ranges' lower ends, the only certain amount) (`400` otherwise). Ties break by trades, lower-end total, then company key, so the order is deterministic.
  - `since`, `until`: `YYYY-MM-DD` dates of the trade, inclusive (`400` if invalid or `since` is after `until`).
  - `owner`: `self`, `spouse`, `joint` or `child` (`400` otherwise).
  - `committee`: a committee or subcommittee id (ASCII alphanumeric, max 10 chars; `400` otherwise). Members seated on it at `committee_as_of`, the latest stored snapshot (the only one), not when they traded.
  - `sector`: one SIC division letter `A`..`J`, or `?` for companies with no industry code (`400` otherwise). It narrows `companies` only; `sectors` keeps every sector so they can be compared.
  - `limit`: integer `1..=100` (default `25`; `400` otherwise).
- **Response (`200`):**
  - `side`, `order`, `since`, `until`, `owner`, `committee`, `sector`, `limit`: the filters as applied (`null` when unset).
  - `counted`: trades that entered the ranking. `repeats_merged`: identical report lines (same member, account, asset, type, date and amount) that another report listed again and that were counted once; the largest count in any single report is kept, so identical lines within one report stay separate trades.
  - `left_out`: `{no_company, after_report, exchanges, not_linked}`, rows that did not enter: no ticker and no CIK (bonds, funds), dated after the report that lists them, exchanges, and reports not linked to a member.
  - `total_buys`, `total_sales`: trades of all companies (before `sector` and `limit`); they equal the sums over `sectors`.
  - `companies_total`: companies with a trade on the ranked side (after `sector`, before `limit`).
  - `companies`: `{issuer_cik, ticker, tickers, name, sector, sector_name, sic_description, buys, buyers, buy_low, buy_high, buy_open, sales, sellers, sale_low, sale_high, sale_open, latest, top_buyers, top_sellers}[]`. The company is the stored CIK (replaced by the SEC ticker list's single company for the ticker when the asset text begins with that company's name: `GOOG` was stored under Google Inc., now Alphabet), else the list's company when its name appears in the asset text, else the ticker alone (`issuer_cik` is `null`). `buyers` and `sellers` count distinct members. `*_low` and `*_high` add up the ranges' ends; `*_open` is `true` when a top band without an upper end (or a missing amount) is in the total, so `*_high` is "at least". `tickers` lists every ticker reported for the company, most trades first (`ticker` is the first). `latest` is the newest trade date. `top_buyers`, `top_sellers`: `{bioguide, name, trades}[]`, up to three, most trades first.
  - `sectors`: `{sector, name, companies, buys, buyers, buy_low, buy_high, buy_open, sales, sellers, sale_low, sale_high, sale_open}[]`, including `?` ("No industry code on file").
  - `committee_as_of`: date of the committee snapshot (or `null`). `committee_note`, `note`, `use_limits`: texts to show with the numbers (trades are reported up to 45 days late, in ranges).

### `GET /v1/officials/committees`

- **Auth:** Required. **Cached:** 10 minutes per `bioguide`.
- **Query parameters (optional):**
  - `bioguide`: ASCII alphanumeric, max 10 chars (`400` if invalid). Without it the House and joint committees to filter by are listed; with it, that member's committees.
- **Response (`200`), without `bioguide`:** `{as_of, committees: {id, name, chamber, members, traded}[], note, use_limits}`. `members` counts members seated on the committee or one of its subcommittees at `as_of` (the latest stored snapshot); `traded` those with at least one read stock trade.
- **Response (`200`), with `bioguide`:** `{bioguide, as_of, committees: {id, name, chamber, title, rank, side, subcommittees: {id, name, chamber, title, rank, side}[]}[], note, use_limits}`. `title` is `Chair`, `Ranking Member` and so on when the data gives one; `side` is `majority` or `minority`. A committee is as of `as_of`, not necessarily when the member traded.

### `GET /v1/studies`

- **Auth:** Required.
- **Response (`200`):**
  - `studies`: `{id, name, version, method, cluster, comparisons, groups, contrasts, sections: {title, text}[], run: null | {run_id, spec_matches, spec_sha256, ledger_date, price_end, run_at, draws, seed, seconds, survivors_only, figures: StudyFigure[], sensitivity: StudyFigure[]}}[]`.
  - `methods`: `{id, sections: {title, text}[]}[]`.
  - `StudyFigure`: `{scenario, kind, grp, horizon, population, no_series, not_in_file, series_mismatch, series_unchecked, no_ticker, no_entry, too_recent, ended, delisted, measured, no_cell, median_m, m, share_beat, share, median_x, median_r, median_sector_m, sector_n, ended_median_r63, ended_r63_n, clusters, top_cluster_share, finding, concentrated}` (`m` and `share` are `null` or `[lo, hi, adj_lo, adj_hi]`).

### `GET /v1/studies/cases`

- **Auth:** Required.
- **Query parameters:**
  - `id` (required; must match a registered study ID from `/v1/studies`; `400` otherwise).
  - `group`, `status` (optional; alphanumeric/`.`, `_`, `-`, max 40 chars).
  - `limit`: integer clamped to `1..=200` (default `50`).
  - `offset`: integer clamped to `0..=10000000` (default `0`).
- **Response (`200`):** `{total, limit, offset, cases: {group, kind, ref, issuer_cik, issuer_name, known_on, entry_day, status, size_band, receipt, url, cluster}[]}`.

### `GET /v1/studies/figures.csv`

- **Auth:** Required.
- **Query parameters:** `id` (required; registered study ID; `400` otherwise).
- **Response (`200`):** `text/csv; charset=utf-8` with `Content-Disposition: attachment; filename="<id>-figures.csv"`.
  - Columns: `study,kind,group,horizon,population,no_series,not_in_file,series_mismatch,series_unchecked,no_ticker,no_entry,too_recent,ended,delisted,measured,no_cell,median_m,m_lo,m_hi,m_adj_lo,m_adj_hi,share_beat,share_lo,share_hi,share_adj_lo,share_adj_hi,median_x,median_r,median_sector_m,sector_n,clusters,top_cluster_share,survivors_only,scenario`.
- **Errors:** `404` when the study has not been run yet.

### `GET /v1/studies/cases.csv`

- **Auth:** Required.
- **Query parameters:** `id` (required; registered study ID; `400` otherwise).
- **Response (`200`):** `text/csv; charset=utf-8` with `Content-Disposition: attachment; filename="<id>-cases.csv"`.
  - Columns: `group,kind,ref,issuer_cik,known_on,entry_day,status_252,size_band,receipt,cluster`.
- **Errors:** `404` when the study has not been run yet.

### `GET /v1/models`

- **Auth:** Required.
- **Response (`200`):** `{method, caveat, models: {model_id, name, version, track, method, spec_sha256, lockbox_start, lockbox_end, horizon_days, survivors_only, spec, latest_run: null | ModelRun}[]}`. `horizon_days` is the label window in calendar days (added 2026-12-08). A run's `metrics` may carry `counts` (named diagnostic counts such as exclusions and cases per year); `metrics.deregistered_30d` counts Form 15/25 filings inside the label window, whatever its length.

### `GET /v1/models/run`

- **Auth:** Required.
- **Query parameters:** `id` (required, positive integer model run ID; `400` otherwise).
- **Response (`200`):** `ModelRun` object (same fields as `latest_run` above).
- **Errors:** `404` when no model run with `id` exists.

### `GET /v1/models/score`

- **Auth:** Required.
- **Query parameters:**
  - `cik` (required, positive integer company CIK; `400` otherwise).
  - `limit`: integer clamped to `1..=50` (default `10`).
- **Response (`200`):** `{caveat, scores: {run_id, model_id, case_ref, issuer_cik, known_on, split, prob, ci_low, ci_high, base_rate, similar_n, receipts}[]}`.

### `GET /v1/research`

- **Auth:** Required. Reads files only (no database): `data/research/ui/research.json` (written by `python -m oe_research ui-summary`) and `data/models/scorecards/<name>.v<version>/status.json` for each frozen model (written by `oe model-scorecard <name>`). A missing file or one of another `schema` is left out.
- **Response (`200`):** `{caveat, study: null | ResearchSummary, forward: ForwardStatus[]}`.
  - `ResearchSummary` (`schema` = `oe.research_ui.v1`): `{schema, study, spec_sha256, k_comparisons, draws, started, finished, hardware, gates: {min_lift, max_ece, max_cox_abs_intercept}, targets[]}`. Each target: `{target, question, short, model_id, export_rows, export_positives, scored_rows, scored_positives, issuers, first_year, last_year, decision, candidate_arm, drivers_arm, drivers: {feature, share}[], rows[]}`. `export_rows` counts every exported case; `scored_rows`/`scored_positives`/`issuers` count the cases actually scored in walk-forward folds. `candidate_arm` is the H1 (`lgbm_free`) arm that cleared the registered gates, if any. Each row: `{arm, arm_label, learner, learner_label, hypothesis ("reference" | "H1" | "H2"), features, vs_base, vs_r1, roc_auc, ece, ece_low, ece_high, cox_intercept, cox_slope, positive_years_vs_base, positive_years_vs_r1, years_required, graduates}` where `vs_base`/`vs_r1` are `null | {skill, low, high}` (log-loss skill and its interval adjusted for `k_comparisons`); `ece_low`/`ece_high` are an unadjusted 95% bootstrap range. `lgbm_free` rows also carry `per_year: {year, cases, positives, skill_vs_base, skill_vs_r1}[]` and `reliability: {bin, cases, predicted, observed}[]`. Aggregates only: no case, prediction or label.
  - `ForwardStatus` (`schema` = `oe.forward_status.v1`): `{schema, model_id, method, spec_sha256, artifact_sha256, trained_through, train_rows, train_positives, horizon_days, lockbox_start, lockbox_end, ready_after, ledger_date, opened, cases, issuers, resolved, pending, by_month: {month, cases, resolved}[]}`. Counts and dates only; never a label, score or skill figure of an unopened lockbox.


### `GET /v1/lab`

- **Auth:** Required. Personal Strategy Lab (ADR 0018); never part of alerts, the digest, the extension or the event feed.
- **Response (`200`):** `{caveat, price_end, trials, holdout_looks, worn_after_looks, strategies: {hash, name, family, tier ("T0".."T3" | "retired"), dev_runs, holdout_looked, frozen, created_at, development: null | {window_start, window_end, ann_return, spy_ann_return, trades, excess_placebo: {mean, lo, hi}}}[]}`. `development` holds the headline figures of the latest development run (the -30% delisting scenario). `price_end` is the last day of the imported price file (`null` before the first import).
- **Errors:** `503` without a database.

### `GET /v1/lab/strategy`

- **Auth:** Required.
- **Query parameters:** `hash` (required: the strategy hash, a prefix of 8 or more characters, or its name; `400` otherwise).
- **Response (`200`):** `{caveat, hash, name, tier, frozen, definition, development, holdout, paper_rows, chain_problems}`. `definition` is the strategy as written (JSON). `development` and `holdout` are `null` or `{run_id, run_at, price_end, window_start, window_end, is_holdout, trial_number, result}`; `result` is the stored backtest (aggregates only, no per-trade prices). `chain_problems` lists breaks found in the strategy's paper-book hash chain (empty when intact).
- **Errors:** `404` when no strategy matches.

### `GET /v1/lab/recommendations`

- **Auth:** Required.
- **Query parameters:** `as_of` (optional `YYYY-MM-DD`; default the last price day; `400` otherwise); `scope` (optional: `frozen` (default) = frozen strategies only, `tested` = today's picks of every backtested strategy that is not retired; `400` otherwise).
- **Response (`200`):** `{as_of, price_end, price_age_days, stale, heading, sentence, frozen_strategies, trials, holdout_looks, rows: {issuer_cik, name, ticker, best_tier, serious, picks: {strategy, hash, tier, family, known_on, receipt, rank_value, last_close, change_since_entry, excess_lo, excess_mean, excess_hi, deflated_sharpe, from_holdout, forward, frozen}[], evidence[], against: {severity, text}[]}[], caveats[]}`. With `scope=frozen` only frozen strategies above tier T0 feed the list; `frozen` on a pick says whether its strategy is paper trading. It is a reading of past filings, not advice.
- **Errors:** `409` with the lab's reason when it refuses (for example no prices).

---

## Non-`/v1` Web-App and Sign-In Routes

These are served on the same `127.0.0.1:<port>` address when `web/dist` is available (and still require a valid `Host` header and allowed `Origin`):

- `GET /login?code=<32-hex>`: consumes a single-use login code printed at startup or issued by `GET /v1/app-link`, sets `Set-Cookie: oe_session=<64-hex>; HttpOnly; SameSite=Strict; Path=/`, and returns `303 See Other` to `/`. Invalid or already-used codes return `403 text/plain`.
- `GET /` and static assets under `web/dist`: serves the web app (`index.html` with strict `Content-Security-Policy`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`; `/assets/*` with `Cache-Control: public, max-age=31536000, immutable`). Non-`GET` methods return `405`; path traversal or missing files return `404`.
