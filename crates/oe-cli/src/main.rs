//! `oe`: command-line tool for the ownership engine.

mod alerts;
#[cfg(feature = "db")]
mod aliascmd;
mod args;
#[cfg(feature = "db")]
mod bulk13f;
mod bulkcmd;
#[cfg(feature = "db")]
mod bulkformd;
#[cfg(feature = "db")]
mod bulknport;
#[cfg(feature = "db")]
mod contractscmd;
mod dashboard;
#[cfg(feature = "db")]
mod dbcmd;
mod delays;
mod digest;
#[cfg(feature = "db")]
mod distresscmd;
#[cfg(feature = "db")]
mod events_db;
mod excerpt;
#[cfg(feature = "db")]
mod fund_events;
#[cfg(feature = "db")]
mod gate3cmd;
#[cfg(feature = "db")]
mod history_db;
#[cfg(feature = "db")]
mod labbook;
#[cfg(feature = "db")]
mod labcmd;
#[cfg(feature = "db")]
mod ldacmd;
#[cfg_attr(not(feature = "net"), allow(dead_code, unused_imports))]
mod leadershipcmd;
#[cfg(feature = "net")]
mod live;
mod load;
#[cfg(feature = "db")]
mod modelcmd;
#[cfg(feature = "db")]
mod modelexport;
#[cfg(feature = "db")]
mod npxcmd;
#[cfg(feature = "net")]
mod officials;
#[cfg(feature = "db")]
mod officials_db;
#[cfg(feature = "db")]
mod people;
#[cfg(feature = "net")]
mod periodic;
#[cfg(feature = "db")]
mod registrycmd;
mod sc13dhistory;
mod sc13dtext;
#[cfg(feature = "db")]
mod scorecardcmd;
#[cfg(feature = "db")]
mod seccompanies;
#[cfg(feature = "db")]
mod seqexport;
#[cfg(feature = "db")]
mod serve;
#[cfg(feature = "db")]
mod sharescmd;
#[cfg(feature = "db")]
mod siccmd;
#[cfg(feature = "db")]
mod stepgate;
#[cfg(feature = "db")]
mod studycmd;
#[cfg(feature = "db")]
mod studyjson;

use oe_core::FilingMeta;
use oe_events::{detect_cluster_buys, trades_from_document, ClusterBuyParams, InsiderTrade};
use oe_events::{detect_planned_sales, PlannedSaleParams};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
oe: ownership engine command-line tool

