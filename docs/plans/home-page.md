# Plan: a clearer home page

Written 2026-12-08 at the maintainer's request ("it has a lot of stuff just not presented well"). All five steps are done.

## What was wrong (seen on the real data, 2026-12-08)

1. The first screen was mostly explanation: six text cards before any data, wrapping 5 + 1.
2. "Latest events" showed only Form 144 planned sales (about 34,000 of 53,000 events), so cluster buys, 13Ds, fund moves and Congress never appeared.
3. Event rows were hard to scan: the amount twice, names in capitals as filed ("GARRETT MARK"), no ticker, two funds of one family selling the same stock on the same day as two rows.
4. The number tiles showed the database's size, not what is happening.
5. The charts did not read well: sales so much larger than buys that buys were invisible; nine stacked series with repeated colours; tiny axis labels; the 1y/5y/All switch apart from the charts.
6. How fresh the data was showed only in a small grey corner label.

## Steps

1. **DONE: "The last 7 days" digest.** One card per kind (insider buying, planned insider sales, activists and 5% holders, fund moves, members of Congress): the last 7 days' count against the median of the 12 weeks before, a 13-week bar sparkline (hover shows each week), and the 3 largest or latest items with ticker, company, who and amount. The newest event's date is shown under the search box. Fund moves list the last 13 weeks (13F reports come once a quarter); Congress lists the latest trades by report date, leaving out trade dates after the report (typos). `GET /v1/events` gained `sort=largest`.
2. **DONE: a cleaner event list** (home, Latest events, company pages): columns date, kind, ticker, company, who, amount; the headline moves into the opened row; names filed in capitals are shown in ordinary case (as filed on hover); "routine seller" is a badge; same day, kind and company share one row ("2 filings"). On the home page, buttons filter the list by kind.
3. **DONE: charts that answer one question each.** Buys and sales in two panels with their own scales (buys visible), readable dollar labels, this month against the 12-month average; "Events per month" leaves the home page for the Latest events page (the sparklines replace it); the range switch moves into the chart's header; one colour per kind with no repeats (the digest already uses `--s1`..`--s5` in fixed order), checked in light and dark. As built: one full-width home card with two panels (Bought `--buy`, Sold `--sell`), each with its own scale and gridlines, one hover band showing both months, a table view; a summary line (the last full month against the mean of up to 12 before); the unfinished current month drawn faded; year labels on long ranges. Latest events shows events per month as one small panel per digest kind in the digest's colours, only when no filter is set.
4. **DONE: explaining below the data.** The six section cards sit under the data as a shorter "Explore" grid; the number tiles are gone and the database totals (filings, trades, notices, stakes) are one "Data on this computer" line at the foot of the page.
5. **DONE: checks.** For steps 1-4: phone width (no sideways scroll; the top bar and the two chart cards used to overflow at 375 px), unit tests for the digest and name helpers, the API change in `docs/api-v1.md` and its tests, a browser check on the real database at 1280 and 390 px, light and dark. Keyboard and screen readers (2026-12-08): a "Skip to content" link first on every page (it moves focus, since the address holds the route); the content is a `<main>` landmark and the menu a labelled `<nav>`; on a new page focus moves to the content (not on the home page, whose search box takes it); one visible focus ring everywhere; the month charts take focus, the arrow keys (Home, End, Escape) step through the months and a hidden live region reads each month, while the hover card is hidden from screen readers (it changed on every mouse move); choosing a kind on the home list is announced; the status dot is no longer read as "black circle"; light-mode muted text went from #898781 (3.4:1 on the page) to #6b6a65 (5.1:1). Checked in the browser with the real database; not yet with a real screen reader.

## Known gaps found on the way

- Cluster buys built from the ledger carry no company name and sometimes the ticker "N/A"; the page shows "SEC company <number>" for them. Fix in `events_db::ledger_cluster_buys` (take the name from `ownership_issuer`).
- The Congress card reads up to 500 trades of the last 120 days by trade date and picks the latest reports from those; a report filed late for an old trade may be missed. An `officials/trades` sort by report date would fix it.
