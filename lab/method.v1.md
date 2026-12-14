# Strategy Lab method v1 (`lab_method@1`)

**Written:** 2026-12-14, committed before any lab code or run. ADR 0018. A change is `method.v2.md`; runs store the method version.

## 1. Strategy grammar (v1)

A strategy is a JSON document: `grammar` (1), `name`, `signal.family`, `filters[]` (`field`, `op` in `==,!=,>=,<=,>,<,in,not_in`, `value`), optional `combine` (`within_days`, `require_families`, `min_count`), `rank` (`by`, `order`), `portfolio` (`max_positions`, `weight` = `equal`, `hold_trading_days`, `max_new_per_month`, `one_position_per_issuer`), `universe` (`min_price`, `min_dollar_volume_20d`, `exclude_sic_divisions`), `costs` (`model` = `size_band_default` or explicit round trips per band).

* Fields are a closed set per family; an unknown field, operator or family is an error, never ignored.
* No expressions, no code, no price-pattern signals (momentum, RSI). Exit = fixed hold, plus forced exit on delisting. No stop-losses, no shorting, no leverage.
* The strategy is canonicalised (keys sorted, filters sorted, defaults filled in) and hashed with SHA-256. Same hash = same strategy. The `name` is not part of the hash.
* Signal families: `insider.buy`, `insider.sale`, `insider.cluster_buy`, `insider.planned_sale`, `insider.plan_terminated`, `activist.new_13d`, `activist.passive_to_active`, `activist.proxy_contest`, `fund.new_position`, and, off by default, `official.buy`, `official.sale`.
* Attributes are as filed and known on `known_on` (US Eastern acceptance date): role group, dollar value, buyer count in the window, first-vs-routine, 13D intent, manager, size band, SIC division.

## 2. Backtest

* **Entry:** close of the first trading day strictly after `known_on` (the same rule as `build_outcomes`). Never the trade date.
* **Exit:** close `hold_trading_days` trading days later in the issuer's own series.
* **Series:** only `issuer_price_series.status = 'ok'`. `mismatch`, `unchecked` and no-ticker issuers are excluded and counted per year.
* **Survivorship**, all reported:
  1. The series ends before the planned exit and `delisting` has a record for the issuer before that exit: exit at the last close, then apply the scenario to the rest of the hold.
  2. The issuer has no series but a `delisting` record within the hold: included with the scenario's whole-hold return.
  3. No series and no delisting record: excluded and counted as "unpriceable".
  Scenarios -100%, -30%, 0%. The headline uses -30%. A strategy whose edge disappears under -100% is flagged "fragile to delistings".
* **Portfolio:** daily simulation, equal weight at entry among open positions, cash earns 0, slots limited by `max_positions` (signals without a slot are skipped and counted), `max_new_per_month` enforced, no leverage, no shorting. Costs are charged on entry and on exit by size band at entry (default round trip 0.4% large, 1.0% mid, 2.5% small and micro).
* **Universe:** minimum close $2 and minimum 20-day median dollar volume $250,000 on the entry day (a series with no volume is excluded and counted).
* **Benchmarks, same days:** (a) SPY buy and hold; (b) **placebo**: same entry days, same position count, same hold, issuers drawn at random from the same size band and month among `ok` series, 200 draws seeded by the strategy hash; (c) the `baseline.any_month` yardstick.
* **Metrics:** annualised return, excess vs SPY and vs placebo median, volatility, Sharpe, maximum drawdown, hit rate, average positions held, turnover, months with no position, top-1 and top-5 issuer share of profit, per-year table.
* **Uncertainty:** moving-block bootstrap over months (block 6, 2,000 draws, seeded by the strategy hash) for excess vs SPY and vs placebo; Deflated Sharpe Ratio (Bailey and Lopez de Prado 2014) from the trial count, the variance of Sharpe across the user's trials, skew and kurtosis, shown beside the plain Sharpe.
* **Windows:** development 2016-01-01 to the day before the holdout; holdout = the last 24 months in which a full hold can complete. Signals before 2016 are not used. The holdout is hidden from backtests by default and each strategy gets one look; every look is recorded and counted for all strategies.
* **Point in time:** attributes, size bands, share counts, roles, registry links and delisting records must be known on or before `known_on` (a delisting record before the day it is applied).

## 3. Trials

A trial is a distinct strategy hash that has been backtested on the development window. The count (overall) feeds the deflated Sharpe. The lab shows it everywhere a result is shown. Runs are append-only, including abandoned ones.

## 4. Evidence tiers

