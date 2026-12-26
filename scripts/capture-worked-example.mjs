// Captures the three README worked-example screenshots from the real web/ app
// using 100% fictional API responses (no database, no SEC requests, no real
// people or companies).
//
// Usage:
//   cd web && npm run build
//   cd .. && node scripts/capture-worked-example.mjs
//
// Optional environment variable:
//   CHROME_PATH  Path to a Chromium/Chrome/Edge executable.

import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DIST = join(ROOT, "web", "dist");
const OUT_DIR = join(ROOT, "docs", "images");

// ---- 100% fictional company, insiders, manager, and filings ---------------
// None of these entities, tickers, CIKs, accessions, dates, or figures refer
// to any real person, company, or SEC submission.

const COMPANY_CIK = 9000101;
const COMPANY_NAME = "Northwind Valve Technologies Inc.";
const COMPANY_TICKER = "NWVT";

const ACC_LEGACY = "0009000101-25-000004";
const ACC_DEVON = "0009000101-26-000007";
const ACC_ORIG = "0009000101-26-000012";
const ACC_AMEND = "0009000101-26-000019";
const ACC_13F_A = "0009000301-26-000044";
const ACC_13F_B = "0009000302-26-000051";

const secUrl = (cik, acc) =>
  `https://www.sec.gov/Archives/edgar/data/${cik}/${acc.replace(/-/g, "")}/`;

const RECEIPT_LEGACY = {
  accession: ACC_LEGACY,
  url: secUrl(COMPANY_CIK, ACC_LEGACY),
  known_on: "2025-11-06",
  filing_date_only: false,
};
const RECEIPT_DEVON = {
  accession: ACC_DEVON,
  url: secUrl(COMPANY_CIK, ACC_DEVON),
  known_on: "2026-02-18",
  filing_date_only: false,
};
const RECEIPT_ORIG = {
  accession: ACC_ORIG,
  url: secUrl(COMPANY_CIK, ACC_ORIG),
  known_on: "2026-03-16",
  filing_date_only: false,
};
const RECEIPT_AMEND = {
  accession: ACC_AMEND,
  url: secUrl(COMPANY_CIK, ACC_AMEND),
  known_on: "2026-03-24",
  filing_date_only: false,
};

const ROW_MARA_BEFORE = {
  id: 1003,
  accession: ACC_ORIG,
  row: 0,
  owner_cik: 9000201,
  owner_name: "Mara Lindholm",
  derivative: false,
  transaction_date: "2026-03-13",
  code: "P",
  shares: 1200,
  price: 18.45,
  acquired_disposed: "A",
  shares_after: 8200,
  direct_indirect: "D",
  form_type: "4",
  known_at: "2026-03-16T21:08:00Z",
  receipt: RECEIPT_ORIG,
};

const ROW_MARA_AFTER = {
  id: 1004,
  accession: ACC_AMEND,
  row: 0,
  owner_cik: 9000201,
  owner_name: "Mara Lindholm",
  derivative: false,
  transaction_date: "2026-03-13",
  code: "P",
  shares: 1500,
  price: 18.45,
  acquired_disposed: "A",
  shares_after: 8500,
  direct_indirect: "D",
  form_type: "4/A",
  known_at: "2026-03-24T20:42:00Z",
  receipt: RECEIPT_AMEND,
};

const ROW_DEVON = {
  id: 1002,
  accession: ACC_DEVON,
  row: 0,
  owner_cik: 9000202,
  owner_name: "Devon Alverez",
  derivative: false,
  transaction_date: "2026-02-17",
  code: "P",
  shares: 600,
  price: 17.85,
  acquired_disposed: "A",
  shares_after: 3100,
  direct_indirect: "D",
  form_type: "4",
  known_at: "2026-02-18T21:15:00Z",
  receipt: RECEIPT_DEVON,
};

const ROW_SORA = {
  id: 1001,
  accession: ACC_LEGACY,
  row: 0,
  owner_cik: 9000203,
  owner_name: "Sora Takahashi",
  derivative: false,
  transaction_date: "2025-11-05",
  code: "P",
  shares: 400,
  price: 16.25,
  acquired_disposed: "A",
  shares_after: 1800,
  direct_indirect: "D",
  form_type: "4",
  known_at: "2025-11-06T21:15:00Z",
  receipt: RECEIPT_LEGACY,
};

