# Ownership Engine

Ownership Engine reads what US insiders, large holders, funds and members of Congress report to the SEC and the House, keeps every report with the moment it became public, and tells you what happened, each claim with the filing it rests on (its "receipt"). It runs on your own computer: a database, a local web app, a browser extension and a command-line program, `oe`. Nothing is sent anywhere except your requests to the SEC.

## What it answers

- **Who is buying or selling their own company's shares?** Insider trades (Forms 3, 4, 5), planned sales (Form 144), and insiders ending trading plans (10-Q/10-K Item 408). The **Insider trades** page lists the biggest open-market buys and sales across every company, with role, size and plan filters and a CSV download.
- **Who holds a company, and who is pushing it?** Funds' quarterly holdings (13F, N-PORT), 5% holders (Schedule 13D/G), proxy contests.
- **What do members of Congress trade?** House members' periodic transaction reports.
- **What did the public know on a given day?** Every page can show a company's filings as they stood on a past day, and what later corrections changed.
- **What happened after?** With your own price file, how prices moved after each kind of event, measured against an ordinary month, by studies whose methods were written down before they ran. None of it is advice.

## Where to start

1. [Install](install.md): the tools it needs (about 15 minutes if you have none).
2. [First run](first-run.md): one command takes you from a fresh copy to a working app on a day of real filings.
3. [Daily use](daily-use.md): keeping it current, alerts, the extension, backups.

The [glossary](../../web/src/glossary.ts) explains the words; the [command reference](../how-to-run.md) has every command; the [field guide](../field-guide/) explains each form.

## How it stays honest

- **Point in time.** Each fact has the date it was true and the time the public could know it (the SEC's acceptance time). Corrections are added beside the original, never written over it ([ADR 0002](../adr/0002-point-in-time-ledger.md)).
- **Receipts.** Every event, chart marker and table row links to the filing it comes from, and each filing has a page saying when it became public, where the stored copy came from (with its fingerprint), and what amended it.
- **Versioned rules.** An event is found by a named rule with a version (`insider.cluster_buy@1`); changing a rule makes a new version, and both specifications stay readable.
- **Studies written down first.** Each study's method and specification were committed before it ran; the reports say when nothing was found.

Licence: the code is Apache-2.0. The data you download is the SEC's and the House's; this project publishes no data ([ADR 0003](../adr/0003-data-licence.md)).
