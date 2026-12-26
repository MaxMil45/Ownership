# Plan: Strategy Lab (a stock-picking playground that is honest about evidence)

**Status:** approved by the maintainer 2026-12-14 (decisions D1-D5 in section 1 are DECIDED), NOT started.
Written for an implementing agent (Sonnet). Read all of it before writing code. Steps marked **(maintainer)**
are the user's; do not do them yourself.

**The maintainer's decision, in their words (2026-12-14):** "put it as some recommendations with all the
evidence we have gathered. This is only for my personal use." So the lab DOES show recommendations, ranked
across companies, on the maintainer's own computer, and every recommendation carries all the evidence for and
against it. Sections 0 and 10 stay: they are the honesty rules the recommendations must obey.

## 0. Read this first: the critical part

The user asked for "a playground where it can recommend stocks to buy based on evidence and patterns". Before
building, everyone involved should hold these facts, which come from this repository's own results:

1. **The project's evidence so far says these patterns do not beat the market.** Eight pre-registered studies
   (`studies/`, ADR 0015, `method@2..@4`) found no difference that survives company-level resampling. The
   History page's 12-month medians vs SPY: insider buys -9.3% (39% beat), cluster buys -6.1%, new 13D -25%,
   official buys -3.5%; an ordinary month of an ordinary stock is -8.2%. A "recommender" built on these signals
   today would recommend things the project's own data says have no shown edge.
2. **Medians are not portfolios.** The studies report medians; the median stock lags SPY because returns are
   skewed. A portfolio earns the *mean*. So a portfolio backtest may look different (better or worse) from the
   studies. That is the one genuinely new question this lab can answer, and the reason it is worth building.
3. **The price file is survivors-only.** Stooq leaves out delisted companies. A company that later went bust
   usually has *no series at all*, so its signals silently vanish from any backtest. This inflates every
   result, most for small companies, which is exactly where insider buying is concentrated.
4. **A playground is an overfitting machine.** Trying 200 filter combinations and keeping the best one finds
   noise. With ~11 years of monthly data (~130 months) the power is low; a "great" backtest is expected by
   chance after a few dozen tries. The lab must count every try and charge for it.
5. **No period is untouched.** The studies already looked at 2016-2025 outcomes, so a "holdout" inside that
   range is not virgin for the studied patterns. **The only clean test is forward paper trading** of a frozen
   strategy, logged before the outcome exists. That takes 12+ months of waiting. There is no shortcut.
6. **It reverses recorded decisions.** `docs/plans/next-work.md` ("Not doing: buy/sell recommendations"),
   ADR 0016 §6-7 (no buy labels, no lists ranked across companies) and `docs/plans/research-program.md` all say
   no. The user is the maintainer and may change that, but it must be done in writing (ADR 0018, step 1),
   not by an agent quietly building around it.
7. **The tool does not know the user.** No taxes, account size, risk tolerance, other holdings, or time
   horizon. It can say "strategy S currently selects these companies, and here is S's honest record". It
   cannot say "you should buy this".

**What the lab therefore is:** a local workbench where the user writes rule-based strategies on top of the
filing signals, backtests them as real portfolios with costs and survivorship penalties, sees how many tries
they have spent, freezes the ones they believe in, and paper-trades them forward with a tamper-evident log.
It shows each strategy's *current picks* ("candidates") next to that strategy's evidence tier, and one
Recommendations list (section 6b) across companies, where every row carries the evidence for and against it.
The label "Evidence-backed" is only earned by forward results (section 6).

**Expected outcome, written before building:** most strategies will not beat SPY after costs and the
survivorship penalty, and their ranges will span zero. The lab is still valuable if it says so clearly.

## 1. Decisions (DECIDED 2026-12-14; record them in ADR 0018)

D1 was answered by the maintainer directly; D2-D5 take the plan's recommended defaults, which the maintainer
accepted by asking for the plan to be handed over. Any of them can be changed later by editing ADR 0018.