function apiResponse(urlPath, searchParams) {
  switch (urlPath) {
    case "/v1/status":
      return {
        filings: 6,
        bulk_filings: 0,
        transactions: 4,
        transactions_known_now: 3,
        form144_notices: 0,
        schedule13_filings: 0,
        contest_filings: 0,
        trading_arrangements: 0,
        earliest_accepted: "2025-11-06T21:15:00Z",
        latest_accepted: "2026-03-24T20:42:00Z",
        migrations: ["0049"],
      };

    case "/v1/sources":
      return {
        today: "2026-03-25",
        checked_at: "2026-03-25T14:00:00Z",
        sources: [
          {
            key: "ownership",
            label: "Forms 3, 4 and 5",
            rows: 4,
            earliest: "2025-11-06",
            latest: "2026-03-24",
            loaded_at: "2026-03-25T13:55:00Z",
            expect_days: 4,
            state: "current",
            days_behind: 1,
            detail: null,
            lag: "Within two business days of the trade",
            coverage: "Fictional example dataset",
          },
        ],
        builds: [],
      };

    case "/v1/company":
      return {
        cik: COMPANY_CIK,
        name: COMPANY_NAME,
        ticker: COMPANY_TICKER,
        former_names: [],
        filings: 4,
        first_on: "2025-11-06",
        last_on: "2026-03-24",
        insiders: [
          {
            owner_cik: 9000201,
            name: "Mara Lindholm",
            director: true,
            officer: true,
            ten_percent_owner: false,
            other: false,
            titles: ["Chief Executive Officer"],
            first_on: "2026-03-16",
            last_on: "2026-03-24",
            filings: 2,
          },
          {
            owner_cik: 9000202,
            name: "Devon Alverez",
            director: true,
            officer: false,
            ten_percent_owner: false,
            other: false,
            titles: [],
            first_on: "2026-02-18",
            last_on: "2026-02-18",
            filings: 1,
          },
          {
            owner_cik: 9000203,
            name: "Sora Takahashi",
            director: false,
            officer: true,
            ten_percent_owner: false,
            other: false,
            titles: ["Chief Financial Officer"],
            first_on: "2025-11-06",
            last_on: "2025-11-06",
            filings: 1,
          },
        ],
        trades: [
          {
            transaction_date: "2026-03-13",
            code: "P",
            owner_name: "Mara Lindholm",
            shares: 1500,
            price: 18.45,
            value: 27675,
            receipt: RECEIPT_AMEND,
          },
          {
            transaction_date: "2026-02-17",
            code: "P",
            owner_name: "Devon Alverez",
            shares: 600,
            price: 17.85,
            value: 10710,
            receipt: RECEIPT_DEVON,
          },
          {
            transaction_date: "2025-11-05",
            code: "P",
            owner_name: "Sora Takahashi",
            shares: 400,
            price: 16.25,
            value: 6500,
            receipt: RECEIPT_LEGACY,
          },
        ],
        flow: { days: [], implausible_rows_left_out: 0 },
      };

    case "/v1/events":
      return { total: 0, limit: 15, offset: 0, built_at: "2026-03-25T13:55:00Z", events: [] };

    case "/v1/trades":
      return {
        marks: [
          {
            day: "2026-03-13",
            code: "P",
            value: 27675,
            shares: 1500,
            price: 18.45,
            trades: 1,
            owner_cik: 9000201,
            owner_name: "Mara Lindholm",
            issuer_cik: COMPANY_CIK,
            issuer_name: COMPANY_NAME,
            ticker: COMPANY_TICKER,
            url: RECEIPT_AMEND.url,
          },
          {
            day: "2026-02-17",
            code: "P",
            value: 10710,
            shares: 600,
            price: 17.85,
            trades: 1,
            owner_cik: 9000202,
            owner_name: "Devon Alverez",
            issuer_cik: COMPANY_CIK,
            issuer_name: COMPANY_NAME,
            ticker: COMPANY_TICKER,
            url: RECEIPT_DEVON.url,
          },
        ],
      };

    case "/v1/prices":
      return { symbol: null, days: [] };

    case "/v1/officials/trades":
      return { total: 0, limit: 200, offset: 0, trades: [], use_limits: "" };

    case "/v1/models/score":
      return { caveat: "", scores: [] };

    case "/v1/company/context":
      return {
        cik: COMPANY_CIK,
        industry: null,
        peers: { basis: "none", period: null, total: 0, items: [] },
        former_names: [],
        financials: {
          metrics: [],
          annual: [],
          shares_outstanding: null,
        },
        status: [],
        badge: null,
        eight_k: { total: 0, filings: [] },
        contests: { total: 0, filings: [] },
        form144: { total: 0, notices: [] },
        plans: { total: 0, rows: [] },
      };

    case "/v1/company/as-of": {
      const date = searchParams.get("date") ?? "2026-03-17";
      return {
        cik: COMPANY_CIK,
        as_of: date,
        window_from: "2025-03-17",
        cutoff: "2026-03-18T03:59:59Z",
        then_total: 3,
        then: [ROW_MARA_BEFORE, ROW_DEVON, ROW_SORA],
        late_total: 0,
        late: [],
        corrections_total: 1,
        corrections: [
          {
            before: ROW_MARA_BEFORE,
            after: ROW_MARA_AFTER,
            changed: ["shares", "shares_after"],
          },
        ],
        restated_unchanged: 0,
        holdings_total: 1,
        holdings: [
          {
            owner_cik: 9000201,
            owner_name: "Mara Lindholm",
            direct_indirect: "D",
            then: {
              shares: 8200,
              transaction_date: "2026-03-13",
              receipt: RECEIPT_ORIG,
            },
            now: {
              shares: 8500,
              transaction_date: "2026-03-13",
              receipt: RECEIPT_AMEND,
            },
          },
        ],
        holdings_same: 2,
        held_back_total: 0,
        held_back: [],
        stakes: {
          coverage_from: "2024-12-23",
          then_total: 0,
          then: [],
          exited_then: 0,
          changes_total: 0,
          changes: [],
          unchanged: 0,
          undated_after: 0,
        },
        list_cap: 500,
      };
    }

    case "/v1/filing":
      return {
        accession: ACC_AMEND,
        form_type: "4/A",
        kind: "ownership",
        filer_cik: 9000201,
        accepted_at: "2026-03-24T20:42:10Z",
        accepted_time_et: "16:42:10",
        known_on: "2026-03-24",
        filing_date_only: false,
        source: "xml",
        source_url: `https://www.sec.gov/Archives/edgar/data/${COMPANY_CIK}/${ACC_AMEND.replace(/-/g, "")}/fictional-form4a.xml`,
        fetched_at: "2026-03-24T20:45:00Z",
        raw_sha256: null,
        url: RECEIPT_AMEND.url,
        issuer_cik: COMPANY_CIK,
        issuer_name: COMPANY_NAME,
        ticker: COMPANY_TICKER,
        owners: [
          {
            cik: 9000201,
            name: "Mara Lindholm",
            roles: "Chief Executive Officer, director",
          },
        ],
        rows: [
          {
            row: ROW_MARA_AFTER,
            replaces: {
              row: ROW_MARA_BEFORE,
              changed: ["shares", "shares_after"],
            },
            replaced_by: null,
          },
        ],
        held_rows: [],
        amends: {
          amendment: RECEIPT_AMEND,
          form_type: "4/A",
          original_accession: ACC_ORIG,
          replaces_accession: ACC_ORIG,
          outcome: "loaded",
          reason: "matched original Form 4 by issuer, owner, and original submission date",
        },
        amended_by: [],
        comparisons: [
          {
            earlier: {
              receipt: RECEIPT_ORIG,
              form_type: "4",
              accepted_time_et: "17:08:00",
            },
            later: {
              receipt: RECEIPT_AMEND,
              form_type: "4/A",
              accepted_time_et: "16:42:10",
            },
            reason: "matched original Form 4 by issuer, owner, and original submission date",
            changed: [
              {
                before: ROW_MARA_BEFORE,
                after: ROW_MARA_AFTER,
                changed: ["shares", "shares_after"],
              },
            ],
            unchanged: 0,
            added: [],
            not_repeated: [],
          },
        ],
        sections: [],
        events: [],
      };

    case "/v1/holders":
      return {
        holders: {
          cik: COMPANY_CIK,
          period: "2025-12-31",
          outstanding: { shares: 2000000, as_of: "2025-12-31" },
          total_lines: 5,
          managers_13f: 2,
          stakes_listed: 0,
          stakes_exited: 0,
          insiders_listed: 3,
          insider_filings: 4,
          insider_latest_filed_on: "2026-03-24",
          insider_details_missing: 1,
          rows: [
            {
              name: "Harborline Asset Management LLC",
              ciks: [9000301],
              linked_by: "cik",
              roles: null,
              shares: 120000,
              sources: [
                {
                  kind: "13f",
                  as_of: "2025-12-31",
                  filed_on: "2026-02-13",
                  shares: 120000,
                  percent: 6.0,
                  detail: "13F report",
                  receipt: secUrl(9000301, ACC_13F_A),
                  security_title: null,
                  not_repeated_in: null,
                  from_holding: false,
                },
              ],
            },
            {
              name: "Alder Ridge Capital Partners LP",
              ciks: [9000302],
              linked_by: "cik",
              roles: null,
              shares: 45000,
              sources: [
                {
                  kind: "13f",
                  as_of: "2025-12-31",
                  filed_on: "2026-02-13",
                  shares: 45000,
                  percent: 2.25,
                  detail: "13F report",
                  receipt: secUrl(9000302, ACC_13F_B),
                  security_title: null,
                  not_repeated_in: null,
                  from_holding: false,
                },
              ],
            },
            {
              name: "Mara Lindholm",
              ciks: [9000201],
              linked_by: "cik",
              roles: "Chief Executive Officer, director",
              shares: 8500,
              sources: [
                {
                  kind: "form4",
                  as_of: "2026-03-13",
                  filed_on: "2026-03-24",
                  shares: 8500,
                  percent: null,
                  detail: "Common Stock · owned directly",
                  receipt: RECEIPT_AMEND.url,
                  security_title: "Common Stock",
                  not_repeated_in: null,
                  from_holding: false,
                },
                {
                  kind: "form4",
                  as_of: "2026-03-13",
                  filed_on: "2026-03-16",
                  shares: 4000,
                  percent: null,
                  detail:
                    "Common Stock · owned indirectly · By Cedar Family Trust · Form 4 holding; not repeated in the later filing of 2026-03-24",
                  receipt: RECEIPT_ORIG.url,
                  security_title: "Common Stock",
                  not_repeated_in: "2026-03-24",
                  from_holding: true,
                },
                {
                  kind: "form4",
                  as_of: "2026-03-13",
                  filed_on: "2026-03-16",
                  shares: 2500,
                  percent: null,
                  detail: "Class B Common Stock · owned indirectly · By Pine Voting Trust · Form 4 holding",
                  receipt: RECEIPT_ORIG.url,
                  security_title: "Class B Common Stock",
                  not_repeated_in: null,
                  from_holding: true,
                },
              ],
            },
            {
              name: "Devon Alverez",
              ciks: [9000202],
              linked_by: "cik",
              roles: "director",
              shares: 3100,
              sources: [
                {
                  kind: "form4",
                  as_of: "2026-02-17",
                  filed_on: "2026-02-18",
                  shares: 3100,
                  percent: null,
                  detail: "Common Stock · owned directly",
                  receipt: RECEIPT_DEVON.url,
                  security_title: "Common Stock",
                  not_repeated_in: null,
                  from_holding: false,
                },
              ],
            },
            {
              name: "Sora Takahashi",
              ciks: [9000203],
              linked_by: "cik",
              roles: "Chief Financial Officer",
              shares: 1800,
              sources: [
                {
                  kind: "form4",
                  as_of: "2025-11-05",
                  filed_on: "2025-11-06",
                  shares: 1800,
                  percent: null,
                  detail: "owned directly",
                  receipt: RECEIPT_LEGACY.url,
                  security_title: null,
                  not_repeated_in: null,
                  from_holding: false,
                },
              ],
            },
          ],
        },
      };

    case "/v1/holdings/company":
      return { holders: null };

    case "/v1/funds/company":
      return { funds: null };

    case "/v1/holdings/changes":
      return { changes: null };

    case "/v1/votes/company":
      return {
        cik: COMPANY_CIK,
        name: COMPANY_NAME,
        note: "",
        coverage: [],
        seasons: [],
        season: null,
        meetings: [],
      };

    default:
      return null;
  }
}

