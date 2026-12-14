# ADR 0018: Personal recommendations lab (Strategy Lab)

**Status:** accepted · **Date:** 2026-12-14

## Context

The maintainer asked for a playground that recommends stocks "with all the evidence we have gathered", for personal use only. Until now the project said no: `docs/plans/next-work.md` ("Not doing: buy/sell recommendations"), ADR 0016 §6-7 (no buy labels, no lists ranked across companies) and the first rule of `docs/plans/research-program.md`.

What the project's own evidence says (2026-11-25 price file, History page, ADR 0015 studies):

1. No pre-registered study found a robust difference once results are resampled by company. Twelve-month medians against SPY: insider buys -9.3% (39% beat it), cluster buys -6.1%, new 13D -25%, official buys -3.5%; an ordinary month of an ordinary stock is -8.2%.
2. Medians are not portfolios. A portfolio earns the mean, so a portfolio backtest can differ from the studies. This is the new question the lab can answer.
3. The Stooq file lists survivors only. Delisted companies usually have no series, so their signals vanish from any backtest and inflate every result, most for small companies.
4. A playground is an overfitting machine. Every try must be counted and charged for.
5. No period is untouched: the studies saw 2016-2025. Only forward paper trading of a frozen strategy is a clean test.
6. The tool does not know the user's finances, taxes, holdings or horizon.

## Decision

1. **Recommendations are allowed for personal local use.** This supersedes, for the lab only: the "Not doing" line in `docs/plans/next-work.md`, ADR 0016 §6-7 and rule 1 of `docs/plans/research-program.md`. ADR 0016 still governs the frozen filing models, which the lab does not touch.
2. **Scope.** `oe serve` on 127.0.0.1 and the CLI only. Never in alerts, webhooks, the email digest, the browser extension, `event_feed`, the docs site, or anything published or committed. Prices, backtest results, recommendations and the paper book stay in the database and `data/lab/` (ADR 0003). No Colab, no network use.
3. **Wording.** The view is called "Recommendations". Every row carries its evidence tier, the evidence for and against, and the line "Based on past filings and your price file. It does not know your finances, taxes or other holdings." "Evidence-backed" appears only at tier T3 (12+ months of forward paper trading). Never price targets, dollar position sizes, broker links or buy buttons.
4. **Method.** `lab/method.v1.md`, committed before any code. Changing it is `lab/method.v2.md`; runs keep their version.
5. **Congress trades** (5 U.S.C. 13107) may be a signal locally, off by default, marked "Congress data, personal use only".
6. **Prices older than 10 days:** recommendations are shown greyed with "prices are N days old"; paper marks are not computed.
7. **Default costs:** round trip 0.4% large, 1.0% mid, 2.5% small/micro; minimum price $2; minimum 20-day median dollar volume $250k. Editable per strategy; every result shows the cost used.
8. **Never:** rank by backtest point estimate, hide a failed strategy, drop "against" evidence, spend a holdout look from the web, open a model lockbox, set `OE_OFFICIALS_ACK`.

## Consequences

- New crate `oe-lab` (std-only), migration `0042_lab`, `oe_store::lab`, `oe lab ...`, `/v1/lab/*`, web `#/lab`.
- Expected result, written before building: most strategies will not beat SPY after costs and the survivorship penalty, and their ranges will span zero. The lab says so.
- Details: `docs/plans/strategy-lab.md`.