USAGE:
    oe parse-form4 <file.xml>
        Print every transaction in one Form 3/4/5 XML file.

    oe cluster-buys <folder> [--window <days>] [--min <insiders>] [--keep-routine]
        Parse every .xml file in a folder and report insider.cluster_buy@1 events.

    oe recent-form4 <TICKER or CIK> [--limit <n>] [--out <folder>] [--include-amendments]
        Download a company's most recent Form 4s from EDGAR (default 10) into
        data/form4/<CIK>/, each with a .meta.txt file recording when the SEC
        accepted it. Needs OE_USER_AGENT (see below).

    oe daily-form4 <YYYY-MM-DD> [--to <YYYY-MM-DD>] [--limit <n> | --all] [--out <folder>] [--include-amendments]
        Download Forms 3, 4 and 5 filed by ANY company on one day (or every weekday up
        to --to), found through the EDGAR daily index (default: the first 25 a day; a
        day has about 800 Form 4s). Saved under data/form4/<issuer CIK>/ like
        recent-form4. Needs OE_USER_AGENT. The other daily-* commands take --to too.

    oe follow [--forms 4,144,13,proxy] [--interval <seconds>] [--polls <n>] [--until <UTC time>]
              [--root <folder>] [--out <folder>] [--include-amendments] [--alert] [--watchlist <file>] [--db]
        Poll the EDGAR latest-filings feeds (default every 30 s, at least 10) and
        download each new Form 4, Form 144, Schedule 13D/13G and contested-proxy header
        as it appears, into <root>/form4, form144, sched13 and proxy (root: data; --out
        sets the Form 4 folder alone). --forms picks feeds. Runs until Ctrl-C, for
        --polls polls, or until the --until time. With --alert (implied by --watchlist),
        runs `oe alerts` after every poll on the filings of the last 14 days of the
        folders that got new filings (indexed once at start). --db loads each new filing
        into PostgreSQL (DATABASE_URL) after each poll, keeping the ledger current, and
        gives the rules its history. Needs OE_USER_AGENT.

    oe alert-delays [<YYYY-MM-DD>] [--since <UTC time>] [--data <folder>] [--state <sent.tsv>]
        How long after SEC acceptance filings were saved and alerts delivered on one US
        Eastern day (default today), from data/alerts/delivered.tsv and each filing's
        acceptance time. --since counts only filings accepted from then on (the follower's
        start; its first poll catches up on older filings).

    oe daily-form144 <YYYY-MM-DD> [--limit <n> | --all] [--out <folder>] [--include-amendments]
        Download Form 144 notices (planned insider sales) filed by any company on one
        day. Saved under data/form144/<issuer CIK>/. Needs OE_USER_AGENT.

    oe daily-periodic <YYYY-MM-DD> [--to <YYYY-MM-DD>] [--limit <n> | --all] [--forms 10-Q,10-K]
                      [--save-all] [--audit <n>] [--full] [--recheck-none] [--out <folder>]
        Find the 10-Q/10-K reports of one day (any company) whose Item 408 page says a director
        or officer adopted or terminated a Rule 10b5-1 plan, and save an excerpt of each (its
        insider-plan facts, a few KB; --full keeps the 2 MB report) under data/periodic/<CIK>/.
        Checks three small files per report and downloads the large one only when needed.
        --audit downloads <n> skipped reports too, to measure how often the cheap check is wrong.
        --recheck-none looks again at reports logged `none` (checked for terminations only).

    oe house-ptr <year> [--to <year>] [--out <folder>] [--limit <n>]
        Download the House Clerk's yearly disclosure index and every periodic transaction
        report (PTR, members' trades) it lists, as PDFs, into data/officials/house/<year>/
        with a .meta.txt each (ADR 0010). Two requests a second; saved reports are skipped.
        Use of these reports is limited by law: it refuses until you set OE_OFFICIALS_ACK=1.
        Never commit or publish them.

    oe officials-load [--root data/officials]
        Load members of Congress (names, terms, committees; from the congress-legislators
        files in <root>/legislators) and every House PTR in <root>/house into PostgreSQL,
        each report linked to the member who filed it or held back with the reason.

    oe ptr-load [--root data/officials/house]
        Read the transactions in every typed House report on disk (owner, asset, ticker,
        buy or sale, date, amount range; ADR 0011) into PostgreSQL, replacing earlier
        readings. Scanned paper reports are not read. Use limited by 5 U.S.C. 13107.

    oe official <name>
        A member of Congress by name: terms, committees, and the House periodic
        transaction reports they filed, with links (DATABASE_URL).

    oe people-index [--corrections registry/corrections.tsv]
        Rebuild the name index from the ledger (Form 3/4/5 owners, 13D/G holders,
        contested-proxy filers, members of Congress; ADR 0010). Run after loading new
        filings. A reviewed `split` in the corrections file keeps a name from joining a CIK.
        The index is derived, not part of the ledger.

    oe f13-families [--dir data/13f]
        Read who reports whose holdings from the kept 13F zips (fund families). Run after
        `oe bulk-13f`; safe to repeat.

    oe bulk-nport [--last 8] [--dir data/nport] [--offline] [--no-load] [--relink]
        What each mutual fund and ETF held: the SEC's quarterly Form N-PORT Data Sets (ADR 0014;
        about 450 MB a quarter, downloaded once into data/nport/). Stock only (common and
        preferred, in shares), linked to companies like 13F holdings; the newest 8 quarters by
        default. --relink loads data sets already loaded again from the kept zips.

    oe npx [--since 2024q3] [--max N] [--dir data/npx] [--offline] [--no-load] [--relink]
        How funds and 13F managers voted: the SEC's Form N-PX filings (ADR 0021). Downloads each
        filing once (about 20 GB read a season, kept reduced in data/npx/), loads the votes on
        companies it can link. --max stops after N filings (a random part). --relink loads every
        kept filing again with new links. --if-loaded does nothing before a first load.

    oe f13-moves
        Compare every complete 13F quarter with the one before, from the positions already loaded:
        what managers opened, added to, trimmed and closed (the Funds pages). `oe bulk-13f` does
        this itself; run it once after upgrading. About 16 minutes for 2019 to 2026.

    oe f13-members [--dir data/13f] [--since YEAR] [--redo]
        Whose accounts each line of a combination report is for (BlackRock's report names its
        included managers and says which one each line belongs to), from the kept 13F zips, so
        a manager's page and a company's holder list can split a family's holdings by member
        without counting a line twice. Needs the data sets loaded first; skips data sets already
        read unless --redo; about a minute a data set.

    oe registry-build [--corrections registry/corrections.tsv] [--allow-jump]
        One investor id over the name index, with every link explained (ADR 0013). Run after
        `oe people-index`. Stops before changing the tables if any tier-A/B rule's count jumps
        more than 3x compared to the previous build (--allow-jump overrides).

    oe study --list | oe study <name>|all [--out data/studies]
        Run a pre-written evidence study (studies/method.v1.md, studies/specs/): groups against a
        yardstick of ordinary companies of the same size and month, with bootstrap ranges by entry
        month and every case counted (no series, ended, too recent). Needs prices and
        `oe outcomes-build`. Writes report.md, figures.csv and cases.csv (no prices).

    oe lab signals|check|new|backtest|trials|candidates|report|freeze|paper|mark|recommend
        The personal Strategy Lab (ADR 0018, lab/method.v1.md): write a strategy as JSON, backtest it as a
        portfolio against SPY and a random-pick placebo with delisting scenarios, count every try, spend a
        single holdout look, freeze it, paper-trade it forward and list recommendations with the evidence
        for and against. Local only; run `oe lab` for the commands.

    oe gate3-check [--companies 30] [--top 5] [--min-holders 20] [--seed 2026] [--out data/review/gate3-worksheet.tsv]
        Roadmap Gate 3: print how many companies have a holder view (holders, shares outstanding,
        name), the quarters since 2020 and any gap, then write a worksheet of companies (spread
        over three size bands) with their largest holders, each with the SEC filing to check.

    oe registry-sample [--per-rule 30] [--seed 2026] [--out data/review/gold-worksheet.tsv]
                       [--gold registry/gold.tsv] [--corrections registry/corrections.tsv]
        Draw a deterministic stratified sample across tier-B links, open tier-C review items,
        and unlinked same-name pairs into a local worksheet under data/ for hand-checking.

    oe registry-score [--gold registry/gold.tsv] [--corrections registry/corrections.tsv] [--strict]
        Score the current registry against registry/gold.tsv: precision per rule and tier,
        tier-C acceptance rate, recall, and any wrong automatic (tier A/B) links (--strict
        exits non-zero if any wrong automatic link exists).

    oe investor <inv:cik:N | cik:N | bioguide:ID>
        What the registry knows about one investor: links with rule, tier and proof, names,
        relationships.

    oe lookup <name>
        Who is this name in the ledger: candidates (never merged), each with its identifier,
        roles at each company, latest open-market trades, 13D/G holdings, contest filings or
        House reports, every fact with its SEC link (DATABASE_URL).

    oe events-build [--form4 <dir>] [--form144 <dir>] [--sched13 <dir>] [--proxy <dir>] [--periodic <dir>] [--f13] [--rebuild-f13]
        Run every rule (their ledger versions, including Form 13F fund-position rules) and
        store the events in PostgreSQL for `oe serve` (GET /v1/events), enriching canonical
        investor ids from the registry. Without source flags, Form 4, Form 144, Schedule
        13D/G, proxy contests, and Form 13F are read directly from PostgreSQL (run `oe db-load`
        first) while Item 408 reads `data/periodic`, and unchanged Form 13F quarters reuse
        their cached events (`--rebuild-f13` forces recomputing all 13F quarters). Replaces
        the stored events; about 4 minutes on the full history.

    oe fund-events [--period YYYY-MM-DD] [--investor <id> | --cik <n>]
                   [--min-value <dollars>] [--min-weight <pct>] [--limit <n>]
        List Form 13F fund-position events (fund.new_position@2, fund.exit@2, fund.big_change@2)
        from PostgreSQL (default: latest complete quarter, up to 50 events). Needs DATABASE_URL.

    oe prices-import <file.zip | folder>
        Load daily prices from Stooq's US daily ASCII database, which you download yourself
        from stooq.com (their terms; it stays on this computer, never in the repository).
        Keeps the series of companies in the ledger and SPY (the market), checks each against
        the prices its insiders reported, and measures what happened after every event and
        insider trade (1, 3, 6 and 12 months, against SPY). History, not advice.

    oe outcomes-build [--force]
        Measure the outcomes again (after new filings or events), with the prices imported.
        Skipped, in a few seconds, when the prices, price series, events and trades are the
        same as at the last build (`--force` builds anyway).

    oe daily-delistings <YYYY-MM-DD> [--to <YYYY-MM-DD>] [--include-8k]
        Record Form 25 / 25-NSE / 15 (and optional 8-K Item 3.01 / 1.03) delisting filings
        from the EDGAR daily index into PostgreSQL. Needs OE_USER_AGENT and DATABASE_URL.

    oe companyfacts [--zip <companyfacts.zip>] [--cik <n>] [--limit <n>] [--offline]
        Load point-in-time shares-outstanding facts (with exact filing dates) from the SEC's
        companyfacts API or bulk zip into PostgreSQL.

    oe sec-filing-items [--zip data/sec/submissions.zip] [--offline | --refresh]
        Read the SEC's bulk submissions.zip (downloaded once if missing; --refresh downloads it
        again) for Form 8-K items and late-filing notices (NT 10-K/10-Q/20-F) since 2012 into
        PostgreSQL; Items 1.03 and 3.01 also go to the delisting table. Input of
        company.bankruptcy@1 and company.leadership_change@1 (8-K Item 5.02).

    oe leadership-list [--zip data/sec/submissions.zip] [--out data/eightk/list.tsv]
        List every 8-K with Item 5.02 since 2015 (company, accession, day, primary document)
        from submissions.zip, without a database. Input of leadership-read.

    oe leadership-read [--list data/eightk/list.tsv] [--out data/eightk] [--from <day>] [--to <day>]
                       [--limit <n> | --all] [--sample <n>]
        Download those 8-Ks and keep each one's Item 5.02 section as a small text file
        (data/eightk/<CIK>/<accession>.section.txt); read.tsv logs the result. Skips filings
        already read. --sample 50 reads in the fixed hash order of the acceptance test
        (events/specs/company.leadership_change.v2.md) until 50 are readable. Needs OE_USER_AGENT.

    oe leadership-show <section.txt>...
        Print what the reader finds in saved sections (kinds, persons, roles).

    oe companyfacts-financials [--zip data/sec/companyfacts.zip] [--offline | --refresh]
        Load US-GAAP assets, liabilities, equity, net income and cash, each period at its
        earliest filing date, from the SEC's bulk companyfacts.zip into PostgreSQL.

    oe model-train --list | <name> [--open-lockbox] [--out data/models]
        Run a pre-registered research model (ADR 0016), store its walk-forward / lockbox run
        in PostgreSQL, and write report.md + reliability.csv under data/models/.

    oe model-export <name>... | --all | --round2 | --freeze [--out data/research/exports]
        Export filings-only model datasets for the research playground or frozen tree training.

    oe model-scorecard --list | <name> [--artifact <file>] [--open-lockbox] [--out data/models/scorecards]
        Verify a checksummed oe.tree_ensemble.v1 frozen artifact and monitor forward lockbox
        accumulation (zero-peeking until --open-lockbox once the window resolves).
        Write a filings-only model's cases, features and reference walk-forward probabilities
        (data.csv + meta.json) for the research playground (research/). Never writes a case on
        or after the model's lockbox start; price models are refused.

    oe serve [--port 8730] [--allow-origin http://localhost:<port>] [--new-token]
        The ledger as a JSON API on this computer only (127.0.0.1), for the browser extension
        and the local app: GET /v1/health, POST /v1/lookup {\"name\": ...}, GET /v1/status,
        GET /v1/flow, GET /v1/events, GET /v1/events/counts. Every call but health needs the token printed at start (kept in
        data/serve/token.txt). Web pages cannot use it; looked-up names are never logged.
        --container: only inside the Docker image (docker/compose.yaml, profile app), listen on
        the container's network; compose publishes the port on the host's 127.0.0.1 alone.

    oe periodic-excerpt [<folder>] [--dry-run]
        Replace each saved full 10-Q/10-K report (default folder: data/periodic) with its
        excerpt, offline. Each excerpt is checked to read exactly as the report before the
        report is replaced; the report's SHA-256 is kept in its .meta.txt.

    oe daily-13dg <YYYY-MM-DD> [--limit <n> | --all] [--include-amendments] [--out <folder>]
        Download Schedule 13D and 13G filings (large holders) filed by anyone on one day,
        saved under data/sched13/<issuer CIK>/. Needs OE_USER_AGENT.

    oe activist-events [<folder>] [--min-percent <n>] [--db]
        Run activist.new_13d@1 and activist.passive_to_active@1 over downloaded 13D/13G
        files (default folder: data/sched13) and list the events, newest first. --db runs
        activist.passive_to_active@2 instead, which also finds the holder's earlier 13Gs in
        the PostgreSQL ledger when the filer did not flag them (DATABASE_URL).

    oe daily-proxy <YYYY-MM-DD> [--limit <n> | --all] [--out <folder>]
        Download the SGML header of every contested-solicitation filing (PREC14A, DEFC14A,
        PREN14A, PRRN14A, DEFN14A, DFAN14A, ...) of one day, saved under data/proxy/<CIK>/.
        Needs OE_USER_AGENT.

    oe proxy-contests [<folder>] [--db]
        Run activist.proxy_contest@1 over downloaded headers (default folder: data/proxy).
        --db runs activist.proxy_contest@2 instead: one event per contest, using the
        PostgreSQL ledger's earlier filings to tell a new contest from a continuing one.

    oe alerts [--form4 <dir>] [--form144 <dir>] [--sched13 <dir>] [--proxy <dir>] [--periodic <dir>]
              [--watchlist <file>] [--max-age <days>] [--today <YYYY-MM-DD>] [--include-undated] [--db]
              [--state <file>] [--dry-run]
        Run every event rule over the downloaded folders (default: the data/ folders that
        exist; naming one means only those) and deliver each fresh event (default: known
        in the last 3 days) once. Destinations: OE_DISCORD_WEBHOOK_URL (a Discord webhook)
        and OE_ALERT_WEBHOOK_URL (any HTTPS endpoint, JSON POST), and email (OE_SMTP_URL,
        OE_ALERT_EMAIL_FROM, OE_ALERT_EMAIL_TO: one message per pass, at most 50 alerts each);
        with none set, new alerts are printed. Deliveries are logged in data/alerts/sent.tsv. A watchlist
        has lines like `ticker AAPL`, `issuer 320193`, `insider 1494730`, `name Elliott`,
        `rule activist.new_13d@1`. --db lets the cluster-buy rule's routine-trader filter
        (insiders who trade the same month every year) see the PostgreSQL ledger's history,
        and runs activist.passive_to_active@2 (earlier 13Gs from the ledger) and
        activist.proxy_contest@2 (one alert per contest), insider.planned_sale@2 (the
        seller's earlier Form 144s) and insider.plan_terminated@2 (how long the plan
        lasted) in place of their @1.

    oe digest [<YYYY-MM-DD>] [--to console|email] [--force] [--watchlist <file>] [--db] [--dry-run]
              [--form4 <dir>] [--form144 <dir>] [--sched13 <dir>] [--proxy <dir>] [--periodic <dir>]
        One message with every event that became known on that US Eastern day (default
        today), grouped by kind, watchlist hits first, largest amounts first. --to email
        sends it through OE_SMTP_URL (once per day; --force sends again), otherwise it is
        printed. Read the same folders and --db history as `oe alerts`.

    oe bulk-insider [--from 2015q1] [--to <quarter>] [--dir data/bulk] [--dry-run] [--no-load] [--offline]
        History of Forms 3/4/5 from the SEC's quarterly Insider Transactions Data Sets: downloads
        each quarter's zip once (about 9 MB) into data/bulk/, then loads it into PostgreSQL
        (DATABASE_URL). Filing dates only, numbers to two decimals; see ADR 0008. Needs
        OE_USER_AGENT unless --offline.

    oe aliases [--offline]
        The former names of companies (formerNames of the SEC's filing list of each company,
        shared with `oe sic-codes`), so an old name finds the company in search (Facebook finds
        Meta Platforms) and company pages say what it was called.

    oe company-directory
        One name per company the ledger or the funds know (own Forms 3/4/5, else the SEC's
        ticker list, else the name funds filed), so company search and company pages cover
        every issuer, not only those with events. Run after `oe sec-companies` and `oe bulk-13f`.

    oe sic-codes [--offline] [--quarters 2]
        Each held company's SIC code (standard industry classification) and its words, from the
        SEC's filing list of the company (one request each; the lists are kept in
        data/sec/submissions/ and shared with `oe shares-outstanding`). Companies held in the
        latest loaded quarters that have none yet. Used for the industry mix on a fund's page.

    oe shares-outstanding [--offline] [--dir data/sec/frames]
        Each company's shares outstanding at every 13F quarter end, from the SEC's XBRL frames
        (two requests per quarter; cover-page count first, balance-sheet count second; an
        annual filer's latest count from up to 15 months before). Holdings then show as a
        percent of the company. Run after `oe bulk-13f`.

    oe bulk-form-d [--last 4 | --all] [--dir data/form_d] [--no-load] [--dry-run] [--offline]
        Private offerings: every Form D and Form D/A from the SEC's quarterly Form D Data Sets
        (2008 onwards, 3-4 MB a zip) into data/form_d/ and PostgreSQL: issuer, amounts offered and
        sold, investors, exemptions, and the related persons (officers, directors, promoters).
        No street address or phone number is read. Default: the newest 4 data sets. Run
        `oe registry-build` afterwards to link related persons. Needs OE_USER_AGENT unless
        --offline. See ADR 0019.

    oe lda-reports [--year 2026 [--period third_quarter] | --since 2026-10-01] [--offline] [--no-load]
                   [--refresh] [--dir data/lda]
        Lobbying reports (Lobbying Disclosure Act) from lda.gov into data/lda/ and PostgreSQL, matched
        to companies by exact name. Without --year or --since: the reports posted since the last run
        (needs a first --year run). Without a key 15 requests a minute, about 75 minutes a quarter;
        with OE_LDA_API_KEY 120. See ADR 0020.

    oe federal-contracts [--limit N] [--offline] [--refresh] [--max-age-days 30] [--dir data/contracts]
        Federal contract obligations (USAspending.gov) per matched company, by fiscal year and agency.
        At most 2 requests a second; saved figures are reused for 30 days. See ADR 0020.

    oe sec-companies [--offline] [--file data/sec/company_tickers.json]
        The SEC's list of companies with a ticker (one request): names companies that file no
        Forms 3/4/5 (foreign issuers, ETF trusts), so 13F holdings of them can be linked and they
        get a company page and appear in company search. Run `oe bulk-13f --relink` after it.

    oe bulk-13f [--last 5 | --since 2020 | --all] [--dir data/13f] [--no-load] [--dry-run] [--offline] [--rebuild] [--relink]
        Institutional managers' quarterly holdings from the SEC's Form 13F Data Sets: downloads
        each data set once (about 90 MB) into data/13f/, links holdings to companies by issuer
        name (CUSIPs are used in memory only, never stored), loads them into PostgreSQL and
        rebuilds the positions of the managers and quarters of the data sets loaded (--rebuild redoes
        every quarter). Default: the newest 5 data sets; --since 2020: every data set ending in 2020
        or later; --all: back to 2013. Run `oe people-index` afterwards. --relink links the holdings of data sets already loaded
        again from the kept zips (after `oe sec-companies`). Needs OE_USER_AGENT unless --offline.
        See ADR 0012.

    oe dashboard [--db] [--out <file.html>] [--form4 <dir>] [--form144 <dir>] [--sched13 <dir>] [--proxy <dir>] [--periodic <dir>]
        Write one HTML page (default data/report/dashboard.html) with charts and a searchable
        list of every event in the downloaded folders, each with links to its SEC filings.
        Open it in a browser; it works offline and sends nothing anywhere. --db adds a chart of
        insider buying and selling over the whole PostgreSQL ledger (DATABASE_URL).

    oe parse-13 <primary_doc.xml>
        Print the key facts of one Schedule 13D/13G XML file.

    oe parse-408 <report.htm>
        Print the insider trading arrangements (Item 408) tagged in one 10-Q or 10-K.

    oe plan-terminations <folder> [--db]
        Run insider.plan_terminated@1 over downloaded reports (default folder: data/periodic).
        --db runs insider.plan_terminated@2 instead: each termination also says when the plan
        was adopted (tagged, or from an earlier report in the ledger) and how long it lasted.

    oe parse-form144 <file.xml>
        Print the key facts of one Form 144 XML file.

    oe planned-sales <folder> [--min-value <dollars>] [--db]
        Run insider.planned_sale@1 over downloaded Form 144 files (default folder:
        data/form144) and list the events, newest first. Default minimum 1,000,000.
        --db runs insider.planned_sale@2 instead: each sale also says how many Form 144s
        the seller filed for the company in the year before (first, or routine).

    oe db-migrate
        Create or update the PostgreSQL ledger tables (migrations/). Needs DATABASE_URL.

    oe db-load <folder> [--batch <n>] [--dry-run] [--changed-within <days>]
        Load downloaded filings (every .xml with its .meta.txt, e.g. data/form4) into
        PostgreSQL. Safe to repeat: filings already stored are left untouched.
        --changed-within reads only files written in the last <days> days (for updates).
        --dry-run checks and counts everything without a database.
        Amendment (4/A, 5/A) filings are stored, but their transaction rows are
        held back until amendments can be linked to what they replace.

    oe db-status
        Counts what the ledger holds. Needs DATABASE_URL.

    oe db-link
        Runs the amendment linking pass over every waiting 3/A, 4/A, 5/A without loading
        anything (db-load runs it only when it adds filings). Use it after a change to the
        linking rules. Safe to repeat. Needs DATABASE_URL.

    oe as-of <company CIK> <YYYY-MM-DD>
        Then vs. now: the company's insider trades of the year up to that day as the public
        could see them at the end of the day (US Eastern), and what is known about the same
        days today: trades filed after the day, rows corrected by later amendments (each
        changed field), each insider's holding on the day then and now, and amendments filed
        later that were not applied (with the reason). Needs DATABASE_URL.

    oe filing <accession>
        One filing as the database holds it: when it became public (US Eastern), its source
        and SHA-256 fingerprint, its rows, what it amended or what amended it (field by
        field), and the events that cite it. Forms 3/4/5, 144, 13D/G, contest filings,
        Item 408 reports and 13F reports. Needs DATABASE_URL.

    oe data-health
        For each source (Forms 3/4/5, 144, 13D/G, contests, Item 408, 13F, N-PORT, House
        reports, your prices): the newest item, how old it is, whether that is behind, and
        when it was loaded; for each derived view (events, registry, outcomes), whether it
        was built before its newest input. Needs DATABASE_URL.

    oe db-maintain
        Refresh the database's statistics and visibility maps (VACUUM ANALYZE), so queries
        stay fast after large loads. Safe at any time; scripts/update.ps1 runs it.

    oe <step> ... --if-changed
        Run a rebuild step (ptr-load, shares-outstanding, sic-codes, aliases, company-directory,
        people-index, registry-build, events-build, outcomes-build, model-scorecard, db-maintain)
        only when a table, file or the program it depends on changed since its last successful
        --if-changed run; otherwise print that it was skipped. scripts/update.ps1 uses it.

    oe step-stamps [--clear]
        When each --if-changed step last ran and how long it took; --clear forgets them, so
        every step runs again.

    oe fetch <url> <output-file>
        Download one EDGAR document politely.

    oe version | --version | -V
    oe help

Commands that use the network need OE_USER_AGENT set to your name and email,
e.g. \"Jane Doe jane.doe@example.com\", as the SEC requires.
";

fn version_line() -> String {
    format!("oe {}", env!("CARGO_PKG_VERSION"))
}

/// Runs one command (`oe <command> ...`).
fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("parse-form4") => match args.get(1) {
            Some(file) => parse_form4(Path::new(file)),
            None => Err("parse-form4 needs a file".into()),
        },
        Some("parse-13") => match args.get(1) {
            Some(file) => parse_13_file(Path::new(file)),
            None => Err("parse-13 needs a file (a Schedule 13D/13G primary_doc.xml)".into()),
        },
        Some("parse-408") => match args.get(1) {
            Some(file) => parse_408_file(Path::new(file)),
            None => Err("parse-408 needs a file (a 10-Q or 10-K .htm)".into()),
        },
        Some("parse-form144") => match args.get(1) {
            Some(file) => parse_form144_file(Path::new(file)),
            None => Err("parse-form144 needs a file".into()),
        },
        Some("activist-events") => activist_events(&args[1..]),
        Some("proxy-contests") => proxy_contests(&args[1..]),
        Some("plan-terminations") => plan_terminations(&args[1..]),
        Some("periodic-excerpt") => excerpt::periodic_excerpt(&args[1..]),
        Some("alert-delays") => delays::alert_delays(&args[1..]),
        Some("planned-sales") => planned_sales(&args[1..]),
        Some("cluster-buys") => cluster_buys(&args[1..]),
        Some("alerts") => alerts::alerts(&args[1..]),
        Some("digest") => digest::digest(&args[1..]),
        Some("dashboard") => dashboard::dashboard(&args[1..]),
        Some("bulk-insider") => bulkcmd::bulk_insider(&args[1..]),
        Some("fetch") => match (args.get(1), args.get(2)) {
            (Some(url), Some(out)) => fetch(url, Path::new(out)),
            _ => Err("fetch needs a URL and an output file".into()),
        },
        Some("recent-form4") => recent_form4(&args[1..]),
        Some("sc13d-text") => sc13dtext::sc13d_text(&args[1..]),
        #[cfg(feature = "net")]
        Some("daily-form4") => live::daily_form4(&args[1..]),
        #[cfg(feature = "net")]
        Some("daily-13dg") => live::daily_schedule13(&args[1..]),
        #[cfg(feature = "net")]
        Some("daily-proxy") => live::daily_proxy(&args[1..]),
        #[cfg(all(feature = "net", feature = "db"))]
        Some("daily-delistings") => live::daily_delistings(&args[1..]),
        #[cfg(not(all(feature = "net", feature = "db")))]
        Some("daily-delistings") => {
            Err("daily-delistings needs both the `net` and `db` features".into())
        }
        #[cfg(feature = "net")]
        Some("daily-periodic") => periodic::daily_periodic(&args[1..]),
        #[cfg(feature = "net")]
        Some("house-ptr") => officials::house_ptr(&args[1..]),
        #[cfg(feature = "net")]
        Some("daily-form144") => live::daily_form144(&args[1..]),
        #[cfg(feature = "net")]
        Some("follow") => live::follow(&args[1..]),
        #[cfg(not(feature = "net"))]
        Some("daily-form4")
        | Some("daily-form144")
        | Some("daily-periodic")
        | Some("house-ptr")
        | Some("daily-13dg")
        | Some("daily-proxy")
        | Some("follow") => {
            Err("this build has no network support; rebuild with the default `net` feature".into())
        }
        #[cfg(feature = "db")]
        Some("db-migrate") => dbcmd::migrate(&args[1..]),
        #[cfg(feature = "db")]
        Some("db-load") => dbcmd::load(&args[1..]),
        #[cfg(feature = "db")]
        Some("db-status") => dbcmd::status(&args[1..]),
        #[cfg(feature = "db")]
        Some("db-link") => dbcmd::link(&args[1..]),
        #[cfg(feature = "db")]
        Some("data-health") => dbcmd::data_health(&args[1..]),
        #[cfg(feature = "db")]
        Some("as-of") => dbcmd::as_of(&args[1..]),
        #[cfg(feature = "db")]
        Some("filing") => dbcmd::filing(&args[1..]),
        #[cfg(feature = "db")]
        Some("db-maintain") => dbcmd::maintain(&args[1..]),
        #[cfg(feature = "db")]
        Some("step-stamps") => stepgate::step_stamps(&args[1..]),
        #[cfg(feature = "db")]
        Some("officials-load") => officials_db::officials_load(&args[1..]),
        #[cfg(feature = "db")]
        Some("official") => officials_db::official(&args[1..]),
        #[cfg(feature = "db")]
        Some("ptr-load") => officials_db::ptr_load(&args[1..]),
        #[cfg(feature = "db")]
        Some("people-index") => people::people_index(&args[1..]),
        #[cfg(feature = "db")]
        Some("lookup") => people::lookup(&args[1..]),
        #[cfg(feature = "db")]
        Some("serve") => serve::serve(&args[1..]),
        #[cfg(feature = "db")]
        Some("events-build") => events_db::events_build(&args[1..]),
        #[cfg(feature = "db")]
        Some("fund-events") => fund_events::cmd(&args[1..]),
        #[cfg(feature = "db")]
        Some("prices-import") => history_db::prices_import(&args[1..]),
        #[cfg(feature = "db")]
        Some("bulk-13f") => bulk13f::bulk_13f(&args[1..]),
        #[cfg(feature = "db")]
        Some("bulk-form-d") => bulkformd::bulk_form_d(&args[1..]),
        #[cfg(feature = "db")]
        Some("lda-reports") => ldacmd::lda_reports(&args[1..]),
        #[cfg(feature = "db")]
        Some("federal-contracts") => contractscmd::federal_contracts(&args[1..]),
        #[cfg(feature = "db")]
        Some("bulk-nport") => bulknport::bulk_nport(&args[1..]),
        #[cfg(feature = "db")]
        Some("npx") => npxcmd::npx_cmd(&args[1..]),
        #[cfg(feature = "db")]
        Some("sec-companies") => seccompanies::sec_companies(&args[1..]),
        #[cfg(feature = "db")]
        Some("shares-outstanding") => sharescmd::shares_outstanding(&args[1..]),
        #[cfg(feature = "db")]
        Some("companyfacts") => sharescmd::companyfacts(&args[1..]),
        #[cfg(feature = "db")]
        Some("sec-filing-items") => distresscmd::sec_filing_items(&args[1..]),
        Some("leadership-list") => leadershipcmd::leadership_list(&args[1..]),
        Some("leadership-read") => leadershipcmd::leadership_read(&args[1..]),
        Some("leadership-show") => leadershipcmd::leadership_show(&args[1..]),
        #[cfg(feature = "db")]
        Some("companyfacts-financials") => distresscmd::companyfacts_financials(&args[1..]),
        #[cfg(feature = "db")]
        Some("sic-codes") => siccmd::sic_codes(&args[1..]),
        #[cfg(feature = "db")]
        Some("aliases") => aliascmd::aliases(&args[1..]),
        #[cfg(feature = "db")]
        Some("company-directory") => aliascmd::company_directory(&args[1..]),
        #[cfg(feature = "db")]
        Some("f13-families") => bulk13f::f13_families(&args[1..]),
        #[cfg(feature = "db")]
        Some("f13-members") => bulk13f::f13_members(&args[1..]),
        #[cfg(feature = "db")]
        Some("f13-moves") => bulk13f::f13_moves(&args[1..]),
        #[cfg(feature = "db")]
        Some("registry-build") => registrycmd::registry_build(&args[1..]),
        #[cfg(feature = "db")]
        Some("gate3-check") => gate3cmd::gate3_check(&args[1..]),
        #[cfg(feature = "db")]
        Some("registry-sample") => registrycmd::registry_sample(&args[1..]),
        #[cfg(feature = "db")]
        Some("registry-score") => registrycmd::registry_score(&args[1..]),
        #[cfg(feature = "db")]
        Some("investor") => registrycmd::investor(&args[1..]),
        #[cfg(feature = "db")]
        Some("outcomes-build") => history_db::outcomes_build(&args[1..]),
        #[cfg(feature = "db")]
        Some("study") => studycmd::study(&args[1..]),
        #[cfg(feature = "db")]
        Some("lab") => labcmd::lab(&args[1..]),
        #[cfg(feature = "db")]
        Some("model-train") => modelcmd::model_train(&args[1..]),
        #[cfg(feature = "db")]
        Some("model-export") => modelexport::model_export(&args[1..]),
        #[cfg(feature = "db")]
        Some("model-scorecard") => scorecardcmd::model_scorecard(&args[1..]),
        #[cfg(not(feature = "db"))]
        Some("db-migrate")
        | Some("db-load")
        | Some("db-status")
        | Some("db-link")
        | Some("data-health")
        | Some("as-of")
        | Some("filing")
        | Some("db-maintain")
        | Some("step-stamps")
        | Some("officials-load")
        | Some("official")
        | Some("ptr-load")
        | Some("people-index")
        | Some("lookup")
        | Some("serve")
        | Some("events-build")
        | Some("fund-events")
        | Some("prices-import")
        | Some("outcomes-build")
        | Some("study")
        | Some("lab")
        | Some("model-train")
        | Some("model-export")
        | Some("model-scorecard")
        | Some("bulk-13f")
        | Some("bulk-form-d")
        | Some("lda-reports")
        | Some("federal-contracts")
        | Some("bulk-nport")
        | Some("npx")
        | Some("sec-companies")
        | Some("shares-outstanding")
        | Some("companyfacts")
        | Some("sec-filing-items")
        | Some("companyfacts-financials")
        | Some("sic-codes")
        | Some("aliases")
        | Some("company-directory")
        | Some("f13-families")
        | Some("f13-members")
        | Some("f13-moves")
        | Some("registry-build")
        | Some("gate3-check")
        | Some("registry-sample")
        | Some("registry-score")
        | Some("investor") => {
            Err("this build has no database support; rebuild with the default `db` feature".into())
        }
        Some("version") | Some("--version") | Some("-V") => {
            println!("{}", version_line());
            Ok(())
        }
        Some("help") | Some("--help") | Some("-h") | None => {
            print!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command {other:?}\n\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(feature = "db")]
    let result = match args.iter().position(|a| a == stepgate::FLAG) {
        Some(i) => {
            let mut rest = args.clone();
            rest.remove(i);
            stepgate::if_changed(&rest, run)
        }
        None => run(&args),
    };
    #[cfg(not(feature = "db"))]
    let result = run(&args);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Folder (under a download root) for filings whose XML the parser rejected.
/// Searches skip it, so a bad file does not stop a whole run.
pub(crate) const UNPARSED_DIR: &str = "unparsed";

/// Every `.xml` under `root`, sorted by path, skipping the `unparsed` folder.
pub(crate) fn find_xml_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    find_files(root, "xml")
}

/// Every file with the extension ``ext`` (any letter case) under ``root``,
/// sorted by path, skipping the ``unparsed`` folder.
pub(crate) fn find_files(root: &Path, ext: &str) -> Result<Vec<PathBuf>, String> {
    find_files_with(root, &[ext], None)
}

/// Every file with one of the extensions ``exts`` (any letter case) under
/// ``root``, sorted by path, skipping the ``unparsed`` folder; with
/// ``modified_since``, only files modified at or after that time.
///
/// One pass over the tree, reading each entry's type and times from the
/// folder listing itself (no extra call per file: on Windows a separate
/// `metadata` call opens every file, which took minutes for the ~470,000
/// downloaded filings).
pub(crate) fn find_files_with(
    root: &Path,
    exts: &[&str],
    modified_since: Option<std::time::SystemTime>,
) -> Result<Vec<PathBuf>, String> {
    fn walk(
        dir: &Path,
        exts: &[&str],
        since: Option<std::time::SystemTime>,
        out: &mut Vec<PathBuf>,
    ) -> Result<(), String> {
        for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            let path = entry.path();
            if kind.is_dir() {
                if entry.file_name() == UNPARSED_DIR {
                    continue;
                }
                walk(&path, exts, since, out)?;
            } else if kind.is_file()
                && path
                    .extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| exts.iter().any(|e| x.eq_ignore_ascii_case(e)))
            {
                if let Some(since) = since {
                    let fresh = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .is_ok_and(|t| t >= since);
                    if !fresh {
                        continue;
                    }
                }
                out.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    for entry in std::fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let path = entry.path();
        if kind.is_dir() {
            if entry.file_name() == UNPARSED_DIR {
                continue;
            }
            subdirs.push(path);
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| exts.iter().any(|e| x.eq_ignore_ascii_case(e)))
        {
            if let Some(since) = modified_since {
                let fresh = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t >= since);
                if !fresh {
                    continue;
                }
            }
            files.push(path);
        }
    }
    if subdirs.len() >= 16 {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let parts: Vec<Result<Vec<PathBuf>, String>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut local = Vec::new();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(dir) = subdirs.get(i) else {
                                break;
                            };
                            walk(dir, exts, modified_since, &mut local)?;
                        }
                        Ok(local)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err("walk worker panicked".into()))
                })
                .collect()
        });
        for part in parts {
            files.extend(part?);
        }
    } else {
        for dir in &subdirs {
            walk(dir, exts, modified_since, &mut files)?;
        }
    }
    files.sort();
    Ok(files)
}
fn read_document(path: &Path) -> Result<oe_core::OwnershipDocument, String> {
    let xml = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    oe_form4::parse(&xml).map_err(|e| format!("{}: {e}", path.display()))
}