// ---- Static + mock API HTTP server ----------------------------------------

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".json": "application/json; charset=utf-8",
};

function startServer() {
  return new Promise((resolveServer, rejectServer) => {
    const server = createServer((req, res) => {
      const u = new URL(req.url ?? "/", "http://127.0.0.1");
      if (u.pathname.startsWith("/v1/")) {
        const body = apiResponse(u.pathname, u.searchParams);
        if (body === null) {
          res.writeHead(404, { "Content-Type": "application/json; charset=utf-8" });
          res.end(JSON.stringify({ error: `Unmocked endpoint: ${u.pathname}` }));
          return;
        }
        res.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
        res.end(JSON.stringify(body));
        return;
      }
      const rel = u.pathname === "/" ? "index.html" : u.pathname.replace(/^\/+/, "");
      const filePath = resolve(DIST, rel);
      if (!filePath.startsWith(DIST) || !existsSync(filePath)) {
        res.writeHead(404);
        res.end("Not found");
        return;
      }
      res.writeHead(200, { "Content-Type": MIME[extname(filePath)] ?? "application/octet-stream" });
      res.end(readFileSync(filePath));
    });
    server.on("error", rejectServer);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolveServer({ server, baseUrl: `http://127.0.0.1:${addr.port}` });
    });
  });
}

