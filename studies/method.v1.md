# Study method `method@1`

**Status:** written 2026-12-04, before any study below was run. Every study spec in `studies/specs/` names the
method version it uses. Changing anything here makes `method@2`; the studies that use it then get new versions too.

This is the common part of every evidence study (roadmap Phase 4): how cases enter, how they are measured, what
they are compared with, how uncertain the figures are, and what is counted instead of dropped. A study spec adds
only its population, its groups and its declared expectations.

Studies describe what happened after filings in the past. They are not predictions, signals or advice, and no
study result changes an event rule by itself (a rule change is a new rule version with its own spec).

## Written before the numbers

A spec is committed and pushed before its study code is run on the real ledger, so the git history shows the
question, groups, metric and expectations were fixed before the results were known. The History page (2026-11-25)
already showed whole-family results (for example all insider buys, all cluster buys); no split into the groups
below had been computed or looked at when the specs were written. A spec changed after its first run is a new
version, and the report says which versions were run.

## Cases and entry

* A **case** is one row of the study's population: an event of the feed, or one insider's open-market buy day at
  one company (the same unit as the History page, `oe_store::build_outcomes`).
* `known_on` is the US Eastern date the SEC accepted the filing that made the case public (the earliest filing if
  several report it).
* **Entry** is the first close of the company's price series strictly after `known_on`, at most 10 calendar days
  later; what a reader of the filing could have done. No figure uses a price, a filing or a link known after the
  entry day, except the ones listed under "Known look-ahead" below.
* **Horizons:** 252 trading days (about 12 months) is the primary horizon; 63 (about 3 months) is secondary.
  21 and 126 are stored for the case list but not reported as findings.

## Measures

* `r` = the company's close at entry + horizon ÷ close at entry − 1 (prices as the user's own file gives them,
  adjusted for splits and dividends where the file is).
* `x` = `r` − SPY's return over the same trading days (SPY: an S&P 500 fund, the market).
* **Matched yardstick cell:** the yardstick is `baseline.any_month`: every company with a checked price series,
  entered on the first trading day of every month since 2015 and measured exactly like a case. A case's cell is
  its entry month × its company-size band at entry. The cell's yardstick value is the median `x` of the baseline
  rows in that cell.
* **Matched excess** `m` = the case's `x` − its cell's yardstick value. This is the primary measure: how the case
  did against ordinary companies of its size in its month, with the market's path removed from both.
* **Size band at entry:** company value = shares outstanding × close at entry. Shares outstanding is the latest
  count (`issuer_shares`, SEC XBRL frames and cover pages) dated at least 30 days and at most 15 months before
  `known_on`. Bands: micro under $300 M, small $300 M to $2 B, mid $2 B to $10 B, large $10 B and over.
  Counts exist from the end of 2018 onward; a case without a count has size band `unknown` and its cell is the
  entry month over all baseline rows.
* **Sector cell (secondary):** entry month × SIC division (`sic_division`, A to J). Cases without a SIC code are
  left out of the sector figure only.

## Figures reported for every group

1. **Primary:** median matched excess `m` at 252 days, with ranges.
2. Share of cases with `m` > 0 (beat their cell), with ranges.
3. Median `x` (vs SPY) at 252 days, median `r` at 252 days.
4. The same median `m` and share at 63 days.
5. Median sector-matched excess at 252 days.
6. Every figure carries its number of cases. Groups with fewer than 30 measured cases get no ranges and are
   marked "too few to read".

Each study also declares one or more **contrasts** (group A minus group B in median `m` at 252 days), reported with
ranges in the same way.

## Uncertainty

* Ranges are bootstrap percentile ranges with **resampling by entry month**: a draw picks calendar months with
  replacement (as many as the study has) and takes every case of the drawn months, so cases that share a market
  month stay together (they are not independent). 2,000 draws; the random generator is seeded from the study id,
  so a run on the same ledger and price file gives the same ranges.
* The yardstick cell values are computed once from all baseline rows and not resampled (hundreds of thousands of
  rows; their own noise is small next to the cases').
* Two ranges per figure: the **95% range**, and the **adjusted range** at 95% for the whole study (Bonferroni:
  each range at 1 − 0.05 ÷ k, where k = the study's groups + contrasts). The report states k and warns that with
  k comparisons about 0.05 × k of the plain 95% ranges exclude zero by chance alone. A finding is only claimed
  when the adjusted range excludes zero.

## Counted, never dropped (survivorship)

For every group the report counts:

* `population`: all cases of the group in the study window;
* `no_series`: the company has no checked price series (no ticker, a ticker the price file lacks, or a series
  that failed `check_series`);
* `no_entry`: no close within 10 days after `known_on`;
* `too_recent`: entry later than one year (365 days) before the price file's last day;
* `ended`: old enough, but the series has no close 252 trading days after entry (delisted, merged, renamed or
  missing from the file); their 63-day results are shown when they exist;
* `measured`: the rest.

The price file holds mostly companies that still trade, so companies that failed or were bought out are missing
more often than others, and the yardstick has the same bias. Results are read as "among companies that are still
in the price file". A delisting source is not decided (ADR 0003; prices are the user's own).

## Known look-ahead

* SIC codes are today's codes (the SEC's submissions files), not the code on the entry day.
* `issuer_price_series.status` is decided from all trades up to the run, so whether a series counts as checked uses
  later data. Under `method@1` and `method@2`, reverse splits after insider trades caused distressed companies to fail
  `check_series` as `mismatch`, biasing results upward; `method@3` fixes this with `price_adjustment` and `ok_adjusted`.
* Event rules that use ledger history (`insider.planned_sale@2`, `insider.plan_terminated@2`) read only filings
  accepted on earlier days (their specs), so their groups are known on `known_on`.
* Registry (Phase 2) links are not used by `method@1`: people are their SEC numbers, which are stated in the
  filings and need no later link.

## Results

`oe study <name>` stores each run in the database (`study_run`, `study_figure`, `study_case`: derived, rebuilt per
run) with the study id and version, the method version, the SHA-256 of the spec file, the ledger date (latest
filing acceptance date) and the price file's last day, and writes `data/studies/<name>/report.md`, `figures.csv`
and `cases.csv`. The case list has receipts and statuses, not prices or returns. Nothing priced is committed or
published (ADR 0003).
