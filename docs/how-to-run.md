# How to run the Ownership Engine

Everything below is PowerShell on Windows, run from the repository folder (the folder that holds `Cargo.toml`).

## 1. One-time setup

**Without Rust (prebuilt binaries):** once a release is published on [GitHub Releases](https://github.com/MaxMil45/Ownership/releases), download the archive for your platform (`windows-msvc.zip`, `apple-darwin.tar.gz`, or `linux-gnu.tar.gz`) and `SHA256SUMS.txt`, check the hash, unpack it, and run `oe --version` (or `.\oe.exe --version` on Windows). Then set `OE_USER_AGENT` as in step 2 below. For the database and web app without Rust or Node, see "With Docker only" below.

**From source:**

1. **Rust**: install from [rustup.rs](https://rustup.rs) (it asks for the Visual Studio C++ build tools if they are missing).
2. **Your SEC contact**: the SEC requires a name and email on every request (no account or key). Put one line in `.env` (git ignores it):

   ```powershell
   $env:OE_USER_AGENT = "Your Name your.email@example.com"
   ```

   `oe` reads the environment variable, not the file. Load it into the current terminal with:

   ```powershell
   Get-Content .env -Raw | Invoke-Expression
   ```

3. **Build** (release is faster for big folders):

   ```powershell
   cargo build --release -p oe-cli
   ```

   The program is then `.\target\release\oe.exe`. `.\target\release\oe.exe help` lists every command. You can also use `cargo run -p oe-cli -- <command>` instead.

4. **Optional, PostgreSQL** (only for the database commands): start Docker Desktop, then

   ```powershell
   docker-compose -f docker/compose.yaml up -d
   $env:DATABASE_URL = "postgres://oe:oe_dev_only@127.0.0.1:55432/ownership"
   ```

## 2. The quick way: one day, every source

```powershell
.\scripts\run-day.ps1 -Date 2026-11-18
```

It downloads that day's Form 4s, Form 144s, Schedule 13D/Gs, contested proxy headers and 10-Q/10-K Item 408 pages (the first 25 per form; add `-All` for everything, which can take many minutes on busy days), then prints every event found in everything downloaded so far. It loads `.env` itself if `OE_USER_AGENT` is not set.

## 3. Command by command

Set a short name for the program first: `$oe = ".\target\release\oe.exe"`.

| What | Download | Find events |
| --- | --- | --- |
| **Insider trades** (Form 4): several insiders buying in a short window | `& $oe daily-form4 2026-11-18 --all` (all companies, one day) or `& $oe recent-form4 AAPL --limit 50` (one company) | `& $oe cluster-buys data/form4/0000320193` (one company's folder) |
| **Planned insider sales** (Form 144) | `& $oe daily-form144 2026-11-18 --all` | `& $oe planned-sales data/form144` |
| **Large holders** (Schedule 13D/13G): new 13Ds, and holders switching from passive to active | `& $oe daily-13dg 2026-11-18 --all --include-amendments` | `& $oe activist-events data/sched13` |
| **Proxy contests** (PREC14A, DEFC14A, PREN14A, DFAN14A ...) | `& $oe daily-proxy 2026-05-18 --all` | `& $oe proxy-contests data/proxy` |
| **Insider plan terminations** (10-Q/10-K Item 408) | `& $oe daily-periodic 2026-11-05 --all` (several minutes on a reporting-deadline day) | `& $oe plan-terminations data/periodic` |
| **Live** feeds (Form 4, Form 144, 13D/G, proxy contests) | `& $oe follow` (polls every 30 s until Ctrl-C; `--polls 2` to stop after two; `--forms 4,144` to pick feeds) | the commands above, or `& $oe follow --alert` to alert as filings arrive |
| **Everything** | any of the above | `& $oe alerts` (every rule, every folder; see section 3b) |

Looking at a single file: `parse-form4`, `parse-form144`, `parse-13`, `parse-408` (each takes a file path).

Downloads go to `data/` (not committed), one folder per company CIK, each filing with a `.meta.txt` note of when the SEC accepted it. Commands never download the same filing twice. Weekends and holidays have no index ("no daily index for ...").

Useful options: `--limit <n>` / `--all`, `--to <date>` (every weekday of a range; holidays are skipped), `--out <folder>`, `--include-amendments`; for rules, `--min-value` (Form 144, dollars), `--min-percent` (13D), `--window` and `--min` (cluster buys).

## 3b. Alerts

`& $oe alerts` runs every rule over the `data/` folders and shows each **new** event once, with links to the SEC filings it rests on. Run it again and it shows only what is new since (it keeps a log in `data/alerts/sent.tsv`). Only events from the last 3 days count (`--max-age 7` for a week); `--dry-run` shows what would happen and records nothing.

To get alerts in Discord, create a webhook in your Discord channel (Channel settings, Integrations, Webhooks) and put its URL in `.env`, next to your SEC contact. Treat the URL like a password:

```powershell
$env:OE_DISCORD_WEBHOOK_URL = "https://discord.com/api/webhooks/..."
```

`OE_ALERT_WEBHOOK_URL` does the same for any service that accepts JSON (Zapier, Make, n8n, your own server); each alert arrives as one JSON object. With a destination set, alerts go there instead of the screen.

**Email.** `oe alerts` and `oe follow --alert` can also send email, with a built-in mail client (no extra program). Set three variables, in the same place as the others:

```powershell
$env:OE_SMTP_URL = "smtps://you%40example.com:YOUR-APP-PASSWORD@smtp.example.com:465"
$env:OE_ALERT_EMAIL_FROM = "you@example.com"
$env:OE_ALERT_EMAIL_TO = "you@example.com, a-friend@example.com"
```

`smtps://...:465` is TLS from the first byte; `smtp://...:587` starts plain and requires STARTTLS (the password is never sent without TLS to another computer; plain `smtp://` works only to this computer). In the user name and password write `@` as `%40`, `:` as `%3A`, `%` as `%25`. Most providers need an *app password* rather than your normal one (Gmail: Google Account, Security, App passwords; Outlook and others have the same). One email carries every alert chosen in that pass (at most 50 each), with the filings' links; a failed send is tried again on the next run, and `--dry-run` shows what would be emailed. Nothing here prints the URL or password.

`& $oe digest [2026-12-10] --to email` sends one summary of a whole day (default today): every event that became known that US Eastern day, grouped by kind, watchlist hits first, largest amounts first, each with a filing link. Without `--to email` it prints. A day is emailed once; `--force` sends it again. It reads the same folders and `--db` history as `oe alerts` and takes the same `--watchlist`.

To get only the companies and people you care about, make a text file, for example `watchlist.txt`:

```text
ticker AAPL
issuer 320193        # a company by CIK
insider 1494730      # a person or fund by CIK
name Elliott         # any holder or insider whose name contains this
rule activist.new_13d@1
```

and add `--watchlist watchlist.txt`. For alerts within about a minute or two of filing, leave this running. It follows Form 4s, Form 144s, 13D/13Gs and contested proxies; 10-Q/10-K plan terminations still come only from `daily-periodic` the next day:

```powershell
& $oe follow --alert --watchlist watchlist.txt
```

At start it indexes every saved filing's acceptance date (about 80 seconds with the full history), and each alert pass then reads only the filings of the last 14 days; with `--db` the rules take older history from the database. `--until 2026-11-23T23:00:00Z` stops it at a time.

**How fast are the alerts?** Every delivery is logged in `data/alerts/delivered.tsv`. `& $oe alert-delays` reports, for one day, how long after SEC acceptance the filings were saved and the alerts went out (median, 90%, slowest, share within 5 minutes); `--since <UTC time>` leaves out the filings the first poll caught up on. To measure a whole trading day, start this on a weekday morning; it follows every feed until 18:00 New York time and writes the report to `data/alerts/trading_day_<date>.txt`:

```powershell
.\scripts\measure-trading-day.ps1
```

## 3c. The dashboard (charts)

```powershell
& $oe dashboard
```

writes `data/report/dashboard.html`. Open it in your browser (double-click it in Explorer, or `Start-Process data\report\dashboard.html`). It shows, for the last 7, 30 or 90 days or everything downloaded:

- headline numbers: events, insider buying and selling, planned sales, new 13Ds, proxy contests;
- events over time, coloured by type;
- insider buying above the line and selling below it, in dollars;
- the companies with the most events (click one to search for it) and the largest planned sales;
- the largest insider trades, and every event with links to its SEC filings.

The search box matches companies, tickers and people. Run the command again after downloading more to refresh the page. It works offline and sends nothing anywhere.

## 3d. Public officials: House members' trade reports (first step)

Members of the House report their trades in periodic transaction reports (PTRs), published by the House Clerk as PDFs. `oe house-ptr` downloads the Clerk's yearly index and every PTR it lists into `data/officials/house/<year>/`, each PDF with a `.meta.txt` (who, filing date, where from, when first seen, SHA-256), and `oe ptr-load` reads the typed reports (ADR 0010, ADR 0011).

**The law limits what you may do with these reports** (Ethics in Government Act, section 105(c)): no commercial use other than news media, no credit ratings, no fundraising. They stay on your machine: never commit, publish or share them. `oe` refuses to download until you set `$env:OE_OFFICIALS_ACK = "1"` yourself after reading the limits it prints.

Locally (two requests a second; 2008 to now is about 9,000 requests, about 1 h 15 min):

```powershell
$env:OE_OFFICIALS_ACK = "1"
& $oe house-ptr 2008 --to 2026
```

Or on GitHub's machines with the workflow *Download House PTRs* (`.github/workflows/officials-house.yml`). Because anyone signed in to GitHub can read a public repository's downloads and logs, the workflow **encrypts** the result with a password only you hold, and its logs show counts only. Once, in the repository's Settings, Secrets and variables, Actions: add the secret `OE_OFFICIALS_KEY` (a long password; keep a copy, without it the download cannot be opened) and, on the Variables tab, the variable `OE_OFFICIALS_ACK` with the value `1`. Then Actions, *Download House PTRs*, Run workflow (`test`: three 2025 reports; `full`: 2008 to this year, about 1 h 15 min; `update`: last year and this year, about 10 minutes, to keep up afterwards). Download the `officials-house-encrypted` artifact and open it (an update unpacks over the same folder, adding the new reports):

```powershell
.\scripts\import-officials-house.ps1 -From "$HOME\Downloads\officials-house-encrypted.zip"
```

It asks for the password and unpacks the reports into `data\officials\house`.

**Members and the database.** The members of Congress come from the public-domain [congress-legislators](https://github.com/unitedstates/congress-legislators) data set (about 16 MB; only names, terms and committees are used, never birthdays, addresses or donor ids):

```powershell
New-Item -ItemType Directory -Force data\officials\legislators | Out-Null
foreach ($f in "legislators-current.json", "legislators-historical.json", "committees-current.json", "committee-membership-current.json") {
    Invoke-WebRequest "https://unitedstates.github.io/congress-legislators/$f" -OutFile "data\officials\legislators\$f"
}
& $oe db-migrate
& $oe officials-load        # members, committees, and every downloaded House report, each linked to its member
& $oe official pelosi       # terms, committees and the reports filed, with links
```

Then read what they traded (ADR 0011; about 15 seconds for all of them):

```powershell
& $oe ptr-load
```

It reads the transactions in every typed report (owner: the member, spouse, joint or dependent child; asset and ticker; buy, sale, partial sale or exchange; dates; the amount range) and links each ticker to its company. On the 2013 to 2026 reports: 57,806 transactions from 6,003 reports, 38,037 linked to a company, 2 without a readable amount. Scanned paper reports (2,462) are not read. The app's Congress page lists every member's trades (most active traders, filters by ticker and buy or sale, a link to each report), Lookup shows a member's trades with a summary, and company pages list the members who traded the stock and mark their trades on the chart. `scripts\update.ps1` runs `ptr-load` again each time. The reports may not be used commercially (5 U.S.C. 13107).

`officials-load` links each report to the member who filed it by seat (state and district), surname and dates, and holds back with a reason any report it cannot place for certain (on the 2013 to 2026 reports: 8,461 of 8,465 linked to 396 members). Committee membership is the data set's current one, stored with the date of the load, so committee history builds up from the first load.

## 4. The database

```powershell
& $oe db-migrate                      # create or update the tables (run after every upgrade)
& $oe db-load data/form4 --dry-run    # check what would load, no database needed
& $oe db-load data/form4              # load Form 4 filings (safe to repeat)
& $oe db-status                       # counts
& $oe data-health                     # how recent each source is; views to rebuild
& $oe as-of 1492691 2023-02-10        # a company as the public saw it that day, and what changed since
& $oe filing 0001567619-23-001723     # one filing: when public, its copy and fingerprint, amendments, events citing it
```

`db-load` takes any folder `oe` downloads into: Forms 3/4/5, Form 144, Schedule 13D/G, contested-proxy headers and 10-Q/10-K pages (each file is recognised by what it is), so `& $oe db-load data` loads everything; ADR 0009 lists what is stored (no street addresses, no CUSIPs). For Forms 3/4/5, after each batch, amendments are linked to the report they amend (ADR 0005); `db-status` shows how many were loaded, held back (not a full restatement), ambiguous, or are still waiting because the report they amend is not loaded yet. A waiting amendment is tried again on every load that adds filings; `& $oe db-link` runs the linking pass on its own (after a change to the linking rules, for example).

### History since 2015

```powershell
& $oe db-migrate
& $oe bulk-insider --from 2015q1
```

downloads the SEC's quarterly Insider Transactions Data Sets (one zip of about 9 to 15 MB per quarter, kept in `data/bulk/` so each is downloaded once) and loads every Form 3/4/5 into the database: 2015 to 2026 took 31 minutes here (2.4 million filings, about 2.5 GB of database). Run it again after a new quarter appears; it only adds what is new. `--dry-run` reads and counts without a database, `--offline` uses the zips already downloaded. These filings carry their filing date only (no time of day) and numbers to two decimals; ADR 0008 explains. Then

```powershell
& $oe dashboard --db
```

adds a chart of insider buying and selling over the whole history to the dashboard (about 5 seconds). Rows with impossible amounts as filed (a price over $2 million a share, over $2 billion in one row, over $10 billion for one company in a day) are left out of the dollar totals and counted on the page. `& $oe alerts --db` (and `& $oe follow --alert --db`) lets the cluster-buy rule recognise insiders who trade the same month every year, and runs `activist.passive_to_active@2`, which also finds a holder's earlier 13G in the ledger when the new 13D does not mention it (`& $oe activist-events --db` lists them, with the earlier 13G), and `activist.proxy_contest@2`, which alerts once per proxy contest and says when it started (`& $oe proxy-contests --db` lists every contest), and `insider.planned_sale@2`, which marks each planned sale as the seller's first in a year or routine (`& $oe planned-sales data/form144 --db`), and `insider.plan_terminated@2`, which says when an ended 10b5-1 plan was adopted and flags plans ended within the 90-day cooling-off (`& $oe plan-terminations data/periodic --db`).

### History of the other forms

Form 144, Schedule 13D/G, proxy contests and 10-Q/10-K plan terminations have no quarterly data sets; their history comes from the daily index, one day at a time:

```powershell
& $oe daily-proxy 2015-01-02 --to 2026-11-20 --all
& $oe daily-form144 2023-01-03 --to 2026-11-20 --all --include-amendments
& $oe daily-13dg 2024-12-23 --to 2026-11-20 --all --include-amendments
& $oe daily-periodic 2023-10-02 --to 2026-11-20 --all
& $oe db-load data
```

`daily-periodic` keeps each 10-Q/10-K that discloses a plan adoption or termination as a small excerpt (its insider-plan facts; `--full` keeps the 2 MB report). Folders downloaded before 2026-11-23 hold full reports with terminations only: `& $oe periodic-excerpt data/periodic` shrinks them offline (3.4 GB to 17 MB here), and `& $oe daily-periodic 2023-10-02 --to 2026-11-20 --all --recheck-none` looks again at the reports that were checked for terminations only (about 57,000, roughly 7 to 8 hours; `data/history-job/recheck_periodic.ps1` runs it resumably and loads the result).

**Without keeping a computer on:** the GitHub workflow *Recheck 10-Q/10-K history* (`.github/workflows/recheck-periodic.yml`) does the recheck on GitHub's machines, in three parts run one after another (about 10 hours in all). Once: add your SEC contact line as the repository secret `OE_USER_AGENT` (Settings, Secrets and variables, Actions). Then Actions, *Recheck 10-Q/10-K history*, Run workflow: `test` checks one day in about five minutes, `full` the whole history. When it has finished, download the `periodic-recheck` artifact from the run's page (it is kept 7 days) and load it:

```powershell
.\scripts\import-periodic-recheck.ps1 -From "$HOME\Downloads\periodic-recheck.zip"
```

It copies the excerpts into `data\periodic`, adds the run's check log, loads the database and reruns `plan-terminations --db`; running it twice adds nothing. Free for a public repository; a private one uses about 600 of its 2,000 free minutes a month. GitHub's machines share internet addresses with others, so run `test` first to see that the SEC answers them.

Run them one after another, never two at once: each `oe` keeps its own count of SEC requests. Measured here: about 3 h 40 min, 7 h, 2 h 30 min and 9 h 30 min, then 21 minutes to load about 205,000 filings (ADR 0009 has the details; structured data starts at these dates). If one stops (the laptop sleeps, the network drops), run it again from the last day it finished: saved filings are skipped. A day that keeps failing is listed at the end; run that day alone later.

### The web app, in one command

```powershell
.\scripts\start.ps1
```

starts Docker Desktop and the database if needed, builds `oe` and the web app when their sources changed (the first run installs the app's packages), applies any new migration, and runs `oe serve --open`: the app opens in your browser at <http://127.0.0.1:8730>, already signed in. Keep the window open while you use it; Ctrl+C stops it. `-Update` first runs `scripts\update.ps1` (every filing since the last run), `-NoBrowser` prints the link instead of opening it.

The app is built around one search box, at the top of every page: type a person, a fund, a company or a ticker (`Elon Musk`, `NVDA`, `Nancy Pelosi`) and the Search page lists companies, members of Congress, and people or funds in SEC filings apart, one line each saying who they are. A profile opens with "In short", a few plain sentences: who they are in the filings, their roles, their latest open-market trade or stake. The home page says what each part of the app answers (insiders, planned sales, big holders, Congress, what happened after), with the latest events and the headline numbers below. Every page starts with a title, a sentence on what it shows and the words to know for it; those words (and others like them, dotted-underlined) explain themselves on hover and link to the Guide page, which has how to use the app, what it can and cannot tell you, and a glossary. The top bar has Home, Companies (insiders and their roles, trades on the price, buying and selling per month, holders, events), Insiders, Funds, Congress and Events (filters, SEC links); the *Analysis* menu has Network, What happened after, Studies, Prediction research, Models and Strategy lab; the *More* menu has the Guide, Data health, Review queue and Settings. Names and companies link to each other.

**What the filings show.** Each company page and each insider in Lookup opens with a few plain sentences worked out from their open-market trades, for example "Mostly a seller: bought $1.12B in 2015, 2017-2020 and 2025; sold $39.96B in 2016 and 2021-2022" or "no insider has bought since (7 years)". Every sentence is counted from the filings: who bought or sold, how much, when, how much of it under pre-arranged 10b5-1 plans. None says why someone traded, because the filings do not say. Folded "What does this mean?" notes beside the charts and on every event explain what a buy, a sale, a plan, a cluster buy or a 13D usually means.

**Trades on the price.** The company page draws the price insiders reported each day they traded, with every buy (▲) and sale (▼) on it, sized by the money involved and the largest labelled. Hover for who, how many shares, the price and the filing date; click to open the SEC filing. Under the chart, "Whose trades to show" lists every insider who traded, with what each bought and sold: tick the ones to see (Everyone, Nobody, or a name search); "Show everyone else's trades faded" keeps the others in view. In Lookup, every company a person traded has "Show on the price chart": that company's price line with only this person's trades, so you can see what the stock was doing around each one, and an option to show the other insiders faded. This is not a market price: there are gaps when no insider traded, and prices are as filed, not adjusted for stock splits (Tesla's 2020 and 2022 splits show as drops). A real daily market price would need a data provider whose terms allow it, a decision left open (ADR 0003).

Signing in: `oe serve` prints a login link with a code made fresh for each run, and `start.ps1` opens it. Opening it sets an `HttpOnly`, `SameSite=Strict` cookie holding a session value that is also new each run and is never the API token (browsers send a 127.0.0.1 cookie to every port on the computer, so another local web server could see it); it stops working when `oe serve` stops. The page's scripts cannot read it and other sites cannot send it. If the app says it is not signed in, open the latest link (or run `start.ps1` again). To work on the app itself with live reloading, see `web/README.md`.

### With Docker only (no Rust or Node on this computer)

Everything above builds `oe` and the web app on this computer. With only Docker installed, one command builds an image with both and starts the database, the API and the app:

```powershell
docker compose -f docker/compose.yaml --profile app up -d --build
docker compose -f docker/compose.yaml logs app
```

The first build takes several minutes; later starts take seconds. The log prints the sign-in link (`http://127.0.0.1:8730/login?code=...`, new on every start) and the token for the browser extension. Open the link; the app starts empty. To load filings, run `oe` inside the container. Downloads go to the `oe-data` volume, and the SEC needs your name and email in `OE_USER_AGENT`:

```powershell
$env:OE_USER_AGENT = "Your Name your.email@example.com"
docker compose -f docker/compose.yaml --profile app up -d          # passes OE_USER_AGENT to the app
docker compose -f docker/compose.yaml exec app oe daily-form4 2026-12-04 --all
docker compose -f docker/compose.yaml exec app oe db-load data/form4
docker compose -f docker/compose.yaml exec app oe people-index
docker compose -f docker/compose.yaml exec app oe registry-build
docker compose -f docker/compose.yaml exec app oe events-build
```

Every `oe` command in this guide runs the same way (`exec app oe ...`); `scripts\update.ps1` and `start.ps1` are PowerShell and are not in the image. Stop with `docker compose -f docker/compose.yaml --profile app down` (data kept); `down -v` deletes the database and the downloads.

The app listens only on this computer: `oe serve --container` refuses to run outside a container, and compose publishes port 8730 on 127.0.0.1 alone, like the database's 55432. Do not run the app and a local `oe serve` at the same time; both use port 8730. Without `--profile app`, compose starts only the database, as before.

### Private offerings (Form D)

```powershell
& $oe bulk-form-d        # the newest 4 quarterly data sets (3-4 MB each); --last N, --all (back to 2008)
& $oe registry-build     # ties related persons to insiders of the same company
```

Downloads the SEC's Form D data sets into `data\form_d\` (once each) and loads every Form D and D/A: issuer, amounts offered and sold, investors, exemption claimed, first sale date and the related persons (officers, directors, promoters). No street address or phone number is read. A repeat run writes nothing. The whole history (2008 to now, about 780,000 filings and 3 million related persons) loads in about 100 seconds. Company pages show it under "Events & Congress" (`GET /v1/company/private-raises`), person pages under "Named in private offerings" (`GET /v1/investor/form-d`). `scripts\update.ps1` runs it before the registry build. See ADR 0019.

### Lobbying and federal contracts

The company page card "Washington: lobbying and federal contracts" shows two separate public records (ADR 0020). Nothing links either to a trade.

**Lobbying reports** (Lobbying Disclosure Act, `https://lda.gov/api/v1/`). Each quarter is about 27,000 reports, about 1,100 requests: about 80 minutes without a key (78 measured), about 10 minutes with one (a year is four of these). A free key (120 requests a minute instead of 15) is registered at lda.gov; you set it yourself:

```powershell
$env:OE_LDA_API_KEY = "<your key>"     # optional; never printed, never part of a URL
```

The first sweep is yours to run, in your own PowerShell window (a stopped run goes on where it was; saved pages are under `data\lda\`):

```powershell
& $oe lda-reports --year 2026                          # all four quarters
& $oe lda-reports --year 2025                          # then earlier years, as far back as you want (2008 on)
& $oe lda-reports --year 2026 --period q1 --refresh    # read one quarter again if it was not marked complete
& $oe lda-reports --offline                            # only relink client names to companies
```

After a first sweep, `& $oe lda-reports` (no range) reads what was posted since the last run; `scripts\update.ps1` does that (last, and not with `-Quick`; a failure there does not hold up the day). A quarter is shown only once it has been read after its reports were due (the 20th of the month after it), because before that most are missing. A period is used only when the number of reports kept equals the number the service states. **Terms:** cite the date of access, do not present changed content as LDA.gov's, and do not get around the request limits. The app repeats the statement its terms require.

**Federal contracts** (`https://api.usaspending.gov/api/v2/`, no key):

```powershell
& $oe federal-contracts --limit 20      # a short first run
& $oe federal-contracts                 # every matched recipient, at most 2 requests a second
& $oe federal-contracts --offline       # load again from data\contracts\
```

A full run takes about an hour (20 minutes for the recipient list, 45 for the figures of about 1,400 companies' recipients, measured 2026-12-22); a stopped run goes on from what it saved. It reads the list of about 186,000 contract recipients (saved for 30 days, without DUNS numbers), matches parents and stand-alone recipients to companies by name (strict rules, ADR 0020), keeps those confirmed in `registry\contract-recipients.tsv`, then reads each match's obligations by fiscal year (contract awards only) and top agencies. Figures are dated by the day fetched; the service revises them, so they are never used in a study, a model or the Lab. `scripts\update.ps1` runs it at most once every 30 days, last, and not with `-Quick`.

**New recipients need a check.** Many contractors share a listed company's exact name, so a new match is not used. It is written to `data\contracts\to-review.tsv`. Open `https://www.usaspending.gov/recipient/<recipient_id>/latest`, compare the home state and the subsidiaries with the company's, then add the line to `registry\contract-recipients.tsv` with `yes` or `no`, a short basis and the state. Rebuild (`scripts\start.ps1` does) and run `& $oe federal-contracts`.

Both send the plain product User-Agent, never your name and email (those are for the SEC only).

### Funds' holdings (Form 13F)

```powershell
& $oe bulk-13f           # the newest 5 data sets (about 90 MB each); --last N, --all (back to 2013)
& $oe people-index       # so funds can be searched by name
```

Downloads the SEC's Form 13F data sets into `data\13f\` (once each), reads every manager's quarterly report, links each holding to its company, loads it, and rebuilds each manager's positions per quarter as amended (ADR 0012). On the five data sets of 2025-06 to 2026-08: 56,206 filings, 12.8 million holdings, 86-88% of their value linked to a company, 11.9 million positions of 11,556 managers; about 6 minutes, 5.8 GB of database. `scripts\update.ps1` checks for a new data set each run.

- **No CUSIP is stored.** Holdings are linked to companies in memory, by the issuer name most managers wrote for the same CUSIP issuer, matched against the company names of Forms 3/4/5 and then the SEC's list of companies with a ticker:

  ```powershell
  & $oe sec-companies        # the SEC's ticker list and fund list, two requests (data\sec\)
  & $oe bulk-13f --relink    # link the loaded data sets again from the zips in data\13f\ (about 5 minutes)
  ```

  The list adds foreign companies and single ETFs, which file no Forms 3/4/5 (86-88% of the value now links; the first load's 95-96% included wrong links, now removed). Trusts of many funds (more than three tickers on one CIK, such as iShares Trust) stay unlinked, shown by name, so different funds are not added up. Those companies get a company page with their holders, and company search finds them. `scripts\update.ps1` refreshes the list each run.
- **Values in dollars.** Reports before 2023 were in thousands and are multiplied. Values a manager filed in the wrong unit (about 600,000 positions, e.g. T. Rowe Price's whole 2026 Q2 report) are put right against what other managers reported for the same security, and marked.
- **In the app:** company pages have "Funds that own it" (the latest complete quarter: how many managers, shares and value, new and sold-out holders, the largest holders with their change since the previous quarter, a link to each report); a fund's profile has "Holdings (Form 13F)" (value per quarter, largest buys and sales since the previous quarter, every holding, sold-out positions). Search lists funds as their own group.
- **What a 13F is not:** a list of trades. It is what was held on a quarter end, filed up to 45 days later, without short positions. The app's "buys" and "sales" are changes between two reports, valued at the newer quarter's price.

**Percent of the company.**

```powershell
& $oe shares-outstanding   # two requests per quarter (SEC XBRL frames), cached in data\sec\frames\
```

reads each company's shares outstanding at every 13F quarter end (the report's cover page first, the balance sheet second; a company that reports once a year gets its latest count from up to 15 months before). Company pages then show the share of the company funds hold, the top 10's share and each holder's percent; fund pages show each holding's percent of the company. It also checks the links: a security whose holders report more than three times the company's shares is not that company, and a position whose value per share is over five times off what other managers reported has a share count that cannot be right (usually a dollar value in the shares column); it is left out of company totals and marked on the fund's page. Companies the frames leave out because they report shares per class (Meta, Berkshire, Comcast, UPS, Visa) get their count from the cover page of their latest 10-Q, 10-K, 20-F or 40-F, all classes added together; `--no-covers` skips that (the first run read 2,845 cover pages for 1,239 companies in 15 minutes; later runs only fetch what is new). `scripts\update.ps1` runs it after `bulk-13f`. Run `oe bulk-13f --relink` once after the first `shares-outstanding`, so the size check applies to the loaded quarters. Data sets loaded before 2026-12-22 need `oe bulk-13f --relink --all --rebuild` once (ADR 0012 addendum 10).

**A fund's profile.** A manager's page adds, from its quarterly reports: how concentrated it is (the largest holding and the ten largest as a share of its reported value, and how many holdings make half the value), what it did each quarter (new, closed, added-to and trimmed holdings; turnover = the smaller of what it bought and what it sold, as a percent of the average value of the two quarters, shares changed valued at the later quarter's price), the positions it has held longest (quarters in a row, among the quarters loaded), and its industry mix by the SIC code of each company. The industry codes come from the SEC's filing list of each company:

```powershell
& $oe sic-codes            # one request per held company without a code (21 minutes the first time); lists kept in data\sec\submissions\
```

Shares only (options and bonds are left out) and without share counts marked as wrong. A 13F shows quarter ends, so trades inside a quarter that cancel out are invisible and turnover is an estimate; with five quarters loaded "held the longest" tops out at five (older quarters are on the roadmap). API: `GET /v1/holdings/profile?cik=1067983`. `scripts\update.ps1` runs `sic-codes` after `shares-outstanding`.

**Who holds it (one view).** Company pages start with a list that puts every kind of filing that says who holds the company together, one line per investor: the 13F managers, the 13D/G stakes over 5% (the latest filing of each person; those that fell below 5% are counted, not listed) and the insiders' shares after their latest trade (Form 4, last three years, with their roles). Each line shows all its sources with their dates, numbers and filing links, newest first, and is ranked by its largest number: the numbers differ because the dates and rules differ (a 13G is as of its event date, a 13F as of a quarter end). Lines are joined by the same SEC number, or by exactly the same name when a 13G gives no number (the line says so); funds of one family and members of one group stay separate lines until the investor registry (Phase 2) links them. API: `GET /v1/holders?cik=797468&limit=30` (1 to 100 lines, about a second).

API: `GET /v1/holdings/company?cik=320193`, `GET /v1/holdings/fund?cik=1067983` (both take `period=YYYY-MM-DD` and `limit`), `GET /v1/holdings/periods`.

**The Funds pages.** The app's Funds page finds a manager by name (or lists the largest), compares any two of their loaded quarters (new, closed, added, trimmed, unchanged; CSV) and ranks, for one quarter against the one before, the companies the most managers newly reported, added to, trimmed or closed, and the largest single new positions and additions. The lists count only managers that filed both quarters, only quarters most managers have filed, stock only; securities linked to no company are counted apart, and a share split is allowed for only where it shows plainly in at least five managers' reports. The figures are kept in tables that `bulk-13f` rebuilds with the positions. Every quarter a new data set adds filings to is compared again, and late filings reach far back, so loading one can take up to the full fill time longer. **For data loaded before this version, fill them once:**

```powershell
& $oe db-migrate
& $oe f13-moves              # no download; reads the loaded positions (about 16 minutes for 27 compared quarters, 2020 to 2026)
```

API: `GET /v1/holdings/managers`, `/v1/holdings/compare?cik=1067983` (and `compare.csv`), `/v1/holdings/moves`, `/v1/holdings/moves/positions`.

### Investor registry

```powershell
& $oe people-index           # first: the registry is built over its candidates
& $oe registry-build         # about 20 seconds; one investor id per SEC number, every link explained
& $oe investor cik:1067983   # one investor: links with rule, tier and proof, names
```

```powershell
& $oe f13-families           # after bulk-13f: who reports whose holdings, read from the kept 13F zips (a minute or two; safe to repeat)
```

### Mutual funds and ETFs (Form N-PORT)

```powershell
& $oe bulk-nport             # newest 8 quarterly data sets (400-470 MB each, kept in data\nport\), about 40 s each to load
& $oe bulk-nport --last 4    # fewer quarters; --offline uses only the zips already downloaded
& $oe bulk-nport --relink    # link the loaded data sets again from the kept zips (after sec-companies or company-directory)
```

It keeps each fund's stock held in shares (no bonds, cash or derivatives) and links it to its company; no CUSIPs are stored. Company pages then show "Mutual funds and ETFs that hold it", and `#/fund?id=` one fund's holdings. A fund's shares are also in its manager's 13F, so never add the two cards together. `scripts\update.ps1` runs it. Decision and measurements: [ADR 0014](adr/0014-n-port.md).

### Proxy voting records (Form N-PX)

```powershell
& $oe npx                  # first run: every structured N-PX filing since 2024 (about 34,000; 2 hours and 3 GB of disk)
& $oe npx --max 2000       # at most 2,000 new filings this run (a random part of what is left)
& $oe npx --relink         # empty the tables and load the kept files again (new names or link rules)
& $oe npx --offline        # load what is kept without asking the SEC
```

Each filing is downloaded once; only a reduced compressed copy is kept in `data\npx\` (no addresses, phones or people's names), and the download can be stopped and run again. Only votes on companies matched to the SEC's list are loaded; `data\npx\linked.tsv` and `refused.tsv` say what was and was not matched, and are worth a look after a run. Company pages then show "How funds and managers voted", fund and manager pages "How it voted". `scripts\update.ps1` runs it after a first load. Funds report every vote, managers only say-on-pay, and the two are never added. Decision and measurements: [ADR 0021](adr/0021-n-px-proxy-votes.md).

`oe registry-build` also ties Form 144 sellers and Item 408 plan holders to the insider they are (by the filer's SEC number, or by exact name among the company's Form 3/4/5 owners) and prints how many it matched, left for review or could not match.

`oe investor` also lists the investors named together with it in filings (joint filers, 13D/G group members and co-reporters). That says they reported together, not that one is the other.

### Review page

`oe serve`, then open the **Review** page (`#/review`). It lists the names the registry would not place by itself (a 13D/G name without an SEC number that fits several investors, a Form 144 seller or trading-plan person whose name fits several insiders of the company), each with the filing that shows the name. For each candidate choose "This is the one" or "Not this one", check the proof (the filing is prefilled), add your name and a note, and copy the line it writes. Paste it as a new line at the end of `registry/corrections.tsv`, then run `oe registry-build` (after a "Not this one" on a 13D/G name run `oe people-index` first). The page never changes anything itself; the line in the file is the decision and shows in `git diff`.

`oe company-directory` gives every company one name and ticker for search (run it after `oe sec-companies` and `oe bulk-13f`; `scripts/update.ps1` does).

`oe aliases` reads the former names of companies (so "Facebook" finds Meta Platforms); `scripts\update.ps1` runs it.

Reviewed fixes go in `registry/corrections.tsv` (`link` or `split`, two identity keys, a proof that is an accession number or an https://www.sec.gov/, https://disclosures-clerk.house.gov/ or https://bioguide.congress.gov/ address, reviewer, `YYYY-MM-DD` date, note) and apply at the next build. The full guide, with examples, evidence rules and how to undo a line, is [`docs/corrections-guide.md`](corrections-guide.md). `scripts/update.ps1` rebuilds it after the name index.

### What happened after? (prices and the History page)

The History page shows what a company's shares did 1, 3, 6 and 12 months after each insider buy or sale and each kind of event became public, against the market (SPY, an S&P 500 fund), and which insiders' buys were followed by the best and worst years. It needs daily market prices, which do not come with the project (ADR 0003):

1. On stooq.com, open Database, choose daily, U.S., ASCII, and save the zip into `data\prices\` (you accept Stooq's terms; the file stays on this computer and is never committed).
2. Load it (a few minutes; it reads only the companies in the ledger and SPY):

```powershell
& $oe prices-import data\prices\data     # the folder the zip unzips to, or the zip itself
```

Each company's series is used only if its closes agree with what its insiders reported paying or receiving on the same days: each of up to 20 recent trades may be off by 20% plus 5 points per year of age (Stooq takes later dividends off old closes), judged on the median. A ticker reused by another company, a wrong match or a reverse split after the trades is left out and counted. On the file of 2026-11-24: 5,701 series read for companies in the ledger, 4,096 companies accepted, 707 mismatched, 1,262 with too few trades to check.

Read the History table against its first row, "any company, any month": every company with prices, from the first trading day of each month since 2015, measured the same way. A typical single stock trails the index in most years (a few very large winners lift it), so the yardstick itself is below zero (median -8.2% against SPY a year later, 40% beating it, on the 2026-11-24 file); each kind of filing is better or worse than that, not than zero. `scripts\update.ps1` measures the outcomes again after each catch-up (`& $oe outcomes-build`); import a fresh Stooq file now and then to extend the prices. With prices, the company and person charts draw the market price (adjusted for splits) instead of insiders' own prices, and each person's patterns in Lookup end with their record ("A year after 6 buys became public, the stock was up after 4 ...").

**Evidence studies** (roadmap Phase 4; the web app's **Studies** page shows every stored run with its cases and CSV downloads, `oe study <name>` runs the latest version of a study and `oe study <name>@1` an older one): pre-written studies split a kind of filing into groups (an insider buy by role or by size, cluster buys by number of buyers, first versus routine Form 144 sellers, plans ended in their cooling-off, new 13Ds by stated purpose, House members' trades by committee oversight, 13F new positions by manager type) and compare each case with ordinary companies of the same size in the same month. The method and the specs were committed before the first run (`studies/method.v1.md`, `studies/specs/`). After `outcomes-build`:

```powershell
& $oe study --list
& $oe study all            # or one: & $oe study insider.buy_by_role
& $oe study verify         # recompute and compare with the stored runs (Gate 4; docs/gate4-review.md)
```

Each run writes `data/studies/<name>/report.md` (every group with its counts, the cases that had no price or ended, 95% and adjusted ranges, a concentration check), `figures.csv` and `cases.csv` (receipts and statuses, no prices), and is kept in the database (`study_run`, `study_figure`). Read only the adjusted ranges as findings. A run takes 5 to 35 s per study and gives the same figures on the same ledger and price file.

How it is measured: from the first close **after** the day a filing became public (what a reader of the filing could have done, never the insider's own trade date), to the close 21, 63, 126 and 252 trading days later; "vs market" subtracts SPY's change over the same days. History, not advice: past results say nothing certain about the future, and companies that went bankrupt or were taken over often have no prices in the file, which makes the results look better than they were.

### Keeping it current (one command)

```powershell
.\scripts\update.ps1
```

catches up from the last time it finished to yesterday (US Eastern): it downloads every Form 3/4/5, Form 144, Schedule 13D/G, contested-proxy filing and 10-Q/10-K since then, loads only the files just written (`db-load --changed-within`), and rebuilds the events and the name index. Run it whenever you like, after a day or after a month; there is nothing to schedule. It remembers the last day it finished in `data\update\last-day.txt` and moves it forward only when every download worked (rerun to retry failed days; saved filings are skipped). The first run starts 3 days before the newest filing in the database, or on an empty database with the last weekday only. `-Quick` skips the quarterly fund data sets (13F, N-PORT, shares outstanding, industry codes) and the former company names (about 2 GB on the first run); `-Database <name>` works on another database in the same server (each keeps its own place). `-ThroughToday` also fetches today (the SEC's index for a day appears in the evening), `-From 2026-11-10` starts from a given day. It refuses to run beside another download or `oe follow` (they share the SEC's request limit). It does not fetch the House reports (those need your own `OE_OFFICIALS_ACK`) or a new quarterly Form 3/4/5 data set (`& $oe bulk-insider` when one appears).

The steps it takes, if you prefer to do them by hand:

The quarterly data sets appear some weeks after each quarter ends. Fill the days since the last one from the daily index, then load them:

```powershell
& $oe daily-form4 2026-10-01 --to 2026-11-20 --all --include-amendments
& $oe db-load data/form4
```

(about 1,000 Forms 3/4/5 a day, downloaded 6 at a time within the SEC limit of 8 requests a second). From then on, `& $oe follow --db` loads each new Form 3/4/5 into the database as it arrives; add `--alert` for alerts too. When the next quarterly data set appears, `& $oe bulk-insider` adds it; filings already loaded from their XML are kept as they are.

### Who is this name? (`oe lookup`)

(How names are matched: every word you type must be a word of the filed name, in any order; one letter is an initial; a nickname counts as its first name, so `tim cook` finds COOK TIMOTHY D. If no one has every word, people with the surname are listed instead, those whose other words look like yours first, and the answer says so. A single common word lists the first ten of its matches and how many there are. The web app's company search matches anywhere in a company's name or its exact ticker.)


```powershell
.\scripts\backfill-people.ps1      # once, after upgrading to migration 0007_people (about 30 minutes)
& $oe lookup elon musk
& $oe lookup elliott investment management
```

`oe lookup` answers what a name is in the ledger (ADR 0010): officer, director or 10% owner of which companies (with the title as filed and the dates), the latest open-market buys and sales, 13D/G holdings, contested-proxy filings, and for members of Congress their terms, committees and House reports, each fact with its SEC link. Every identifier is its own candidate (two people with the same name are listed apart, never merged); a single word with more than 10 candidates asks for a first name or initial. Word order, accents, punctuation, "Jr." and "Inc." do not matter.

It reads a name index built from the ledger by `& $oe people-index` (about a minute on the full history). The index is derived, not part of the ledger: rebuild it after loading new filings. Form 3/4/5 filings loaded before migration `0007_people` have no names until their source is loaded again, which is what `scripts\backfill-people.ps1` does (from `data\bulk` and `data\form4`, no SEC requests; safe to stop and rerun, `-From 2020q1` resumes from a quarter). Not in the index yet: Form 144 sellers and the names 10-Q/10-K reports give for plan adoptions.

### The local API (`oe serve`)

```powershell
& $oe serve
```

serves the ledger as JSON on this computer only (`http://127.0.0.1:8730/v1/`), for the browser extension and the local app. The complete, frozen `/v1` specification (all `/v1` endpoints, fields, auth/CORS rules and errors, checked against the server by `cargo test`) is in [`docs/api-v1.md`](api-v1.md). It prints a token (kept in `data\serve\token.txt`, the same every time; `--new-token` replaces it). Every call except `GET /v1/health` needs it as `Authorization: Bearer <token>`:

| Call | Answer |
| --- | --- |
| `GET /v1/health` | `{"ok":true,...}`, no token needed |
| `POST /v1/match` | `{"names":[...],"tickers":[...]}` found on a web page: `{"people":[{text, card}],"companies":[...]}` for the ones with exactly one clear match (the extension's "find on this page"; body up to 64 KB, never logged) |
| `GET /v1/app-link` | `{"login":"/login?code=..."}`: this run's login link, for the browser extension to open the app signed in (404 with `--no-app`) |
| `POST /v1/lookup` with `{"name": "elon musk"}` (`Content-Type: application/json`) | what `oe lookup` shows, as JSON: candidates with roles, trades, holdings, contest filings, House reports and every receipt (about 0.05 to 0.1 s) |
| `GET /v1/company/as-of?cik=1492691&date=2023-02-10` | what `oe as-of` shows: then vs. now for one company and day (about 0.1 to 0.3 s) |
| `GET /v1/filing?accession=0001567619-23-001723` | what `oe filing` shows: one filing with its timing, source, amendments, rows and the events citing it (0.1 to 0.4 s) |
| `GET /v1/sources` | what `oe data-health` shows (kept 10 minutes; about 3 s the first time) |
| `GET /v1/status` | what `oe db-status` counts (kept 10 minutes; about 3 s the first time) |
| `GET /v1/flow` | insider open-market buying and selling per day since 2006, as on the dashboard (kept 10 minutes; about 4 s the first time) |
| `GET /v1/events` | the events the rules found, newest first, each as the alert JSON (headline, details, people, receipts, amount, percent). Filters, all optional: `since` and `until` (`YYYY-MM-DD`), `rule` (`insider.cluster_buy`, or one version: `insider.cluster_buy@1`), `ticker`, `cik` (the company's), `min_amount` (dollars), `q` (words in the headline or company name), `limit` (1 to 500, default 50), `offset`. The answer has `total` (all matches) and `built_at` |
| `GET /v1/events/counts` | events per day and rule, for charts |
| `GET /v1/company?cik=1318605` | one company: name and ticker as filed, its latest 30 insiders with their roles, its latest 20 open-market trades with receipts, and its buying and selling per day |
| `GET /v1/trades?cik=1326801` or `?owner=1494730` | every open-market buy and sale of a company (or by one insider, at every company), summed per day, insider and buy/sell, with shares, dollars, how many under a 10b5-1 plan and the first filing's receipt: what the summaries and the price chart are drawn from (0.1 to 0.4 s) |
| `GET /v1/history` | the imported prices (coverage) and, per kind of event and for insider buys and sales, the median change after 1, 3, 6 and 12 months, against the market, and the share that rose or beat it (kept 10 minutes) |
| `GET /v1/history/insiders?best=1&min=3` | insiders with at least `min` buys a year old, ranked by the median change against the market a year after their buys (`best=0`: the worst) |
| `GET /v1/history/extremes?family=insider.cluster_buy&best=1` | the cases of one kind with the biggest rise (or fall) a year later |
| `GET /v1/history/outcomes?owner=` or `?cik=` | every measured trade of one insider, or every measured event of one company |
| `GET /v1/officials/trades?bioguide=P000197` | members' trades, newest first; filters `ticker`, `cik` (the company), `side` (`buy`/`sale`), `since`, `limit`, `offset` |
| `GET /v1/officials/active?since=2025-11-25` | members ranked by number of trades, with buys, sales, the range of reported value and their most traded tickers |
| `GET /v1/prices?cik=` | the company's daily closes (when its series passed the check) |
| `GET /v1/companies?q=tes` | companies with events whose name starts with the text, or whose ticker is it (for a search box) |

The events come from `& $oe events-build`, which runs every rule (their ledger versions, as `oe alerts --db`) over the downloaded folders and stores the result in the database, replacing what was there (about 4 minutes on the full history). Run it after downloading new filings. Events whose filings name no ticker (Form 144, 13D/G, proxy and 10-Q/10-K events) get the company's latest ticker from its Form 3/4/5 filings, so `ticker=TSLA` finds them too. Cluster buys are found over every open-market purchase in the database since 2015 (about 363,000 purchases; 8,800 with impossible transaction dates, such as the year 0024 or 2033, are left out and counted), with the routine-trader filter reading the database's trades from 2011, so events before 2018 had less than the full three years to look back on. A cluster whose dollar total passes $1 billion is kept without a total, because the prices were typed as totals in the filing ("1,400,000 shares at $1400"). `--form4 <folder>` builds them from those files instead, as `oe alerts` does.

Try it from PowerShell:

```powershell
$t = (Get-Content data\serve\token.txt).Trim()
Invoke-RestMethod http://127.0.0.1:8730/v1/lookup -Method Post -Headers @{Authorization = "Bearer $t"} -ContentType application/json -Body '{"name": "elon musk"}'
```

It refuses requests for any other host name and any web page's origin; browser extensions are allowed, and `--allow-origin http://localhost:5173` allows a local development server. Names are sent in the request body, never in a URL, and the window logs only the method, path, status and time. Ctrl+C stops it.

After upgrading to migration `0002_amendments`, load your folders once more (for example `& $oe db-load data/form4`): filings loaded earlier only then get their co-owners and amendment details. Nothing already stored changes. `docker-compose -f docker/compose.yaml down` stops it and keeps the data.

### The browser extension

`extension/` is a Chrome and Edge extension (Manifest V3, TypeScript) that asks `oe serve` on this computer. `scripts\start.ps1` builds it into `extension\dist` when its sources change. Load it once: open `chrome://extensions` (or `edge://extensions`), turn on Developer mode, choose "Load unpacked" and pick the `extension\dist` folder. Then open its options (right-click the toolbar icon, Options) and paste the token from `data\serve\token.txt`; "Check and save" tests it against `oe serve`. After a rebuild, click the reload arrow on its card in the extensions page.

Three ways in: the toolbar popup (type a name or ticker), selecting a name on any page and right-clicking "Look up ... in Ownership Engine", or typing `oe`, a space and a name in the address bar. Results show companies with their latest events, people and funds with who they are and their latest trade, and members of Congress with their latest three trades, each with a link to the source filing. "Open profile", "Open company" and "Search in the app" open the web app at that page, signed in (through `GET /v1/app-link`).

It reads a page only when you ask: the popup's **Find people and companies on this page** button underlines names and tickers that have one clear match (hover or Tab to one for a card with who they are, and a button that opens the profile in the app), and a second click removes the marks. In the options you can add sites where this runs by itself; the browser asks you to allow each site, and none is allowed at install. The page's text stays in the browser: only candidate names and tickers (at most 300 of each) go to `oe serve` on this computer, through the extension's background worker, which alone holds the token. A name needs two full words and exactly one matching person or fund in your data; many ordinary names have exactly one filer, so the card says to check it is the same person. It stores the token in the browser's local extension storage (not synced), and sends it only to `127.0.0.1` or `localhost`: other addresses are refused in the options. Firefox is not supported yet (it runs Manifest V3 background scripts differently). See `extension/README.md`.

### When the database cannot be reached

`start.ps1` and `update.ps1` check that the database answers on port 55432 of this computer, not only inside Docker, before they do anything else. If the container runs without its port they start it again once. If Windows has reserved the port (it hands out ranges at random after a restart, and an error such as "os error 10061" or "bind: An attempt was made to access a socket in a way forbidden" is the sign), they print the fix. Your data is not affected. In PowerShell **as administrator**, once:

```powershell
net stop winnat
netsh int ipv4 add excludedportrange protocol=tcp startport=55432 numberofports=1 store=persistent
net start winnat
```

then, in a normal window, `docker restart -t 60 oe-postgres`. The port is then set aside for good.

Both scripts also say so when the newest backup in `data\backup` is a week old or more, and `start.ps1` says when the data was last brought up to date.

### Keeping the database fast

`docker/compose.yaml` gives PostgreSQL memory for the 40 GB database (2 GB shared buffers, 64 MB per sort, SSD costs, parallel scans, no JIT) and a minute to shut down cleanly; run `docker-compose -f docker/compose.yaml up -d` once after upgrading to apply it (the data stays). `& $oe db-maintain` refreshes the statistics the query planner uses (`VACUUM (ANALYZE)`, about 10 seconds); `scripts\update.ps1` runs it with `--if-changed`. All rebuild steps in `update.ps1` use `--if-changed` (`oe step-stamps` lists recorded runs, `oe step-stamps --clear` forces a full rebuild): on the 49 GB database an unchanged `update.ps1` run takes ~12 s instead of 36 min. `docker\bench.sql` times the queries the app uses:

```powershell
Get-Content docker\bench.sql | docker exec -i oe-postgres psql -U oe -d ownership
```

Measured 2026-11-25 on the full ledger, before and after: lookups 35-43 ms to 3-4 ms, a 13D/G holder by name 41 to 0.4 ms, event word search 128 to 1.4 ms, the joint-filing count in `/v1/status` 4.1 s to 0.06 s, the daily flow 2.2 to 1.3 s.

### Size and backups

The database is about **43 GB** (2026-12-11, 81 tables). Where it goes:

| Group | Size | Can it be rebuilt? |
| --- | --- | --- |
| Form 13F holdings: `f13_holding` 12 GB, `f13_holding_member` 5.4 GB, `f13_link_override` 0.7 GB | 18 GB | Yes, from the kept zips in `data/13f` (`oe bulk-13f`, about 6 minutes a quarter) |
| `f13_position` (derived from the holdings) | 12 GB | Yes: `oe bulk-13f --rebuild` (about 3 minutes for 5 data sets) |
| Form N-PORT: `nport_holding` | 3.4 GB | Yes: `oe bulk-nport` |
| Form N-PX votes: `npx_vote`, `npx_matter`, `npx_matter_total` | 5 GB | Yes, from the kept files in `data/npx`: `oe npx --relink` |
| Prices and what happened after: `price_daily` 1.5 GB, `outcome` 0.4 GB | 1.9 GB | Yes, from your Stooq file: `oe prices-import`, `oe outcomes-build` |
| The ledger: `insider_transaction` 1.3 GB, `filing` 0.9 GB, `filing_owner`, `ownership_issuer`, `ownership_filing`, Form 144, 13D/G and the rest | about 4 GB | Reloadable from the SEC, but it is the record: back it up |
| Evidence and models: `study_case` 0.5 GB, `model_score` 0.7 GB, runs and figures | 1.4 GB | Studies yes (`oe study all`); a model's **spent lockbox window cannot be rebuilt**, so back it up |
| Names and events: `event_feed` 0.6 GB, `people_*` 0.12 GB, registry tables | 0.9 GB | Yes: `oe events-build`, `oe people-index`, `oe registry-build` (the registry's decisions are in `registry/corrections.tsv`) |
| SEC facts: `financial_fact` 0.4 GB, `issuer_filing_item` 0.5 GB, `shares_outstanding_fact` 0.3 GB | 1.2 GB | Yes: `oe companyfacts-financials`, `oe sec-filing-items`, `oe shares-outstanding` |

**Budget:** keep 100 GB free on the drive that holds Docker's disk (the 43 GB database, the same again for a rebuild or restore, and the `data/` folder, 25 GB of downloads at the last check) and a further 5 GB per backup copy. When space runs low, drop or rebuild derived tables first (the ones marked "Yes" above); never delete `filing`, `insider_transaction` or the model tables.

**Backup.** `.\scripts\backup.ps1` writes `data\backup\ownership-core-<date>.dump` (PostgreSQL's compressed dump format), reads it back to check it, and keeps the newest 3. The default **core** backup leaves out the *data* of the large derived tables above (the tables themselves stay), so it is a small fraction of the database; `-Mode full` includes everything. It reads a consistent snapshot while the app runs, **but it holds a read lock on every table**, so do not run it during `update.ps1`, a load or a rebuild (a `TRUNCATE` would wait for it). Files under `data\` are not in it: the SEC downloads can be fetched again, but the House reports (`data\officials`) and your Stooq price file are yours to copy.

**Restore.** `.\scripts\restore.ps1 -From data\backup\<file>.dump -Compare` restores into a scratch database `ownership_restore_test` (never the live one unless you add `-ReplaceLive`), analyzes it, prints which derived tables are empty and the command that rebuilds each, and compares every table's row count with the live database. **Measured at full size on 2026-12-11** (49 GB database, nothing else running): `backup.ps1 -Mode full` took **5 min** (304 s) and wrote a **4.6 GB** file; `restore.ps1 -Compare` took **13 min** (774 s: 6 min copying the file into the container, 5 min restoring with 4 jobs, 1 min analyzing, 26 s comparing): 82 tables, 204.9 million rows, every table's row count equal to the live database. The scratch database takes about 37 GB while it exists; drop it afterwards (`docker exec oe-postgres psql -U oe -d postgres -c "DROP DATABASE ownership_restore_test"`). Keep at least twice the backup file's size free on the drive.

**Partitions.** Not built: no query measured slow enough to need them (`docker\bench.sql`: lookups 3-4 ms, company pages well under a second), and partitioning the three largest tables would be a rewrite of them. Revisit when `docker\bench.sql` shows a regression after a new quarter of 13F data.

## 5. Checks

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Database tests (need the Docker database running):

```powershell
$env:OE_TEST_DATABASE_URL = "postgres://oe:oe_dev_only@127.0.0.1:55432/ownership_test"
cargo test -p oe-store --test postgres -- --ignored --test-threads=1
```

Speed check of the cluster-buy rule on 1.44 million synthetic trades (about a third of a second):

```powershell
$env:OE_BENCH_ISSUERS = "3000"; cargo test --release -p oe-events --test bench_cluster_buy -- --ignored --nocapture
```

## 6. Reading the output

Every event line starts with `known_on`: the US Eastern date the SEC accepted the filing, the earliest the public could have known. The rules and their limits are written up in `events/specs/`; what each form contains and its traps are in `docs/field-guide/`. Nothing here is investment advice.

### Gate 3 check

```powershell
& $oe gate3-check            # coverage numbers, then data\review\gate3-worksheet.tsv (30 companies, 5 largest holders each)
& $oe gate3-check --companies 30 --top 5 --min-holders 20 --seed 2026
```

Open the worksheet, follow `report_url` (the manager's 13F, information table) and `outstanding_url` (the company's cover page), check the shares and `shares / outstanding = pct_of_company`, and write `OK` or the difference in `verdict`. Another `--seed` draws other companies.