| # | Question | Decision |
|---|---|---|
| D1 | Supersede the "no recommendations" decisions? | **Yes, for personal local use.** ADR 0018 supersedes, for the lab only: `docs/plans/next-work.md` "Not doing: buy/sell recommendations", ADR 0016 §6-7 (no buy labels, no cross-company ranked lists) and the first rule of `docs/plans/research-program.md`. Scope: `oe serve` on 127.0.0.1 and the CLI only; never in alerts, webhooks, email digest, the browser extension, `event_feed`, the docs site, or anything published or committed (ADR 0003). ADR 0016 still governs the frozen filing models, which are untouched. |
| D2 | What may the UI call a pick? | **"Recommendation"** on the Recommendations view (section 6b), always with its evidence tier badge, the evidence for and against, and the line "Based on past filings and your price file. It does not know your finances, taxes or other holdings." The words "Evidence-backed" only at tier T3. Never price targets or dollar position sizes. |
| D3 | Congress trades (5 U.S.C. 13107) as a signal? | Allowed locally, personal and non-commercial, **off by default**, marked "Congress data, personal use only" wherever used. |
| D4 | Price freshness | The user refreshes the Stooq file. Recommendations and paper marks are shown greyed with "prices are N days old" when older than 10 days; marks are not computed then. |
| D5 | Default costs and liquidity | Round trip 0.4% large, 1.0% mid, 2.5% small/micro (size bands as in `method@3`); min price $2; min 20-day median dollar volume $250k. Editable per strategy; every result shows the cost used. |

ADR 0018 also updates `docs/plans/next-work.md` ("Not doing" line now points to ADR 0018) and
`docs/plans/research-program.md` (same), in the branch's first commit.

## 2. Workflow rules for the implementing agent

- Work only in this repository. One topic = one branch: `feat/strategy-lab`. No pull requests (user decision
  2026-12-09); merge the branch into `main` locally when the topic is complete and checks are green, then delete
  it. Commits carry no AI co-author or attribution line.