// ---- Headless Chromium CDP driver (zero dependencies) ---------------------

function findBrowser() {
  if (process.env.CHROME_PATH) {
    if (!existsSync(process.env.CHROME_PATH)) {
      throw new Error(`CHROME_PATH does not exist: ${process.env.CHROME_PATH}`);
    }
    return process.env.CHROME_PATH;
  }
  const candidates = [
    "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
    "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ];
  for (const p of candidates) {
    if (existsSync(p)) return p;
  }
  return null;
}

function launchHeadless(browserPath, profileDir) {
  return new Promise((resolveBrowser, rejectBrowser) => {
    const args = [
      "--headless=new",
      "--disable-gpu",
      "--disable-extensions",
      "--no-first-run",
      "--no-default-browser-check",
      "--hide-scrollbars",
      "--force-color-profile=srgb",
      "--lang=en-US",
      "--remote-debugging-port=0",
      `--user-data-dir=${profileDir}`,
      "about:blank",
    ];
    const child = spawn(browserPath, args, { stdio: ["ignore", "pipe", "pipe"] });
    let stderr = "";
    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        child.kill();
        rejectBrowser(new Error(`Timed out waiting for headless browser DevTools URL.\n${stderr}`));
      }
    }, 15_000);
    child.stderr.on("data", (chunk) => {
      stderr += chunk.toString("utf8");
      const m = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (m && !settled) {
        settled = true;
        clearTimeout(timer);
        resolveBrowser({ child, wsUrl: m[1] });
      }
    });
    child.on("error", (err) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        rejectBrowser(err);
      }
    });
    child.on("exit", (code) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        rejectBrowser(new Error(`Headless browser exited early (code ${code}).\n${stderr}`));
      }
    });
  });
}