fn opt(v: Option<f64>) -> String {
    v.map_or_else(|| "-".to_string(), |x| format!("{x}"))
}

/// Path of the metadata sidecar for a filing: `0001-26-000001.xml` →
/// `0001-26-000001.meta.txt`.
fn meta_path(xml_path: &Path) -> PathBuf {
    xml_path.with_extension("meta.txt")
}

/// Renders a sidecar: one `key=value` per line.
#[cfg_attr(not(feature = "net"), allow(dead_code))]
fn render_meta(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={v}\n")).collect()
}

/// Reads the sidecar next to an XML file, if there is one.
fn read_meta(xml_path: &Path) -> FilingMeta {
    let mut meta = FilingMeta {
        source: Some(xml_path.display().to_string()),
        ..FilingMeta::default()
    };
    let Ok(text) = std::fs::read_to_string(meta_path(xml_path)) else {
        return meta;
    };
    let mut stored_known_on = None;
    let mut accepted_eastern = None;
    for (key, value) in oe_core::text::key_values(&text) {
        match key {
            "accession" => meta.accession = value.parse().ok(),
            "known_on" => stored_known_on = value.parse().ok(),
            // The raw SEC timestamp is UTC. Converting it here, rather than
            // trusting the stored `known_on`, corrects sidecars written
            // before the conversion existed (they were a day late for
            // filings accepted after about 8 pm in New York).
            "accepted" => accepted_eastern = oe_core::us_eastern_date(value),
            "url" => meta.source = Some(value.to_string()),
            _ => {}
        }
    }
    meta.known_on = accepted_eastern.or(stored_known_on);
    meta
}

