# The Strategy Lab (personal use)

The lab turns the filings in your ledger into **rules you write down and test**, then keeps a list of the stocks those rules picked today, each with its evidence and what is against it. It is for you alone: it never feeds alerts, the digest, the browser extension or the events list, and its prices, results and paper book stay in your own database and `data/`. Method: `lab/method.v1.md`; decision: [ADR 0018](../adr/0018-personal-recommendations-lab.md).

It is a reading of past filings against a price file. It does not know your finances, taxes or other holdings, and most rules show **no** edge. The four seed strategies, written down with their expected result before they were run, all landed there (below).

## What you need

- The database loaded and current (`scripts/update.ps1`), and a price file imported with `oe prices-import` (see [daily use](daily-use.md)). Stooq's prices hold only companies that still trade, so every backtest is flattered; the lab shows what would happen if the missing ones had gone to zero (-100%), lost 30% (the headline) or nothing.
- `oe lab signals` once, and again after new filings. It rebuilds the table of events a rule can pick (about ten minutes). Add `--congress` to include members of Congress' trades (off by default).

## The steps

```powershell
oe lab check lab/strategies/cluster-buys-all.json   # validate; prints the strategy's hash
oe lab backtest cluster-buys-all                     # the development years, 2016 to 2024-12-13
oe lab report cluster-buys-all                       # data/lab/<name>/report.md and positions.csv
oe lab trials                                        # every strategy tried, holdout looks, tiers
oe lab backtest <name> --holdout --yes-spend-look    # the ONE look at the held-back years
oe lab freeze <name>                                 # promote to paper trading
oe lab paper --all                                   # write down today's picks before their prices exist
oe lab mark                                          # mark the paper book against prices
oe lab recommend                                     # data/lab/recommendations.md
```

The web app's `#/lab` page shows **today's picks of every backtested strategy** (frozen or not) as cards: ticker, the last six months of closes with the days since the filing shaded, the change since the first close after it, what testing says about the rule that picked it, the filing, and what is against it. Below that, a chart of each strategy's range against random same-size portfolios; a strategy's own page draws the growth of $1 against the S&P 500 and the band of random portfolios. `oe lab recommend --tested` writes the same list to `data/lab/recommendations.md`; without `--tested` it lists frozen strategies only.

Today's picks come from the lab's signal table, so rebuild it after new filings: `scripts/update.ps1` runs `oe lab signals --if-tested` (about ten minutes) once any strategy has been backtested.

## Rules that keep it honest

- A strategy is JSON in a fixed grammar (a closed set of fields per kind of filing); its hash is its identity, so changing anything makes a **new strategy and a new trial**.
- A trade enters at the first close **after** the day the filing became public, never earlier, and pays half the round-trip cost per side by company size.
- Every strategy is compared with **random companies of the same size in the same months** (the placebo) and with the S&P 500. A range that includes zero is not an edge.
- The held-back years (from 2024-12-14) get **one look per strategy**. Every look is counted, and after 20 the lab warns that a pass means little.
- Deflated Sharpe counts how many strategies you have tried; each new one raises the bar.
- A frozen strategy logs its picks in a hash-chained paper book on the day they become known. A pick logged after its entry price existed is shown but never counted.
- Over 40% of a strategy's signals without a usable price blocks tier T2.

## Tiers

| Tier | Meaning |
|---|---|
| T0 | Written down, not tested. |
| T1 | Tested on the development years only. Many ideas look good there by luck. |
| T2 | Passed its one look at the held-back years, against the placebo. |
| T3 | Passed twelve months of paper trading. |
| retired | Failed a test or retired by you. |

The list ranks by tier, then by the low end of the range against the placebo, then by how many strategies agree. Serious flags (an 8-K about bankruptcy or delisting, a Form 15 or 25) put a company last.

## What the seed strategies found (2026-12-14)

Development years 2016 to 2024-12-13, S&P 500 +15.0% a year, headline scenario (-30% for missing companies):

| Strategy | Per year | Range against the placebo | Trades |
|---|---|---|---|
| `cluster-buys-all` | +0.5% | -5.8% to +14.4% | 340 |
| `ceo-cfo-first-buy` | +8.6% | -3.7% to +9.6% | 160 |
| `control-all-insider-sales` | +5.4% | -7.2% to +1.4% | 340 |
| `activist-13d-new` | not run | needs 13D data from 2024-12-23, after the development years | 0 |

None clears its placebo, all lag the index, and cluster buys fall to about -21% a year if the missing companies went to zero. `activist-13d-new` can only be judged on the held-back years or forward. Its refused first attempt left one empty trial in the record (trials are append-only); it counts against every later strategy, which only makes the bar higher.