class CdpClient {
  constructor(ws) {
    this.ws = ws;
    this.nextId = 1;
    this.pending = new Map();
    ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(String(ev.data));
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve: res, reject: rej } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) rej(new Error(`CDP error (${msg.error.code}): ${msg.error.message}`));
        else res(msg.result);
      }
    });
  }

  static async connect(wsUrl) {
    const ws = new WebSocket(wsUrl);
    await new Promise((res, rej) => {
      ws.addEventListener("open", res, { once: true });
      ws.addEventListener("error", rej, { once: true });
    });
    return new CdpClient(ws);
  }

  send(method, params = {}, sessionId = undefined) {
    const id = this.nextId++;
    const payload = sessionId ? { id, method, params, sessionId } : { id, method, params };
    return new Promise((resolveCall, rejectCall) => {
      this.pending.set(id, { resolve: resolveCall, reject: rejectCall });
      this.ws.send(JSON.stringify(payload));
    });
  }

  close() {
    this.ws.close();
  }
}

async function evalInPage(cdp, sessionId, expression) {
  const res = await cdp.send(
    "Runtime.evaluate",
    { expression, awaitPromise: true, returnByValue: true },
    sessionId,
  );
  if (res.exceptionDetails) {
    throw new Error(`Page evaluation failed: ${res.exceptionDetails.text}`);
  }
  return res.result?.value;
}