/// The first `max` filings that are Form 4 (and 4/A if asked), in list order.
#[cfg_attr(not(feature = "net"), allow(dead_code))]
fn select_form4s(
    filings: &[oe_edgar::FilingRef],
    include_amendments: bool,
    max: usize,
) -> Vec<oe_edgar::FilingRef> {
    filings
        .iter()
        .filter(|f| f.form == "4" || (include_amendments && f.form == "4/A"))
        .take(max)
        .cloned()
        .collect()
}

/// Older history pages, newest first. The SEC's own order is not relied on.
#[cfg_attr(not(feature = "net"), allow(dead_code))]
fn newest_pages_first(files: &[oe_edgar::HistoryFileRef]) -> Vec<&oe_edgar::HistoryFileRef> {
    let mut pages: Vec<_> = files.iter().collect();
    pages.sort_by(|a, b| b.filing_to.cmp(&a.filing_to));
    pages
}

fn parse_form4(path: &Path) -> Result<(), String> {
    let doc = read_document(path)?;
    let owner = &doc.owners[0];
    println!(
        "Form {} | issuer {} ({}) {} | owner {} {}",
        doc.document_type,
        doc.issuer.name,
        doc.issuer.ticker.as_deref().unwrap_or("no ticker"),
        doc.issuer.cik,
        owner.name,
        owner.cik
    );
    if doc.owners.len() > 1 {
        println!("joint filing with {} owners", doc.owners.len());
    }
    match doc.aff_10b5_1 {
        Some(true) => println!("10b5-1 plan box: ticked"),
        Some(false) => println!("10b5-1 plan box: not ticked"),
        None => println!("10b5-1 plan box: not present (older filing)"),
    }
    println!("date\tcode\tderivative\tshares\tprice\tshares_after\tsecurity");
    for t in &doc.transactions {
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            t.date,
            t.code.as_str(),
            t.is_derivative,
            opt(t.shares),
            opt(t.price_per_share),
            opt(t.shares_owned_after),
            t.security_title
        );
    }
    Ok(())
}

