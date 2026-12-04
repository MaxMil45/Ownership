# Phase 3 decision: Form N-PORT (holdings of each mutual fund and ETF)

**Status:** decided 2026-12-04 (the recommendation below) and built: see [ADR 0014](../adr/0014-n-port.md). Written 2026-12-02 as a recommendation. Everything below was measured on
the SEC's 2026 Q3 data set (downloaded 2026-12-02, deleted after counting) and its readme.

## What it is

A 13F says what a *manager* held (BlackRock, Inc.: one list for all its funds). Form N-PORT says what each
*fund* held: one report per fund series (iShares Core S&P 500 ETF, Vanguard 500 Index Fund), monthly, with
the holdings, and for most positions the shares, the value and the percent of the fund's net assets. It is
how "which ETFs own Apple?" is answered. It also shows what 13F cannot: bonds, foreign shares, short
positions and the fund (not just the firm).

## What the SEC publishes

- **Data sets:** `https://www.sec.gov/data-research/sec-markets-data/form-n-port-data-sets`, one zip per
  calendar quarter, `https://www.sec.gov/files/dera/data/form-n-port-data-sets/<year>q<n>_nport.zip`, 28 zips
  from 2019 Q4 to 2026 Q3 (229 MB to 447 MB each; about 11 GB in all), "updated quarterly", only publicly
  disseminated filings. Documentation: `https://www.sec.gov/files/nport_readme.pdf` (30 tables, tab-delimited,
  UTF-8, read with the project's own PDF reader).
- **No terms of use** are stated on the page beyond the usual "as filed, no guarantee" disclaimer (the same as
  the 13F data sets). The page does not say which months of a quarter are public (the SEC releases the third
  month of each quarter 60 days after the quarter end; every other month stays non-public). One report per
  fund per quarter results.
- **Tables that matter:** `SUBMISSION`, `REGISTRANT` (the trust: name, CIK), `FUND_REPORTED_INFO` (series name
  and id, total and net assets), `FUND_REPORTED_HOLDING` (issuer name, LEI, title, **CUSIP**, balance and
  unit (`NS` shares, `PA` principal), currency value, `PERCENTAGE` of net assets, payoff profile long or
  short, asset category, issuer type, country, fair value level), `IDENTIFIERS` (ISIN, **ticker**). The other 25
  tables are derivatives, debt terms, repurchase agreements, securities lending and notes.

## Measured on 2026 Q3

| | |
| --- | --- |
| Fund reports | 14,066 from 13,201 series, $47.6 trillion of net assets (median fund $290 million) |
| Holdings rows | 5,627,083 (the holdings table alone: 952 MB uncompressed; with identifiers 1.2 GB) |
| Common stock (`EC`) | 1,878,214 rows, $36.6 trillion |
| Debt (`DBT`) | 1,664,526 rows, $7.0 trillion; loans 1.0 M rows, asset-backed 0.6 M rows |
| With a CUSIP | 62% of all rows |
| Balance in shares | 1,944,603 rows; short positions 34,305 rows |
| United States issuer | 76% of the rows |

So the part this project can use (common and preferred stock, shares, a CUSIP or ticker to link on) is about
1.9 million rows a quarter: the size of one 13F data set.

## What it would add to the app

1. On a company page, **"Funds that hold it"**: the individual funds and ETFs (SPY, VTI, QQQ, a fund's own
   name) with shares and percent of the fund, next to the managers of the 13F view. The question people ask
   about index funds ("how much of Apple is in the S&P 500 ETF?") has an answer.
2. A **fund page** (series): its holdings, concentration, change since the previous quarter; managers' pages
   could list their funds (the trust's registrant CIK joins the 13F manager only by name or by a Phase 2
   relationship, never by guess).
3. Foreign shares and bonds: a company's bonds, and holders of foreign companies that file no 13F positions.

What it does not add: who owns the fund's shares (that is not public), why anyone holds anything, or anything
newer than a quarter plus 60 days. It overlaps the 13F view heavily for stocks (the same shares are in both,
once by the manager and once by the fund): totals must never be added together, and the page would say so.

## Cost

- **Download:** 8 quarters is about 3.4 GB (7 seconds for one data set measured at 441 MB); all 28 about 11 GB.
- **Database:** keep only common and preferred stock held in shares (`EC`, `EP`, balance unit `NS`), summed per
  series and security: about 1.9 M rows a quarter, about 1 GB a quarter with its link table, the same as a 13F
  quarter. **Eight quarters: about 8 GB** (disk now: 15 GB database, 78 GB free).
- **Linking:** CUSIP and ISIN (an ISIN contains the CUSIP) only in memory, as for 13F (ADR 0003, 0009); the
  ticker in `IDENTIFIERS` is a second key. Not stored.
- **Work:** about 4 sessions: reader (`oe-bulk` module, streamed, only the three tables needed), tables and
  loader with relink and incremental rebuild (the 13F pattern), API, company and fund pages, tests, docs.
- **Risk:** the series-to-manager join (names of trusts differ from 13F filer names); bond-heavy funds are
  mostly out of scope; some value fields are in the fund's currency (use `CURRENCY_VALUE` only for USD, or the
  exchange rate column).

## Recommendation

**Yes, but after fund families (Phase 3's other open item) and limited:** common and preferred stock only,
the last 8 quarters, series-level positions, linked in memory, shown beside the 13F view with a plain note that
the two overlap. Not before the investor registry's relationships exist, because the first thing a user will
ask is "which of these funds belong to BlackRock", and a wrong guess there is worse than waiting.

**Alternatives:** (a) build it now without the manager join (a fund page that stands alone and a company list of
funds; about 3 sessions); (b) never: the 13F view already answers who owns a company, and the extra is the
fund-level view; (c) later and complete (all 28 quarters, bonds): 11 GB of downloads and about 40 GB of
database for little use in this project's scope.

## Decision needed

Which of: **recommended** (limited, after fund families), **(a) now, standalone**, or **(b) not at all**.