async function waitFor(cdp, sessionId, predicateExpr, label, timeoutMs = 10_000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    const ok = await evalInPage(cdp, sessionId, predicateExpr);
    if (ok) return;
    await new Promise((r) => setTimeout(r, 80));
  }
  const text = await evalInPage(cdp, sessionId, "document.body.innerText.slice(0, 600)");
  throw new Error(`Timed out waiting for ${label}. Page text:\n${text}`);
}

async function setViewport(cdp, sessionId, width, height, scale = 1.5) {
  await cdp.send(
    "Emulation.setDeviceMetricsOverride",
    { width, height, deviceScaleFactor: scale, mobile: width < 600 },
    sessionId,
  );
}

async function captureClip(cdp, sessionId, clip, outFile) {
  const { data } = await cdp.send(
    "Page.captureScreenshot",
    {
      format: "png",
      fromSurface: true,
      captureBeyondViewport: true,
      clip: { x: clip.x, y: clip.y, width: clip.width, height: clip.height, scale: 1 },
    },
    sessionId,
  );
  writeFileSync(outFile, Buffer.from(data, "base64"));
}

async function checkLayout(cdp, sessionId, label) {
  const desktop = await evalInPage(
    cdp,
    sessionId,
    `(() => ({
      scrollW: document.documentElement.scrollWidth,
      innerW: window.innerWidth,
      errors: [...document.querySelectorAll('.error')].map((e) => e.textContent.trim()),
    }))()`,
  );
  if (desktop.errors.length > 0) {
    throw new Error(`${label} rendered error banner(s): ${desktop.errors.join("; ")}`);
  }
  if (desktop.scrollW > desktop.innerW + 2) {
    throw new Error(`${label} overflows horizontally on desktop (${desktop.scrollW} > ${desktop.innerW})`);
  }
}

async function checkNarrowLayout(cdp, sessionId, url, readyExpr, label) {
  await setViewport(cdp, sessionId, 420, 900, 1);
  await cdp.send("Page.navigate", { url }, sessionId);
  await waitFor(cdp, sessionId, readyExpr, `${label} (narrow)`);
  await new Promise((r) => setTimeout(r, 150));
  const m = await evalInPage(
    cdp,
    sessionId,
    `(() => {
      const tables = [...document.querySelectorAll('table')];
      const bodyScroll = document.documentElement.scrollWidth;
      const cards = [...document.querySelectorAll('.card')].map((c) => ({
        w: Math.round(c.getBoundingClientRect().width),
        sw: c.scrollWidth,
      }));
      return { innerW: window.innerWidth, bodyScroll, tables: tables.length, cards };
    })()`,
  );
  console.log(`Narrow layout check (420px) for ${label}: innerW=${m.innerW}, scrollW=${m.bodyScroll}, tables=${m.tables}`);
}