fn parse_13_file(path: &Path) -> Result<(), String> {
    let xml = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let s = oe_sched13::parse(&xml).map_err(|e| format!("{}: {e}", path.display()))?;
    println!(
        "{} | issuer {} {} | class {} | event {}{}",
        s.submission_type,
        s.issuer_name,
        s.issuer_cik,
        s.class_title,
        s.event_date.map_or("?".to_string(), |d| d.to_string()),
        s.amendment_no
            .map_or(String::new(), |n| format!(" | amendment {n}"))
    );
    if let Some(prev) = &s.previous_accession {
        println!("amends {prev}");
    }
    println!(
        "CUSIP: {}",
        if s.cusips.is_empty() {
            "-".to_string()
        } else {
            s.cusips.join(", ")
        }
    );
    if let Some(flag) = s.previously_filed_13g {
        println!(
            "previously filed a 13G for this holding: {}",
            if flag { "yes" } else { "no" }
        );
    }
    if !s.rules.is_empty() {
        println!("filed under: {}", s.rules.join("; "));
    }
    println!("person	cik	type	group	shares	percent	sole_vote	shared_vote");
    for p in &s.persons {
        println!(
            "{}	{}	{}	{}	{}	{}	{}	{}",
            p.name,
            p.cik.map_or("-".to_string(), |c| c.to_string()),
            p.person_type.as_deref().unwrap_or("-"),
            p.member_of_group.as_deref().unwrap_or("-"),
            opt(p.aggregate_shares),
            opt(p.percent_of_class),
            opt(p.sole_voting),
            opt(p.shared_voting)
        );
    }
    if let Some(purpose) = &s.purpose_of_transaction {
        let one_line: String = purpose.split_whitespace().collect::<Vec<_>>().join(" ");
        println!(
            "Item 4 (purpose): {}",
            one_line.chars().take(400).collect::<String>()
        );
    }
    Ok(())
}