| Tier | Earned by | Wording |
|---|---|---|
| T0 | written, not backtested | "Untested idea" |
| T1 | development window run | "Backtest only; N strategies tried so far" + deflated Sharpe |
| T2 | one holdout look; excess vs placebo > 0 with the bootstrap range above zero under -30%; deflated Sharpe probability >= 0.95 | "Passed one held-out period (not untouched: earlier studies saw these years)" |
| T3 | frozen, >= 12 months of forward paper trading, >= 30 closed positions, forward excess vs placebo > 0 with the range above zero | "Evidence-backed: forward record since <freeze date>" |
| Retired | failed T2 or T3, or retired by the user | greyed, never deleted |

A failed holdout look cannot be retried by tweaking the same strategy. After 20 holdout looks in total the lab warns that T2 means little. If more than 40% of a family's signals are unpriceable, that family cannot reach T2.

## 5. Freezing and paper trading

Freezing writes `lab/frozen/<name>.freeze` (strategy hash, method version, freeze time; no prices) and a row in `lab_frozen`. A frozen strategy's candidates are logged each day in an append-only, hash-chained `lab_paper` table on the day they become known, before the entry price exists. Marks are derived from prices and are not computed when prices are older than 10 days.

## 6. Recommendations

One list across companies built from the current candidates of **frozen** strategies at T1 or better. Draft strategies never feed it. Each row shows why (each selecting strategy, tier, excess vs placebo and its range under -30%, deflated Sharpe probability, forward record, receipts), what the gathered evidence says about the signal family (latest matching study row and History figures, shown even when they disagree), evidence against (last 180 days: insider sales and Form 144 notices, plan terminations, 8-K Item 3.01 or 1.03 ever, 13D/G exits under 5%, 13F holders that sold out last quarter, price series problems, small size band, unpriceable share above 20%) and data caveats (prices date, survivors only, holdout looks, trial count).

**Ranking:** best tier (T3 > T2 > T1), then the **lower end** of the bootstrap range of excess vs placebo (never the point estimate), then the number of independent frozen strategies selecting it, then fewer "against" flags; ties by newest signal. At most 25 rows. Rows with an Item 1.03 or 3.01 flag are listed last under "Selected, but with a serious warning". If no frozen strategy has reached T2, the heading says: "None of these strategies has passed a held-out test yet. These are backtest-only ideas."

## 7. Stop rules

* The placebo sanity check (random picks must show about zero excess vs placebo, median under 0.5% per year on 1,000 synthetic issuers) must pass before anything else is built on the engine.
* If the seed strategies show no edge, that is reported plainly and they are not tuned.

## 8. Clarifications made while building (2026-12-14, before any real backtest)

* **Holdout start is fixed.** The holdout begins on 2024-12-14 (the last 24 months of the price file on the day the lab was made) and runs to the end of the price file as it grows. Refreshing prices never moves the start. The development window is 2016-01-01 to 2024-12-13, and no development trade may exit after 2024-12-13: trades still open then are left out as "too recent", so development never reads a holdout price.
* **Sharpe variance across trials.** The deflated Sharpe uses the larger of the sample variance of the monthly Sharpe ratios of the earlier distinct strategies and `1 / months` (the variance of a Sharpe estimate under no skill). With fewer than two earlier strategies only the floor applies, so a handful of tries cannot lower the bar.
* **Delisting evidence is conservative.** The `delisting` table includes 8-K Item 3.01 (a listing-rule notice, after which many companies keep trading). A signal whose company has no price series and a 3.01, 1.03, Form 15 or Form 25 filing inside the hold is charged the scenario return; a company with a complete series is never charged. Mismatched, unchecked and no-ticker companies are all "no series".
* **Placebo.** Real trades that carry a delisting scenario are kept as they are in every placebo draw; only normally priced trades are replaced by random same-month, same-band companies with an accepted series (30 tries each; a trade that finds none is dropped and counted). The size band is the one the studies use at the first close after the filing (micro counts as small).
* **Candidates and paper trading.** A strategy's current picks are its signals known in the last 10 calendar days that pass its rules, best rank first, one per company, at most `max_positions`. A paper pick is forward evidence only if it was logged on or before the day of its entry close; later-logged picks are shown and never counted. Forward evidence is the engine run from the freeze day on those picks.
* **Engine check.** The engine's placebo sanity test uses 16 synthetic markets of 300 companies (not one of 1,000), median excess against the placebo under 0.5% a year; a planted +15% edge is detected. The deflated Sharpe was checked against its formula and the normal distribution against known values, not against the paper's worked example (not available offline).