async function main() {
  if (!existsSync(join(DIST, "index.html"))) {
    console.error("web/dist/index.html is missing. Run `npm run build` inside web/ first.");
    process.exit(1);
  }
  const browserPath = findBrowser();
  if (!browserPath) {
    console.error("No Chromium, Chrome, or Edge executable found. Set CHROME_PATH and re-run.");
    process.exit(1);
  }
  mkdirSync(OUT_DIR, { recursive: true });
  const profileDir = mkdtempSync(join(tmpdir(), "oe-worked-example-"));
  const { server, baseUrl } = await startServer();
  let child;
  let cdp;
  const onSignal = (sig) => {
    if (child && child.exitCode === null) child.kill();
    server.close();
    try {
      rmSync(profileDir, { recursive: true, force: true });
    } catch {
      // Best-effort cleanup on interruption.
    }
    process.exit(sig === "SIGINT" ? 130 : 143);
  };
  process.once("SIGINT", onSignal);
  process.once("SIGTERM", onSignal);
  try {
    const launched = await launchHeadless(browserPath, profileDir);
    child = launched.child;
    cdp = await CdpClient.connect(launched.wsUrl);

    const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
    await cdp.send("Page.enable", {}, sessionId);
    await cdp.send("Runtime.enable", {}, sessionId);
    await cdp.send(
      "Emulation.setEmulatedMedia",
      { features: [{ name: "prefers-color-scheme", value: "light" }] },
      sessionId,
    );

    const DESKTOP_W = 1120;

    // 1. Earlier date (2026-03-17) in Then vs. now (AsOfPanel)
    const url1 = `${baseUrl}/#/company?cik=${COMPANY_CIK}&tab=replay&as_of=2026-03-17`;
    await setViewport(cdp, sessionId, DESKTOP_W, 1100, 1.5);
    await cdp.send("Page.navigate", { url: url1 }, sessionId);
    const ready1 = `document.body.innerText.includes('Northwind Valve Technologies') &&
      document.body.innerText.includes('Corrected later (1)') &&
      document.body.innerText.includes('Holdings on that day: then and now (1)') &&
      !document.body.innerText.includes('Connecting…')`;
    await waitFor(cdp, sessionId, ready1, "Then vs. now (2026-03-17)");
    // Open the "Rows public by 2026-03-17" disclosure so the earlier balance row is visible.
    await evalInPage(
      cdp,
      sessionId,
      `(() => {
        const d = document.querySelector('#then-vs-now details');
        if (d) d.open = true;
      })()`,
    );
    await new Promise((r) => setTimeout(r, 150));
    await checkLayout(cdp, sessionId, "Picture 1 (Then vs. now)");
    const clip1 = await evalInPage(
      cdp,
      sessionId,
      `(() => {
        const head = document.querySelector('.company-head').getBoundingClientRect();
        const card = document.querySelector('#then-vs-now').getBoundingClientRect();
        // End cleanly right above the empty "Large stakes" heading so the screenshot stays focused.
        const h3s = [...document.querySelectorAll('#then-vs-now h3')];
        const stakesH3 = h3s.find((h) => h.textContent.includes('Large stakes'));
        const bottom = stakesH3 ? stakesH3.getBoundingClientRect().top - 12 : card.bottom + 14;
        const pad = 16;
        return {
          x: Math.max(0, Math.floor(Math.min(head.left, card.left) - pad)),
          y: Math.max(0, Math.floor(head.top - pad)),
          width: Math.min(window.innerWidth, Math.ceil(card.width + pad * 2)),
          height: Math.ceil(bottom - (head.top - pad)),
        };
      })()`,
    );
    const file1 = join(OUT_DIR, "worked-example-1-earlier-date.png");
    await captureClip(cdp, sessionId, clip1, file1);
    console.log(`Captured ${file1} (${clip1.width}x${clip1.height})`);

    // 2. Later date (2026-03-19) Form 4/A filing receipt & row diff
    const url2 = `${baseUrl}/#/filing?accession=${ACC_AMEND}`;
    await setViewport(cdp, sessionId, DESKTOP_W, 1200, 1.5);
    await cdp.send("Page.navigate", { url: url2 }, sessionId);
    const ready2 = `document.body.innerText.includes('4/A · ${ACC_AMEND}') &&
      document.body.innerText.includes('What changed from 4 ${ACC_ORIG}') &&
      document.body.innerText.includes('Replaces a row of ${ACC_ORIG}') &&
      !document.body.innerText.includes('Connecting…')`;
    await waitFor(cdp, sessionId, ready2, "Form 4/A receipt");
    await new Promise((r) => setTimeout(r, 150));
    await checkLayout(cdp, sessionId, "Picture 2 (Form 4/A receipt)");
    const clip2 = await evalInPage(
      cdp,
      sessionId,
      `(() => {
        const main = document.querySelector('main');
        const heading = main.querySelector('h2').getBoundingClientRect();
        const cards = [...main.querySelectorAll('.card')];
        // Include through "What it says" (skip empty "Events that cite it" card at the bottom).
        const whatItSays = cards.find((c) => c.querySelector('h2')?.textContent.trim() === 'What it says');
        const endRect = (whatItSays ?? cards[cards.length - 1]).getBoundingClientRect();
        const pad = 16;
        return {
          x: Math.max(0, Math.floor(endRect.left - pad)),
          y: Math.max(0, Math.floor(heading.top - pad)),
          width: Math.min(window.innerWidth, Math.ceil(endRect.width + pad * 2)),
          height: Math.ceil(endRect.bottom + pad - (heading.top - pad)),
        };
      })()`,
    );
    const file2 = join(OUT_DIR, "worked-example-2-amendment-receipt.png");
    await captureClip(cdp, sessionId, clip2, file2);
    console.log(`Captured ${file2} (${clip2.width}x${clip2.height})`);

    // 3. Company Holders & Funds ("Who holds it") — untouched holding rows + coverage gap
    const url3 = `${baseUrl}/#/company?cik=${COMPANY_CIK}&tab=holders`;
    await setViewport(cdp, sessionId, DESKTOP_W, 1600, 1.5);
    await cdp.send("Page.navigate", { url: url3 }, sessionId);
    const ready3 = `document.body.innerText.includes('Who holds it') &&
      document.body.innerText.includes('1 is missing details, so the insider list may be incomplete.') &&
      document.body.innerText.includes('Cedar Family Trust') &&
      document.body.innerText.includes('Pine Voting Trust') &&
      !document.body.innerText.includes('Connecting…')`;
    await waitFor(cdp, sessionId, ready3, "Who holds it (HolderView)");
    await new Promise((r) => setTimeout(r, 150));
    await checkLayout(cdp, sessionId, "Picture 3 (Who holds it)");
    const clip3 = await evalInPage(
      cdp,
      sessionId,
      `(() => {
        const cards = [...document.querySelectorAll('.card')];
        const card = cards.find((c) => c.querySelector('h2')?.textContent.trim() === 'Who holds it');
        const r = card.getBoundingClientRect();
        const pad = 16;
        return {
          x: Math.max(0, Math.floor(r.left - pad)),
          y: Math.max(0, Math.floor(r.top + window.scrollY - pad)),
          width: Math.min(window.innerWidth, Math.ceil(r.width + pad * 2)),
          height: Math.ceil(r.height + pad * 2),
        };
      })()`,
    );
    const file3 = join(OUT_DIR, "worked-example-3-holders-coverage.png");
    await captureClip(cdp, sessionId, clip3, file3);
    console.log(`Captured ${file3} (${clip3.width}x${clip3.height})`);

    // Verify narrow-width rendering on all three pages (420px).
    await checkNarrowLayout(cdp, sessionId, url1, ready1, "Picture 1");
    await checkNarrowLayout(cdp, sessionId, url2, ready2, "Picture 2");
    await checkNarrowLayout(cdp, sessionId, url3, ready3, "Picture 3");
  } finally {
    process.off("SIGINT", onSignal);
    process.off("SIGTERM", onSignal);
    if (cdp) {
      await cdp.send("Browser.close").catch(() => {});
      cdp.close();
    }
    if (child && child.exitCode === null) {
      await new Promise((res) => {
        const timer = setTimeout(() => {
          child.kill();
          res();
        }, 3000);
        child.once("exit", () => {
          clearTimeout(timer);
          res();
        });
      });
    }
    server.close();
    try {
      rmSync(profileDir, { recursive: true, force: true, maxRetries: 6, retryDelay: 200 });
    } catch {
      // Best-effort cleanup of temp Chrome profile on Windows.
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