fn parse_408_file(path: &Path) -> Result<(), String> {
    let html = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc = oe_item408::extract(&html);
    println!(
        "{} | {} | CIK {} | period ending {}",
        doc.document_type.as_deref().unwrap_or("?"),
        doc.registrant.as_deref().unwrap_or("?"),
        doc.cik.map_or("?".to_string(), |c| c.to_string()),
        doc.period_end.map_or("?".to_string(), |d| d.to_string())
    );
    if !doc.uses_ecd_tags {
        println!("no ecd (insider trading arrangement) tags in this report");
        return Ok(());
    }
    let f = &doc.company_flags;
    let show = |v: Option<bool>| v.map_or("-", |b| if b { "yes" } else { "no" });
    println!(
        "company-level statements: 10b5-1 adopted {}, terminated {}; other arrangements adopted {}, terminated {}",
        show(f.rule_10b5_1_adopted),
        show(f.rule_10b5_1_terminated),
        show(f.non_rule_adopted),
        show(f.non_rule_terminated)
    );
    println!("{} trading arrangement(s)", doc.arrangements.len());
    for a in &doc.arrangements {
        let status = match (a.rule_10b5_1_adopted, a.rule_10b5_1_terminated) {
            (true, false) => "ADOPTED",
            (false, true) => "TERMINATED",
            (true, true) => "ADOPTED+TERMINATED",
            _ if a.non_rule_adopted => "non-10b5-1 adopted",
            _ if a.non_rule_terminated => "non-10b5-1 terminated",
            _ => "no flag",
        };
        println!(
            "  {status:<10} {} | {} | adopted {} | terminated {} | expires {} | shares {}",
            a.person.as_deref().unwrap_or("?"),
            a.title.as_deref().unwrap_or("?"),
            a.adoption_date.map_or("-".to_string(), |d| d.to_string()),
            a.termination_date
                .map_or("-".to_string(), |d| d.to_string()),
            a.expiration_date.map_or("-".to_string(), |d| d.to_string()),
            opt(a.securities_amount)
        );
    }
    Ok(())
}