- **First commit of the branch:** this plan + ADR 0018 (with the maintainer's answers to D1-D5) +
  `lab/method.v1.md` (section 5's rules, frozen). Code only after that commit. Changing the method later = 
  `lab/method.v2.md`, old runs keep their version.
- Keep `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, the build
  without `net`, the PostgreSQL tests (`cargo test -p oe-store --test postgres -- --ignored --test-threads=1`),
  and `web` (`npm run build`, `npx vitest run`) green after each task.
- Prices, backtest results, candidate lists and the paper book stay in the database and `data/lab/`; never
  committed, never sent anywhere (ADR 0003). No Colab.
- Never set `OE_OFFICIALS_ACK`. Never open a model lockbox. Do not touch `forward_prediction` or frozen models.
- Reuse before writing: `oe_store::prices` (series, `issuer_price_series` status, entry-day logic in
  `build_outcomes`), `oe_store::study` (case builders, `Yardstick`, size bands, month-block bootstrap,
  survivorship scenarios of `method@4`), `oe_store::forward` (hash-chained append-only log pattern),
  `delisting` table, `event_feed`, `oe_core` dates (`us_eastern_date`), `oe-cli/src/args.rs`, web `ui.tsx`,
  `TradeChart.tsx`, chart conventions of `ResearchCharts.tsx`.
- Do not start the next task in section 8 without finishing the acceptance checks of the current one. Report
  measured numbers, not expectations.

## 3. Concepts

- **Signal**: one row per (issuer, known_on, family) with attributes, built only from rows known on
  `known_on` (Eastern acceptance date). Families: `insider.buy`, `insider.sale`, `insider.cluster_buy`,
  `insider.planned_sale`, `insider.plan_terminated`, `activist.new_13d`, `activist.passive_to_active`,
  `activist.proxy_contest`, `fund.new_position`, `official.buy`/`official.sale` (D3, off by default).
  Attributes (as filed then): role group, dollar value, buyers in window, first-vs-routine, 13D intent,
  manager, size band (price x shares outstanding *as of* known_on), sector (SIC division).
- **Strategy**: a JSON document in a fixed grammar (section 4), canonicalised and SHA-256 hashed. Same hash =
  same strategy. Name + version for humans.
- **Backtest run**: strategy hash x method version x price import x date range -> metrics. Every run is logged
  (append-only), including failed and abandoned ones.
- **Trial count**: number of distinct strategy hashes the user has backtested on the development window,
  overall and per "family" of edits. Feeds the deflated statistics.
- **Holdout**: the last 24 months of the price file that a full 12-month hold can complete in. Hidden from
  backtests by default; each strategy may look once, and every look is counted globally.
- **Frozen strategy**: a strategy promoted to paper trading; its hash, method version and freeze time are
  written to `lab/frozen/<name>.freeze` (committed: it holds no prices) and to the database.
- **Paper book**: per frozen strategy, an append-only, hash-chained log of candidate picks recorded on the
  day they become known, *before* the entry price exists, then marked to market as prices arrive.
- **Candidates**: today's output of any strategy (draft or frozen), always shown with that strategy's tier.

## 4. Strategy grammar (v1, deliberately small)

```json
{
  "grammar": 1,
  "name": "ceo-cfo-buys-small",
  "signal": { "family": "insider.buy" },
  "filters": [
    { "field": "role_group", "op": "in", "value": ["ceo", "cfo"] },
    { "field": "value_usd", "op": ">=", "value": 100000 },
    { "field": "size_band", "op": "in", "value": ["small", "mid"] },
    { "field": "first_buy_in_days", "op": ">=", "value": 365 }
  ],
  "combine": { "within_days": 30, "require_families": ["insider.buy"], "min_count": 2 },
  "rank": { "by": "value_usd", "order": "desc" },
  "portfolio": { "max_positions": 20, "weight": "equal", "hold_trading_days": 126,
                 "max_new_per_month": 10, "one_position_per_issuer": true },
  "universe": { "min_price": 2, "min_dollar_volume_20d": 250000, "exclude_sic_divisions": [] },
  "costs": { "model": "size_band_default" }
}
```

Rules: a closed set of fields per family (validated; unknown field = error, never ignored); no arbitrary
expressions, no code; no price-pattern signals (momentum, RSI...) in v1, because the point is the filings.
Exits in v1: fixed hold only, plus forced exit on delisting. No stop-losses (they add free parameters).

## 5. Backtest method (`lab/method.v1.md`, frozen in the first commit)

- **Entry**: close of the first trading day *after* `known_on` (same as `build_outcomes`). Never the trade date.
- **Exit**: close `hold_trading_days` later in the issuer's own series.
- **Series**: only `issuer_price_series.status = 'ok'`; `mismatch`/`unchecked`/no ticker are excluded and
  **counted per year** in the report.
- **Survivorship**, three parts, all reported:
  1. Series ends before exit and `delisting` has a record (8-K 1.03/3.01, Form 15/25) for the issuer before
     the planned exit: exit at the last close, then apply the delisting scenario.
  2. Signal's issuer has **no series** but has a delisting record within the hold: include the position at an
     assumed whole-hold return of the scenario.
  3. Signal's issuer has no series and no delisting record: excluded, counted as "unpriceable".
  Scenarios -100% / -30% / 0%; the **headline uses -30%**, the table shows all three. A strategy whose
  advantage disappears under -100% is flagged "fragile to delistings".
- **Portfolio simulation**: daily, equal weight among open positions at entry, cash earns 0, slots limited by
  `max_positions` (signals that find no slot are skipped and counted), no leverage, no shorting in v1.
  Costs charged on entry and exit by size band at entry.
- **Benchmarks** (all over the same days): (a) SPY buy and hold; (b) **placebo**: same entry dates, same
  number of positions, same hold, issuers drawn at random from the same size band and month among `ok`
  series (200 draws, seeded by the strategy hash); (c) `baseline.any_month` yardstick cells.
  The placebo is the main comparison: it answers "did the filing matter, or just the size/timing?".
- **Metrics**: annualised return, excess vs SPY and vs placebo median, volatility, Sharpe, max drawdown,
  hit rate, average positions held, turnover, months with no position, top-1 and top-5 issuer share of
  P&L (concentration), per-year table.
- **Uncertainty**: moving-block bootstrap over months (block 6 months, 2,000 draws, seeded) for excess vs
  SPY and vs placebo. **Deflated Sharpe Ratio** (Bailey & Lopez de Prado 2014) using the trial count, the
  variance of Sharpe across the user's trials, skew and kurtosis. Shown next to the plain Sharpe, always.
- **Windows**: development = 2016-01-01 to (holdout start - 1); holdout = last 24 months with a complete hold.
  Signals before 2016 are not used (thin price/role history).
- **Point in time**: every attribute, size band, share count, role, registry link and delisting record must
  be known on or before `known_on` (delisting: before the day it is applied). A DB test proves it (task 3).

## 6. Evidence tiers (what the UI may say)

| Tier | Earned by | UI wording |
|---|---|---|
| T0 Draft | written, not backtested | "Untested idea" |
| T1 Backtested | development window run | "Backtest only; N strategies tried so far" + deflated Sharpe |
| T2 Held out | one holdout look; excess vs placebo > 0 with the bootstrap range above zero under the -30% scenario, deflated Sharpe probability >= 0.95 | "Passed one held-out period (not untouched: earlier studies saw these years)" |
| T3 Evidence-backed | frozen, >= 12 months of forward paper trading, >= 30 closed positions, forward excess vs placebo > 0 with range above zero | "Evidence-backed: forward record since <freeze date>" |
| Retired | failed T2/T3 or the user retires it | kept, shown greyed, never deleted |

A failed holdout look cannot be retried by tweaking the same strategy: the look is recorded and the trial
counter grows. Holdout looks across all strategies are shown on the lab home ("the holdout has been looked at
17 times; treat it as worn"). After 20 looks the lab shows a warning that T2 means little.

## 6b. Recommendations (the view the maintainer asked for)

One list across companies, built from the current candidates of every strategy that is **frozen** (T1 or
better at freeze time). Draft strategies never feed it. Each row is one company:

- **Why it is recommended:** every frozen strategy that selects it today, each with tier, backtest excess vs
  placebo and its bootstrap range (-30% scenario), deflated Sharpe probability, forward record so far (closed
  positions, excess vs SPY and placebo), and the receipts (filing links) of the signals that triggered it.
- **What the gathered evidence says about this kind of signal:** the matching study row(s) from
  `data/studies/` (latest version: median matched excess, range, "no finding"), and the History page
  figures for its family. Shown even, especially, when they disagree with the strategy.
- **Evidence against (checked point in time, last 180 days unless stated):** insider sales and Form 144
  planned sales at the company (count, dollars, first vs routine), 10b5-1 plan terminations, 8-K Item 3.01
  (delisting notice) or 1.03 (bankruptcy) ever, 13D/G exits under 5%, large 13F holders that sold out last
  quarter, price series `mismatch`/short history, company in the size band where survivorship bias is worst,
  and "unpriceable share" of its family above 20%. Each flag links to its receipt.
- **Data caveats:** prices as of date, survivors-only warning, holdout looks used, trial count.

**Ranking rule** (fixed in `lab/method.v1.md`): by best tier (T3 > T2 > T1), then by the **lower end** of the
bootstrap range of excess vs placebo (never the point estimate: the point estimate rewards overfitting), then
by the number of independent frozen strategies selecting it, then by fewer "against" flags. Ties: newest
signal first. Show at most 25 rows; rows with a red flag (Item 1.03/3.01) are listed last under "Selected,
but with a serious warning", never removed silently.

If no frozen strategy reaches T2, the view's heading says so in plain words: "None of these strategies has
passed a held-out test yet. These are backtest-only ideas." The list is still shown, as the maintainer asked.

## 7. Data additions

- **Volume**: Stooq rows carry `<VOL>`. Add nullable `volume` to `price_daily` (derived table, migration
  `0042_lab`), read it in `oe_prices::parse_series` and the importer; re-run `oe prices-import`. Needed for
  the liquidity filter; if a series has no volume, the filter excludes it (counted).
- **Signals table**: derived `lab_signal` (issuer_cik, known_on, family, ref, attributes JSONB, receipt
  accession), rebuilt by `oe lab signals` from the ledger and `event_feed`. Rebuildable, truncated + COPY.
- **Lab tables** (append-only where marked): `lab_strategy` (hash PK, json, name, created_at),
  `lab_run` (append-only: run id, strategy hash, method version, price import id, window, metrics JSON,
  trial number, is_holdout), `lab_frozen` (append-only), `lab_paper` (append-only, hash chain:
  prev_hash, row_hash, strategy hash, logged_at, issuer_cik, known_on, planned entry day, receipt;
  marks are a separate derived table `lab_paper_mark` rebuilt from prices).

## 8. Tasks in order (each with acceptance checks)

**Task 0:** D1-D5 are decided (section 1). Create branch `feat/strategy-lab` from `main`. Write
`docs/adr/0018-personal-recommendations-lab.md` (status accepted, date 2026-12-14; context = section 0, decision
= section 1 table + scope, consequences = sections 6, 6b and 10), update the "Not doing" line of
`docs/plans/next-work.md` and rule 1 of `docs/plans/research-program.md` to point at ADR 0018 for the lab,
and write `lab/method.v1.md` (sections 4, 5, 6 and the 6b ranking rule, verbatim in substance). First commit =
this plan + ADR 0018 + those two edits + `lab/method.v1.md`. No code in it.

**Task 1: pure engine, crate `oe-lab` (std-only, ADR 0001).**
Types: `Strategy` (parse + validate + canonical JSON + hash via `oe_core` SHA-256), `SignalRow`,
`PriceSeries` view, `simulate(strategy, signals, prices, delistings, window, scenario) -> Backtest`,
`placebo`, `block_bootstrap`, `deflated_sharpe`, `metrics`.
Acceptance (unit tests with invented prices only):
- hand-computed 3-position example: returns, costs, slot skipping, equal weight exact to 1e-12;
- entry is the first close strictly after `known_on` (weekend and holiday cases);
- delisting scenarios -100/-30/0 give the hand-computed numbers; no-series + delisting included;
  no-series without delisting excluded and counted;
- canonical hash identical for reordered keys / filters, different for any value change;
- unknown filter field -> error; empty signals -> valid empty result, not a panic;
- deflated Sharpe matches the paper's worked example within 1e-6;
- placebo of a strategy that picks random issuers is centred on zero excess (simulation, 1,000 synthetic
  issuers, |median| < 0.5% per year).

**Task 2: migration `0042_lab` + `oe_store::lab`.**
`build_signals` (truncate + COPY), `load_lab_inputs(window)` (signals, ok series, delistings, size bands,
volume), `record_run`, `trial_count`, `holdout_looks`, `freeze`, `append_paper` (hash chain, reuse the
`forward.rs` pattern), `mark_paper`.
Acceptance: migration applies on a copy of the dev DB and on `ownership_test`; `lab_run`, `lab_frozen`,
`lab_paper` reject UPDATE/DELETE (trigger, as other append-only tables do); `build_signals` row counts per
family printed and compared with `event_feed`/`outcome` counts (explain any gap > 1%).

**Task 3: point-in-time and integrity DB tests** (`crates/oe-store/tests/postgres.rs`, ignored like the rest):
- `lab_backtest_unchanged_by_later_filings`: run a backtest, insert an amendment, a later registry link, a
  later share count, a later delisting and a later role change, all accepted after the window; rerun: identical
  metrics.
- `lab_paper_chain_detects_tampering`: altering a row breaks verification.
- `lab_holdout_look_is_counted_once_per_strategy_and_refused_twice`.

**Task 4: CLI `oe lab ...`** (`oe-cli/src/lab.rs`, `db` feature):
`signals` | `new <file.json>` | `check <file>` | `backtest <name|file> [--holdout] [--scenario -30]` |
`trials` | `freeze <name>` | `paper [--all]` (log today's candidates of frozen strategies) |
`mark` | `candidates <name> [--as-of DAY]` | `report <name>` -> `data/lab/<name>/report.md + positions.csv`.
`--holdout` asks for confirmation text `I understand this spends a look` (flag `--yes-spend-look` for scripts).
`update.ps1`: after `outcomes-build`, run `oe lab signals` and `oe lab paper --all`; `lab mark` only when
prices are fresh (D4).
Acceptance: run on the real DB with three seed strategies (below), record runtime (target: one backtest
< 20 s on the full history) and the numbers in the branch's CHANGELOG entry.

**Task 5: seed strategies** (`lab/strategies/*.json`, committed: no prices in them). Written and committed
*before* their first backtest, with the expected result stated in one line each:
1. `cluster-buys-all`: `insider.cluster_buy`, hold 126, 20 positions.
2. `ceo-cfo-first-buy`: role ceo/cfo, first purchase in 365 days, >= $100k, hold 252.
3. `activist-13d-new`: `activist.new_13d`, hold 252.
Plus `placebo-only` (random picks) as a sanity check that must show ~0 excess vs placebo.

**Task 6: API** (`oe serve`): `GET /v1/lab/strategies`, `/v1/lab/run?hash=`, `/v1/lab/candidates?name=`,
`/v1/lab/paper?name=`, `/v1/lab/trials`, `/v1/lab/recommendations` (section 6b; built by
`oe_store::lab::recommendations(as_of)`, cached 10 min, also as CLI `oe lab recommend [--as-of DAY]`, which
writes `data/lab/recommendations.md`). DB test: `lab_recommendations_unchanged_by_later_filings` (as Task 3). `POST /v1/lab/backtest` (body = strategy JSON <= 16 KB, validated,
development window only; holdout and freeze are CLI-only, so a web click can never spend a look). Same
auth/origin rules as the other endpoints; query strings and bodies never logged. Never exposed to the
extension origins.

**Task 7: web page `#/lab`** (under Research hub; files `pages/Lab.tsx`, `LabEditor.tsx`, `labText.ts`,
`LabCharts.tsx`; mind Windows case-insensitive names).
- Lab home: trial counter, holdout looks, frozen strategies with tier badge and forward equity line vs SPY
  and placebo, "prices as of" date (red when stale).
- Editor: form over the grammar (no free text code), live validation, "Backtest (development window)".
- Result: equity curve vs SPY vs placebo band (5-95%), per-year bars, the three survivorship scenarios,
  costs used, excluded/unpriceable counts, concentration, plain Sharpe beside deflated Sharpe, and the tier
  wording of section 6. Positions table links each to the Filing page receipt.
- Candidates: today's picks of one strategy with receipts and the tier badge.
- **Recommendations** (`#/lab/recommendations`, also a card on Home linking to it): the section 6b list. Each
  row expands into three columns: "Why", "What the evidence says", "Against", plus caveats. The D2 sentence
  sits above the list. No "buy" buttons, no target prices, no position sizes in dollars, no broker links.
- Follow `contrast.test.ts` and the chart rules already in the repo (dataviz palette, both themes).
Acceptance: vitest for `labText.ts` (tier wording, staleness, number formats); checked in the browser on
the real DB, no console errors; screenshot of the result page in the final report.

**Task 8: docs.** `docs/guide/lab.md` (what it is, the seven points of section 0 in plain words, how to
refresh prices, how tiers work), CHANGELOG, `docs/project-log.md` entry, ROADMAP note. Merge the branch.

## 9. Kill and stop rules

- If Task 1's placebo sanity check fails (random picks show a non-zero excess vs placebo), stop: the engine
  is biased. Fix before anything else.
- If more than 40% of signals in any family are unpriceable, the backtest for that family shows a red
  banner and cannot reach T2.
- If all three seed strategies show excess vs placebo whose range includes zero, say so in the CHANGELOG
  and the guide plainly; do not tune them until they "work". That outcome is the expected one.

## 10. What not to build (and why)

- No machine-learned stock ranker on returns (Track 2): survivors-only prices and ADR 0016 §9 make any
  result unreportable; the frozen filing models stay as they are.
- No intraday, options, shorting, leverage, stop-losses, or tax logic in v1.
- No broker connection or order placement, ever.
- No alerts, digest, extension or feed integration of lab candidates or recommendations (D1 scope).
- Never rank by backtest point estimate, never hide a strategy that failed, never drop "against" evidence.
- No price data, results or paper book in git, CI artifacts, or Colab.

## 11. Size estimate

Tasks 1-3: ~2 days of agent work; 4-6: ~1.5 days; 7: ~1.5 days; 8: half a day. The real cost is calendar
time: T3 needs >= 12 months of forward paper trading after the first freeze.
