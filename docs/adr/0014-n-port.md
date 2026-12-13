# ADR 0014: Form N-PORT holdings of each mutual fund and ETF

**Status:** accepted (2026-12-04). Roadmap Phase 3. Options and measurements before the decision:
[`docs/plans/phase-3-n-port-decision.md`](../plans/phase-3-n-port-decision.md).

## Context

A 13F (ADR 0012) lists what a *manager* held: one list for all of BlackRock's funds. Form N-PORT lists what
each *fund series* held (iShares Core S&P 500 ETF, Vanguard 500 Index Fund), with shares, value in US
dollars and percent of the fund's net assets. It answers "which funds and ETFs own this company?". The SEC
publishes it as one zip per calendar quarter of filings
(`https://www.sec.gov/files/dera/data/form-n-port-data-sets/<year>q<n>_nport.zip`), tab-separated tables
documented in `nport_readme.pdf`.

## Decision

The maintainer asked the AI assistant to decide (2026-12-04); the recommended option of the plan was taken:

- **What:** common and preferred stock held in shares only (`ASSET_CAT` EC or EP, `UNIT` NS). Bonds, cash,
  derivatives and other units are counted and dropped while reading.
- **How far back:** the newest 8 data sets (`oe bulk-nport --last 8`, the default; up to 40).
- **Grain:** one row per fund report and security (lines of the same security and direction summed), short
  positions kept apart (`PAYOFF_PROFILE` Short).
- **Fields kept:** from REGISTRANT only the CIK and name (never address, phone or LEI); from
  FUND_REPORTED_INFO the series id, name and net assets; per holding issuer name, class, shares, value,
  percent of the fund and country.
- **No CUSIPs, tickers or ISINs stored.** They are read into memory to link the holding to a company and
  then dropped (the same rule as 13F, ADR 0003/0012).
- **Linking** (`oe_store::link_fund_holdings`), in this order:
  1. the 13F linker (`link_holdings_checked`: CUSIP6 votes over the company name index, size checks) with
     dots in names turned to spaces ("Amazon.com" -> AMAZON COM);
  2. CUSIP6 groups whose holdings carry a ticker: at least 3 votes and a majority for one company, using
     `ticker_index` (the SEC ticker list's unique tickers first, then `issuer_directory` tickers not on it);
  3. a holding with no CUSIP but its own ticker.
  A CUSIP is taken from `ISSUER_CUSIP`, else from a US or Canadian ISIN.
- **Which report counts:** `nport_current` keeps one report per fund and report date (latest filed, so an
  NPORT-P/A replaces its original). A company's view uses each fund's newest report within 4 months of the
  newest report loaded (`RECENT_MONTHS`); funds that stopped reporting drop out.
- **Shown beside 13F, never added to it.** A fund's shares are also in its manager's 13F. The company page
  shows "Mutual funds and ETFs that hold it" as its own card, with that warning; the totals are never summed
  with "Funds that own it".
- **Not built, on purpose:** joining a fund series to the 13F manager that runs it. The filings do not state
  it (the registrant is the trust, not the adviser), and a guessed join would claim ownership no filing
  states.

## Storage

Migration `0027_nport`: `nport_data_set` (log), `nport_filing` (one row per report; `series_key` = series
id, else `r<registrant cik>:<SERIES NAME>`), `nport_holding` (`issuer_cik` and `linked_by`
`cusip_name` / `ticker` / NULL), `nport_current` (derived, rebuilt after each load). A data set loads in one
transaction and is skipped when already loaded (`--relink` reloads it from the kept zip with fresh links); a
report already loaded from another data set is not loaded twice.

## Measured (2026-12-04, 2024q4 to 2026q3)

- 8 zips, 3.4 GB in `data/nport/`; tables 3.5 GB; download plus load about 40 s per data set.
- 107,197 reports, 14.6 M stock holdings (of about 45 M holding rows), 9.0 M linked to a company; 15,419
  fund series; 106,236 current reports.
- Linked value per data set 71.5% to 73.7% (ticker votes add about 53,000 holdings each). For US stocks about
  85%; most unlinked US value is funds holding other funds, which is right.
- Checked: values are US dollars (value / net assets equals the filed percent); iShares Core S&P 500 ETF on
  2026-06-30 holds 503 stocks, NVIDIA 7.5%, Apple 6.6%, Microsoft 4.3%, all linked. Tesla: 1,405 funds with
  724 M shares (18% of shares outstanding), short positions in 27. `GET /v1/funds/company` 0.3 to 0.8 s.

## Consequences

- `oe bulk-nport [--last N] [--offline] [--no-load] [--relink] [--dir]`; `scripts/update.ps1` runs it.
- API: `GET /v1/funds/company?cik=&limit=`, `/v1/funds/series?id=&limit=`, `/v1/funds/search?q=`.
- Web: a card on company pages, a fund page (`#/fund?id=`), glossary term "Form N-PORT".
- Not done: older quarters, bonds, funds in the people index and registry, the fund's month-by-month
  history beyond the reports loaded.
