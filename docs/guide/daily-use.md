# Daily use

## Keep it current

```powershell
.\scripts\start.ps1 -Update
```

catches up on every filing since the last run (a day takes about 10 minutes, a month longer), then opens the app. There is nothing to schedule: run it whenever you want fresh data. `.\scripts\update.ps1` does the catching up without starting the app. It remembers where it stopped and only moves on when every download worked, so after a dropped connection just run it again.

The **Data health** page (*More* menu, or the date in the top bar) shows how recent each source is and which views were built before the newest data; the top bar warns when one is behind.

## Follow filings live

```powershell
.\target\release\oe.exe follow --alert --db
```

polls the SEC's live feeds every 30 seconds (Form 4, Form 144, Schedule 13D/G, proxy contests), saves and loads each new filing, and sends each new event once. Measured: filings saved about 1 to 1.5 minutes after the SEC accepts them. Ctrl+C stops it. Do not run it beside `update.ps1`; they share the SEC's request limit.

## Alerts

Where alerts go is set by lines in `.env`, beside your SEC contact:

| Destination | Line |
| --- | --- |
| Discord channel | `$env:OE_DISCORD_WEBHOOK_URL = "https://discord.com/api/webhooks/..."` |
| Any JSON webhook | `$env:OE_ALERT_WEBHOOK_URL = "https://..."` |
| Email | `OE_SMTP_URL`, `OE_ALERT_EMAIL_FROM`, `OE_ALERT_EMAIL_TO` (see [Alerts](../how-to-run.md#3b-alerts)) |

Treat these like passwords; `oe` never prints them. A watchlist (`--watchlist file`) limits alerts to the tickers, companies, people or rules you name. `oe alerts` sends what is new since the last run; `oe digest --to email` sends one summary of a day.

## In the browser

- **The app**: search a person, fund, company or ticker. Every number links to its filing.
- **New since you last looked** (home page): click **Watch** on a company, person or fund, and the home page lists every new Form 3/4/5, 144, 13D/G and proxy-contest filing loaded for it, and a House member's trade reports. **Mark as seen** clears the list; opening the page does not. The marks are kept in this browser only. It says when a pin could not be checked, and what it does not look at (13F reports, 8-Ks, Senate reports). **Rule matches**, below it, is the shorter list of filings that fired one of the app's rules.
- **Funds**: find a 13F manager by name or size, compare two of their quarters, and see which companies the most managers started or stopped reporting. A 13F is what was held at a quarter end, filed up to 45 days later.
- **How funds voted**: on a company page (Holders & Funds), say-on-pay, director and shareholder-proposal votes by funds and managers, and who voted against management; on a fund or manager page, how it voted. From Form N-PX, loaded with `oe npx`; votes as filed, not a judgement. Some funds split one report's votes, so a fund is said to have voted against management only when most of its shares did.
- Open **Then vs. now** on a company page. Pick a date or try the day before its latest loaded insider filing. Expand **Rows public** for the original picture, then check **Corrected later** and open both receipts to compare the filings. Bookmark the address to repeat the comparison. It covers a year of trades through the selected New York day using only locally loaded Forms 3, 4 and 5. More downloads can change the comparison. Events, 13F and 13D/G stay outside it.
- **The extension** finds the names and tickers on the page you are reading and shows who they are in the filings: [the browser extension](../../extension/README.md).

## Correcting a link between names

If two people were joined who should not be, or one person appears twice, the Review page shows the doubtful links and writes the line to add to `registry/corrections.tsv`: [correcting the registry](../corrections-guide.md).

## Backups

```powershell
.\scripts\backup.ps1                              # data\backup\ownership-core-<date>.dump; keeps the newest 3
.\scripts\restore.ps1 -From <that file> -Compare   # tries it in a scratch database, compares row counts
```

The default *core* backup holds everything that cannot be rebuilt (the ledger, the registry's history, the studies' and models' records) and leaves out the data of the big tables one command rebuilds; `-Mode full` takes everything (5 minutes and 4.6 GB for a fully loaded database here). Do not run it during an update or a load. `restore.ps1` never touches the real database unless you add `-ReplaceLive`. Your House reports and price file are files under `data\`, not in any backup: copy them yourself. Details: [Size and backups](../how-to-run.md#size-and-backups).

## Upgrading

```powershell
git pull
.\scripts\start.ps1
```

rebuilds `oe` and the web app when their sources changed and applies new database migrations; your data stays. Read the [changelog](../../CHANGELOG.md) for what changed.
