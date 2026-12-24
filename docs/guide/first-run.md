# First run

From a fresh copy to a working app on a day of real filings, in one command. You need the tools from [Install](install.md) and the `.env` line with your SEC contact.

## One command

In PowerShell, in the `Ownership` folder:

```powershell
.\scripts\start.ps1 -Update -Quick
```

It does, in order:

1. starts Docker Desktop and the database (PostgreSQL 16, reachable from this computer only);
2. builds `oe` (the first build takes several minutes);
3. creates the tables;
4. downloads the filings of the **newest day the SEC has published** (its daily index can be a few days late): Forms 3/4/5, Form 144, Schedule 13D/G, contested-proxy filings and 10-Q/10-K insider-plan pages, at most 8 requests a second;
5. loads them, builds the name index, the investor registry and the events;
6. installs and builds the web app and the browser extension (once);
7. starts the app at <http://127.0.0.1:8730> and opens your browser, already signed in.

`-Quick` leaves out the quarterly fund data sets (13F and N-PORT) and the companies' former names (about 2 GB together) so the first run stays short; the next run without `-Quick` adds them.

**Measured** on 2026-12-11 on a Windows laptop, from `git clone` to the app answering, following this page: **3 min 14 s** (build 1 min, downloads 2 min for 2026-12-04: 561 Forms 3/4/5, 149 Form 144s, 52 Schedule 13D/Gs, 3 contest filings, 19 periodic reports; loading and building 56 events a few seconds). The Rust and npm package caches were already on that computer; on a new computer add the tool installs and a few more minutes for the first build to download its packages.

Keep the window open while you use the app; **Ctrl+C** stops it. Next time, `.\scripts\start.ps1` alone starts it again in seconds.

## What you will see

The app opens on the home page with one search box. With one day loaded:

- **Latest events** lists what the rules found that day: planned insider sales, new 13Ds, insiders' plan terminations, perhaps a cluster of insider buys. Each event has its filing.
- **Search** finds any company, insider or fund that filed that day. Open a company to see its insiders, their trades on the reported price, and who holds it.
- Click any **receipt** (a filing link) to open the filing's page: when it became public, where the stored copy came from, what amended it, and the events that cite it. The small ↗ beside it opens the SEC's copy.
- **Data health** (*More* menu) says how recent each source is. With one day, most say how little is loaded; that is expected.

Some pages are empty until more is loaded: History needs a price file, Congress needs the House reports, funds need the 13F data sets.

## Check a correction

Open an insider filing from a receipt. **Day before** and **Public date** replay the company at the end of two New York days. These are whole days, so other filings can also affect the comparison. A single download can leave the earlier day empty.

When linked rows differ, use **Compare linked rows** under **What it says**. Pick a field such as shares or price to see only the affected rows. Check the original row numbers and both filings, since reordering can look like a correction. Unapplied amendments stay separate.

## Load more

Each of these adds to what is there; run them when you like, one at a time.

| To get | Run | Takes (measured here) |
| --- | --- | --- |
| Every filing since the last run, and the fund data sets | `.\scripts\update.ps1` | about 10 minutes a day of filings; the first fund download most of an hour |
| Insider trades since 2015 | `.\target\release\oe.exe bulk-insider --from 2015q1` | about 30 minutes, 2.5 GB of database |
| Form 144, 13D/G, proxy and plan history | the commands in [History of the other forms](../how-to-run.md#history-of-the-other-forms) | many hours; run them in your own window |
| House members' trades | [Public officials](../how-to-run.md#3d-public-officials-house-members-trade-reports-first-step) (you must acknowledge the limits on their use) | about 2 hours |
| What happened after events | your own price file: [What happened after?](../how-to-run.md#what-happened-after-prices-and-the-history-page) | minutes |

After a large load, `.\scripts\update.ps1` (or the commands it lists at the end) rebuilds the events and the name index.

## If something does not work

| You see | Do |
| --- | --- |
| `Set $env:OE_USER_AGENT or create .env` | create the `.env` line from [Install](install.md#your-sec-contact-line) |
| `Docker did not start within 5 minutes` | start Docker Desktop by hand, accept its terms, run the command again |
| `port 8730 is already in use` | an `oe serve` is already running: use its window, or close it; `-Port 8731` uses another port |
| `the build failed` | run `cargo build --release -p oe-cli` to see why; often the C++ build tools are missing (see [Install](install.md)) |
| `no daily index for ...` | the SEC publishes a day's index in the evening; weekends and holidays have none. `.\scripts\update.ps1 -From 2026-12-10` picks another day |
| The app says it is not signed in | open the latest link `oe serve` printed, or run `.\scripts\start.ps1` again |

Everything you download stays in the `data` folder and the database; nothing is uploaded.