fn parse_form144_file(path: &Path) -> Result<(), String> {
    let xml = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let f = oe_form144::parse(&xml).map_err(|e| format!("{}: {e}", path.display()))?;
    println!(
        "Form {} | issuer {} {} | seller {} ({})",
        f.submission_type,
        f.issuer_name,
        f.issuer_cik,
        f.seller_name,
        f.relationships.join(", ")
    );
    println!(
        "to sell: {} units, ${} | plan adopted: {}",
        opt(f.total_units()),
        opt(f.total_market_value()),
        if f.plan_adoption_dates.is_empty() {
            "no plan listed".to_string()
        } else {
            f.plan_adoption_dates
                .iter()
                .map(|d| d.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    println!("class\tunits\tvalue\tapprox_sale_date\tof_outstanding");
    for s in &f.securities {
        println!(
            "{}\t{}\t{}\t{}\t{}",
            s.class_title,
            opt(s.units),
            opt(s.aggregate_market_value),
            s.approx_sale_date
                .map_or("-".to_string(), |d| d.to_string()),
            opt(s.units_outstanding)
        );
    }
    println!(
        "sold in the past 3 months: {} units in {} sale(s)",
        f.units_sold_past_3_months(),
        f.sold_past_3_months.len()
    );
    Ok(())
}

fn activist_events(args: &[String]) -> Result<(), String> {
    let mut folder: Option<PathBuf> = None;
    let mut params = oe_events::ActivistParams::default();
    let mut with_db = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--min-percent" => {
                params.min_percent =
                    args::non_negative(&mut it, "--min-percent", "a number such as 5")?
            }
            "--db" => with_db = true,
            other if folder.is_none() => folder = Some(PathBuf::from(other)),
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let folder = folder.unwrap_or_else(|| PathBuf::from("data/sched13"));

    let loaded = load::schedule13(&folder, None)?;
    let (files, failed) = (loaded.files, loaded.failed);
    let (mut events, pta_id) = if with_db {
        let earlier = alerts::ledger_13gs(&loaded.items)?;
        println!("{} earlier 13G(s) from the database", earlier.len());
        (
            oe_events::detect_activist_events_with_ledger(&loaded.items, &params, &earlier),
            oe_events::activist::PASSIVE_TO_ACTIVE_V2_RULE_ID,
        )
    } else {
        (
            oe_events::detect_activist_events(&loaded.items, &params),
            oe_events::activist::PASSIVE_TO_ACTIVE_RULE_ID,
        )
    };
    // Newest first; within a day, the larger holding first.
    events.sort_by(|a, b| {
        b.known_on.cmp(&a.known_on).then(
            b.largest_percent
                .partial_cmp(&a.largest_percent)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    let count = |id: &str| events.iter().filter(|e| e.rule_id == id).count();
    println!(
        "{files} file(s), {failed} unreadable: {} event(s) from activist.new_13d@1 (at least {}%), {} from {pta_id}",
        count(oe_events::activist::NEW_13D_RULE_ID),
        params.min_percent,
        count(pta_id)
    );
    println!("known_on\trule\tissuer\tholders\tpercent\tshares\tgroup\tevent_date\tearlier_13g");
    for e in &events {
        let holders = e.holders.join("; ");
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            e.known_on.map_or("?".to_string(), |d| d.to_string()),
            e.rule_id.trim_start_matches("activist."),
            e.issuer_name,
            holders.chars().take(70).collect::<String>(),
            e.largest_percent
                .map_or("-".to_string(), |p| format!("{p:.1}")),
            opt(e.largest_shares),
            if e.is_group { "group" } else { "-" },
            e.event_date.map_or("-".to_string(), |d| d.to_string()),
            e.earlier_13g
                .as_ref()
                .map_or("-".to_string(), |(a, d, _)| format!("{a} ({d})"))
        );
    }
    Ok(())
}
fn proxy_contests(args: &[String]) -> Result<(), String> {
    let with_db = args.iter().any(|a| a == "--db");
    let rest: Vec<&String> = args.iter().filter(|a| *a != "--db").collect();
    let folder = match rest.as_slice() {
        [] => PathBuf::from("data/proxy"),
        [one] => PathBuf::from(one),
        _ => return Err("proxy-contests takes one folder, for example data/proxy".into()),
    };
    let loaded = load::contest_filings(&folder, None)?;
    let (mut events, rule) = if with_db {
        let earlier = alerts::ledger_contests(&loaded.items)?;
        println!("{} contest filing(s) from the database", earlier.len());
        (
            oe_events::detect_proxy_contests_with_ledger(&loaded.items, &earlier),
            oe_events::proxy_contest::RULE_ID_V2,
        )
    } else {
        (
            oe_events::detect_proxy_contests(&loaded.items),
            oe_events::proxy_contest::RULE_ID,
        )
    };
    events.sort_by_key(|e| std::cmp::Reverse(e.last_known_on));
    println!(
        "{} header(s), {} unreadable or without a subject: {} event(s) from {rule}",
        loaded.files,
        loaded.failed,
        events.len()
    );
    println!(
        "last_known_on\tissuer\tchallengers\tfilings\tchallenger_proxy\tcompany_contested_proxy\tcontest_start"
    );
    for e in &events {
        let challengers: Vec<&str> = e.challengers.iter().map(|p| p.name.as_str()).collect();
        let forms: Vec<&str> = e.filings.iter().map(|f| f.form.as_str()).collect();
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            e.last_known_on.map_or("?".to_string(), |d| d.to_string()),
            e.issuer_name,
            if challengers.is_empty() {
                "-".to_string()
            } else {
                challengers.join("; ")
            },
            forms.join(","),
            if e.challenger_proxy_statement {
                "yes"
            } else {
                "-"
            },
            if e.company_contested_proxy {
                "yes"
            } else {
                "-"
            },
            e.contest_start.map_or("-".to_string(), |d| d.to_string())
        );
    }
    Ok(())
}
fn plan_terminations(args: &[String]) -> Result<(), String> {
    let with_db = args.iter().any(|a| a == "--db");
    let rest: Vec<&String> = args.iter().filter(|a| *a != "--db").collect();
    let folder = match rest.as_slice() {
        [] => PathBuf::from("data/periodic"),
        [one] => PathBuf::from(one),
        _ => return Err("plan-terminations takes one folder, for example data/periodic".into()),
    };
    let (loaded, with_tags) = load::plan_termination_events(&folder, with_db)?;
    let mut events = loaded.items;
    let rule = if with_db {
        oe_events::plan_terminated::RULE_ID_V2
    } else {
        oe_events::plan_terminated::RULE_ID
    };

    // Newest first.
    events.sort_by_key(|e| std::cmp::Reverse(e.known_on));
    println!(
        "{} report(s), {} with insider-trading tags, {} unreadable, {} event(s) from {rule}",
        loaded.files,
        with_tags,
        loaded.failed,
        events.len()
    );
    println!(
        "known_on\tissuer\tperson\ttitle\tterminated\tperiod_end\treplaced\tform\tadopted\tdays"
    );
    for e in &events {
        let (adopted, days) = match &e.plan_life {
            None => ("-".to_string(), "-".to_string()),
            Some(l) => (
                format!(
                    "{}{}",
                    l.adopted_on,
                    l.adoption_report
                        .as_ref()
                        .map_or(String::new(), |a| format!(" (report {a})"))
                ),
                match l.days {
                    None => "adopted after the end?".to_string(),
                    Some(d) => format!(
                        "{}{d}{}",
                        if l.days_at_most { "at most " } else { "" },
                        if l.within_cooling_off {
                            ", within cooling-off"
                        } else {
                            ""
                        }
                    ),
                },
            ),
        };
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{adopted}\t{days}",
            e.known_on.map_or("?".to_string(), |d| d.to_string()),
            e.issuer_name.as_deref().unwrap_or("?"),
            e.person.as_deref().unwrap_or("?"),
            e.title.as_deref().unwrap_or("?"),
            match (e.termination_date, e.rejected_termination_date) {
                (Some(d), _) => d.to_string(),
                (None, Some(bad)) => format!("tag {bad} rejected (after the period)"),
                (None, None) => "not tagged".to_string(),
            },
            e.period_end.map_or("-".to_string(), |d| d.to_string()),
            if e.replaced_in_filing {
                "new plan adopted"
            } else {
                "no new plan"
            },
            e.form.as_deref().unwrap_or("?")
        );
    }
    Ok(())
}
fn planned_sales(args: &[String]) -> Result<(), String> {
    let mut folder: Option<PathBuf> = None;
    let mut params = PlannedSaleParams::default();
    let mut with_db = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--min-value" => {
                params.min_value =
                    args::non_negative(&mut it, "--min-value", "a number of dollars")?
            }
            "--db" => with_db = true,
            other if folder.is_none() => folder = Some(PathBuf::from(other)),
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let folder = folder.ok_or("planned-sales needs a folder, for example data/form144")?;

    let loaded = load::form144(&folder, None)?;
    let (files, failed) = (loaded.files, loaded.failed);
    let (mut events, rule) = if with_db {
        let earlier = alerts::ledger_notices(&loaded.items)?;
        println!("{} earlier notice(s) from the database", earlier.len());
        (
            oe_events::detect_planned_sales_with_ledger(&loaded.items, &params, &earlier),
            oe_events::planned_sale::RULE_ID_V2,
        )
    } else {
        (
            detect_planned_sales(&loaded.items, &params),
            oe_events::planned_sale::RULE_ID,
        )
    };
    // Newest first; within a day, the largest sale first.
    events.sort_by(|a, b| {
        b.known_on.cmp(&a.known_on).then(
            b.aggregate_market_value
                .partial_cmp(&a.aggregate_market_value)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    println!(
        "{files} file(s), {failed} not Form 144 XML, {} event(s) from {rule} (at least ${:.0})",
        events.len(),
        params.min_value
    );
    println!("known_on	issuer	seller	units	value	%outstanding	planned_for	plan	past_year");
    for e in &events {
        let past = match &e.history {
            None => "-".to_string(),
            Some(h) if h.notices_past_year == 0 => "first".to_string(),
            Some(h) => format!(
                "{} in {} month(s){}",
                h.notices_past_year,
                h.months_past_year,
                if h.routine { ", routine" } else { "" }
            ),
        };
        println!(
            "{}	{}	{}	{}	{:.0}	{}	{}	{}	{past}",
            e.known_on.map_or("?".to_string(), |d| d.to_string()),
            e.issuer_name,
            e.seller,
            opt(e.units),
            e.aggregate_market_value,
            e.percent_of_outstanding
                .map_or("-".to_string(), |p| format!("{p:.3}")),
            e.approx_sale_date
                .map_or("-".to_string(), |d| d.to_string()),
            e.plan_adopted_on
                .map_or("no plan".to_string(), |d| format!("plan {d}"))
        );
    }
    Ok(())
}

fn cluster_buys(args: &[String]) -> Result<(), String> {
    let mut folder: Option<PathBuf> = None;
    let mut params = ClusterBuyParams::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--window" => {
                params.window_days = args::value(&mut it, "--window", "a number of days", |_| true)?
            }
            "--min" => {
                params.min_insiders =
                    args::value(&mut it, "--min", "a number of insiders", |_| true)?
            }
            "--keep-routine" => params.routine_lookback_years = 0,
            other if folder.is_none() => folder = Some(PathBuf::from(other)),
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let folder = folder.ok_or("cluster-buys needs a folder")?;

    let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml")))
        .collect();
    paths.sort();

    let mut trades: Vec<InsiderTrade> = Vec::new();
    for path in &paths {
        let doc = read_document(path)?;
        trades.extend(trades_from_document(&doc, &read_meta(path)));
    }

    let events = detect_cluster_buys(&trades, &trades, &params);
    println!(
        "{} files, {} transactions, {} event(s) (window {} days, at least {} insiders)",
        paths.len(),
        trades.len(),
        events.len(),
        params.window_days,
        params.min_insiders
    );
    for e in &events {
        println!(
            "\n{} | {} {} | {} to {} | {} insiders | ${:.0} bought{}",
            e.rule_id,
            e.ticker.as_deref().unwrap_or("?"),
            e.issuer,
            e.window_start,
            e.window_end,
            e.insiders.len(),
            e.total_value,
            if e.trades_without_value > 0 {
                format!(" (+{} buys without a price)", e.trades_without_value)
            } else {
                String::new()
            }
        );
        match e.known_on {
            Some(d) => println!("  knowable on {d}"),
            None => println!(
                "  knowable on: unknown (some files have no .meta.txt; download with recent-form4)"
            ),
        }
        for t in &e.trades {
            println!(
                "  {}  {:<28} {:>10} @ {:<8} {}",
                t.date,
                t.owner_name,
                opt(t.shares),
                opt(t.price_per_share),
                t.officer_title
                    .as_deref()
                    .unwrap_or(if t.is_director { "Director" } else { "" })
            );
        }
    }
    Ok(())
}

#[cfg(feature = "net")]
fn fetch(url: &str, out: &Path) -> Result<(), String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    // Bytes as served: a zip or a PDF must not go through text decoding.
    let n = client.save_to_file(url, out).map_err(|e| e.to_string())?;
    println!("saved {n} bytes to {}", out.display());
    Ok(())
}

#[cfg(not(feature = "net"))]
fn fetch(_url: &str, _out: &Path) -> Result<(), String> {
    Err("this build has no network support; rebuild with the default `net` feature".into())
}

struct RecentArgs {
    company: String,
    limit: usize,
    out: Option<PathBuf>,
    include_amendments: bool,
}

fn parse_recent_args(args: &[String]) -> Result<RecentArgs, String> {
    let mut parsed = RecentArgs {
        company: String::new(),
        limit: 10,
        out: None,
        include_amendments: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--limit" => parsed.limit = args::positive(&mut it, "--limit")?,
            "--out" => parsed.out = Some(args::folder(&mut it, "--out")?),
            "--include-amendments" => parsed.include_amendments = true,
            other if parsed.company.is_empty() => parsed.company = other.to_string(),
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if parsed.company.is_empty() {
        return Err("recent-form4 needs a ticker (e.g. AAPL) or a CIK".into());
    }
    Ok(parsed)
}

#[cfg(feature = "net")]
fn recent_form4(args: &[String]) -> Result<(), String> {
    use oe_edgar::{
        find_ticker, history_page_url, parse_company_tickers, parse_history_page,
        parse_submissions, submissions_url,
    };

    let args = parse_recent_args(args)?;
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;

    let cik: u64 = if args.company.bytes().all(|b| b.is_ascii_digit()) {
        args.company.parse().map_err(|_| "invalid CIK")?
    } else {
        let list = client
            .get_text(oe_edgar::COMPANY_TICKERS_URL)
            .map_err(|e| e.to_string())?;
        let entries = parse_company_tickers(&list).map_err(|e| e.to_string())?;
        let entry = find_ticker(&entries, &args.company)
            .ok_or_else(|| format!("ticker {:?} not found in the SEC list", args.company))?;
        println!("{} is {} (CIK {})", entry.ticker, entry.title, entry.cik);
        entry.cik
    };

    let body = client
        .get_text(&submissions_url(cik))
        .map_err(|e| e.to_string())?;
    let subs = parse_submissions(&body).map_err(|e| e.to_string())?;
    let mut wanted = select_form4s(&subs.recent, args.include_amendments, args.limit);
    // The recent list holds about the latest thousand filings. If it does not
    // contain enough Form 4s, follow the older history pages, newest first.
    for page in newest_pages_first(&subs.older_files) {
        if wanted.len() >= args.limit {
            break;
        }
        println!(
            "only {} found so far; reading older history {} ({} to {})",
            wanted.len(),
            page.name,
            page.filing_from,
            page.filing_to
        );
        let rows = client
            .get_text(&history_page_url(&page.name))
            .map_err(|e| e.to_string())
            .and_then(|body| parse_history_page(&body).map_err(|e| e.to_string()));
        match rows {
            Ok(rows) => wanted.extend(select_form4s(
                &rows,
                args.include_amendments,
                args.limit - wanted.len(),
            )),
            Err(e) => {
                eprintln!(
                    "  could not read {}: {e}; stopping the history search",
                    page.name
                );
                break;
            }
        }
    }
    if wanted.is_empty() {
        println!("{} has no Form 4s in its recent filings", subs.name);
        return Ok(());
    }

    let out = args
        .out
        .unwrap_or_else(|| PathBuf::from(format!("data/form4/{cik:010}")));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "{}: downloading {} Form 4(s) into {}",
        subs.name,
        wanted.len(),
        out.display()
    );

    let (mut saved, mut skipped, mut failed) = (0, 0, 0);
    for filing in wanted {
        let xml_path = out.join(format!("{}.xml", filing.accession));
        if xml_path.exists() {
            skipped += 1;
            continue;
        }
        let url = filing.raw_document_url(cik);
        let xml = match client.get_text(&url) {
            Ok(x) if x.contains("<ownershipDocument") => x,
            Ok(_) => {
                eprintln!(
                    "  {}: not an ownership XML document, skipped ({url})",
                    filing.accession
                );
                failed += 1;
                continue;
            }
            Err(e) => {
                eprintln!("  {}: {e}", filing.accession);
                failed += 1;
                continue;
            }
        };
        std::fs::write(&xml_path, &xml).map_err(|e| format!("{}: {e}", xml_path.display()))?;
        let known_on = filing.known_on().map(|d| d.to_string()).unwrap_or_default();
        let meta = render_meta(&[
            ("accession", &filing.accession),
            ("form", &filing.form),
            ("known_on", &known_on),
            ("accepted", &filing.acceptance_date_time),
            ("filing_date", &filing.filing_date),
            ("report_date", &filing.report_date),
            ("company_cik", &format!("{cik:010}")),
            ("url", &url),
        ]);
        std::fs::write(meta_path(&xml_path), meta)
            .map_err(|e| format!("{}: {e}", xml_path.display()))?;
        saved += 1;

        match oe_form4::parse(&xml) {
            Ok(doc) => {
                let codes: Vec<&str> = doc.transactions.iter().map(|t| t.code.as_str()).collect();
                println!(
                    "  {}  accepted {}  {:<30} codes [{}]",
                    filing.accession,
                    if known_on.is_empty() { "?" } else { &known_on },
                    doc.owners.first().map_or("?", |o| o.name.as_str()),
                    codes.join(" ")
                );
            }
            Err(e) => eprintln!(
                "  {}: saved, but the parser failed: {e}  <- please keep this file, it is a new test case",
                filing.accession
            ),
        }
    }
    println!("done: {saved} saved, {skipped} already present, {failed} failed");
    if saved > 0 {
        println!(
            "next: cargo run -p oe-cli -- cluster-buys {}",
            out.display()
        );
    }
    Ok(())
}

#[cfg(not(feature = "net"))]
fn recent_form4(args: &[String]) -> Result<(), String> {
    parse_recent_args(args)?;
    Err("this build has no network support; rebuild with the default `net` feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_round_trip() {
        let dir = std::env::temp_dir().join(format!("oe-cli-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let xml = dir.join("0009999901-26-000003.xml");
        std::fs::write(&xml, "<ownershipDocument/>").unwrap();
        std::fs::write(
            meta_path(&xml),
            render_meta(&[
                ("accession", "0009999901-26-000003"),
                ("known_on", "2026-03-11"),
                ("url", "https://example.invalid/x.xml"),
            ]),
        )
        .unwrap();
        let meta = read_meta(&xml);
        assert_eq!(
            meta.accession.map(|a| a.to_string()).as_deref(),
            Some("0009999901-26-000003")
        );
        assert_eq!(meta.known_on, oe_core::Date::from_ymd(2026, 3, 11));
        assert_eq!(
            meta.source.as_deref(),
            Some("https://example.invalid/x.xml")
        );

        let missing = read_meta(&dir.join("absent.xml"));
        assert!(missing.known_on.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sidecar_known_on_is_rederived_from_the_utc_timestamp() {
        let dir = std::env::temp_dir().join(format!("oe-cli-tz-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let xml = dir.join("0009999901-25-000001.xml");
        // An old sidecar: known_on is the UTC date, a day late.
        std::fs::write(
            meta_path(&xml),
            render_meta(&[
                ("accession", "0009999901-25-000001"),
                ("known_on", "2026-01-01"),
                ("accepted", "2026-01-01T02:09:16.000Z"),
            ]),
        )
        .unwrap();
        assert_eq!(
            read_meta(&xml).known_on,
            oe_core::Date::from_ymd(2025, 12, 31)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn filing(accession: &str, form: &str) -> oe_edgar::FilingRef {
        oe_edgar::FilingRef {
            accession: accession.into(),
            form: form.into(),
            filing_date: "2026-01-01".into(),
            report_date: String::new(),
            acceptance_date_time: String::new(),
            primary_document: "x.xml".into(),
            items: String::new(),
        }
    }

    #[test]
    fn selects_form4s_in_order_up_to_the_limit() {
        let list = [
            filing("a", "10-K"),
            filing("b", "4"),
            filing("c", "4/A"),
            filing("d", "5"),
            filing("e", "4"),
        ];
        let accs = |v: Vec<oe_edgar::FilingRef>| -> Vec<String> {
            v.into_iter().map(|f| f.accession).collect()
        };
        assert_eq!(accs(select_form4s(&list, false, 10)), ["b", "e"]);
        assert_eq!(accs(select_form4s(&list, true, 10)), ["b", "c", "e"]);
        assert_eq!(accs(select_form4s(&list, true, 2)), ["b", "c"]);
        assert!(select_form4s(&list, true, 0).is_empty());
    }

    #[test]
    fn history_pages_are_read_newest_first_whatever_the_sec_order() {
        let page = |name: &str, to: &str| oe_edgar::HistoryFileRef {
            name: name.into(),
            filing_from: String::new(),
            filing_to: to.into(),
        };
        let files = [
            page("old", "2010-01-01"),
            page("new", "2018-06-16"),
            page("mid", "2014-03-03"),
        ];
        let order: Vec<&str> = newest_pages_first(&files)
            .into_iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(order, ["new", "mid", "old"]);
    }

    #[test]
    fn recent_args() {
        let a: Vec<String> = ["AAPL", "--limit", "5", "--include-amendments"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let p = parse_recent_args(&a).unwrap();
        assert_eq!(
            (p.company.as_str(), p.limit, p.include_amendments),
            ("AAPL", 5, true)
        );
        assert!(parse_recent_args(&[]).is_err());
        assert!(parse_recent_args(&["X".into(), "--limit".into(), "0".into()]).is_err());
    }

    #[test]
    fn version_line_reports_package_version() {
        assert_eq!(version_line(), format!("oe {}", env!("CARGO_PKG_VERSION")));
        assert!(version_line().starts_with("oe "));
    }
}
