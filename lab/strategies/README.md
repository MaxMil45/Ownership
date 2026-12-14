# Seed strategies

Written and committed before their first backtest (2026-12-14), each with the result expected in advance. They are
examples and sanity checks, not recommendations; none of them is expected to work.

| Strategy | Expected before running |
|---|---|
| `cluster-buys-all` | No edge over its placebo after costs. History's 12-month median for cluster buys is -6.1% against SPY, and no study found a robust difference. |
| `ceo-cfo-first-buy` | No edge. `insider.buy_by_role@4` found nothing robust for CEO or CFO buys. The size filter and the one-year gap make the sample small (a few hundred trades), so the range will be wide. |
| `activist-13d-new` | No edge, and likely below SPY: History's 12-month median for new 13D filings is -25% against SPY (survivors only). About 2,000 events, fewer once priced. |
| `control-all-insider-sales` | About zero against its placebo. It buys the stock of companies whose insiders just sold, at most ten new positions a month; a result far from zero here would point to a problem in the engine or the placebo, not to a discovery. |

If all four land inside their placebo's range, that is the expected outcome and is reported plainly. They are not tuned.
