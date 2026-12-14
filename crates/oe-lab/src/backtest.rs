//! A full backtest: the strategy's portfolio under three delisting scenarios,
//! SPY, a placebo of random same-size picks, block bootstrap ranges and the
//! deflated Sharpe ratio (`lab/method.v1.md` section 2).

use crate::data::{Inputs, SizeBand};
use crate::sim::{
    month_key, period_returns, resolve, select_trades, simulate, Closed, Counts, Resolved,
    SimResult, Trade, TradeKind, Who, Window,
};
pub use crate::stats::TrialStats;
use crate::stats::{
    block_bootstrap_mean, deflated_sharpe, max_drawdown, mean, median, quantile, skew_kurtosis,
    stdev, Boot, Rng,
};
use crate::strategy::Strategy;
use oe_core::date::Date;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct BacktestParams {
    pub window: Window,
    pub trials: TrialStats,
    pub placebo_draws: usize,
    pub boot_draws: usize,
    pub boot_block: usize,
    /// Whole-hold return applied after a delisting: the headline scenario.
    pub headline: f64,
}

impl BacktestParams {
    pub fn standard(window: Window, trials: TrialStats) -> BacktestParams {
        BacktestParams {
            window,
            trials,
            placebo_draws: 200,
            boot_draws: 2000,
            boot_block: 6,
            headline: -0.3,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Metrics {
    pub total_return: f64,
    pub ann_return: f64,
    pub volatility: f64,
    pub sharpe: f64,
    pub max_drawdown: f64,
    pub hit_rate: f64,
    pub trades: usize,
    pub avg_positions: f64,
    pub turnover: f64,
    pub months_flat: usize,
    pub months: usize,
    pub top1_profit_share: f64,
    pub top5_profit_share: f64,
}

#[derive(Debug, Clone)]
pub struct ScenarioResult {
    pub scenario: f64,
    pub metrics: Metrics,
    pub excess_vs_spy_ann: f64,
}

#[derive(Debug, Clone, Default)]
pub struct PlaceboStats {
    pub draws: usize,
    pub median_ann: f64,
    pub p05_ann: f64,
    pub p95_ann: f64,
    /// Placebo picks that could not be drawn, as a share of the real trades.
    pub dropped_share: f64,
}

#[derive(Debug, Clone)]
pub struct YearRow {
    pub year: i32,
    pub strategy: f64,
    pub spy: f64,
    pub placebo: f64,
    pub avg_positions: f64,
}

#[derive(Debug, Clone)]
pub struct Curves {
    pub dates: Vec<Date>,
    pub strategy: Vec<f64>,
    pub spy: Vec<f64>,
    pub placebo_p05: Vec<f64>,
    pub placebo_median: Vec<f64>,
    pub placebo_p95: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct Backtest {
    pub hash: String,
    pub window: Window,
    pub headline: ScenarioResult,
    pub scenarios: Vec<ScenarioResult>,
    pub spy_ann: f64,
    pub spy_total: f64,
    pub placebo: PlaceboStats,
    /// Annualised monthly excess over SPY, with its 95% block-bootstrap range.
    pub excess_spy: Boot,
    /// The same against the placebo's average monthly return.
    pub excess_placebo: Boot,
    pub sharpe_monthly: f64,
    pub deflated_sharpe: f64,
    pub per_year: Vec<YearRow>,
    pub counts: Counts,
    pub unpriceable_share: f64,
    /// The advantage over SPY at -30% turns to none at -100%.
    pub fragile_to_delistings: bool,
    pub closed: Vec<Closed>,
    pub curves: Curves,
}

fn epoch() -> Date {
    Date::from_ymd(1970, 1, 1).unwrap()
}

fn metrics(sim: &SimResult) -> Metrics {
    let n = sim.equity.len();
    if n < 2 {
        return Metrics::default();
    }
    let mut daily = Vec::with_capacity(n);
    let mut prev = 1.0;
    for &e in &sim.equity {
        daily.push(e / prev - 1.0);
        prev = e;
    }
    let total = sim.equity[n - 1] - 1.0;
    let years = n as f64 / 252.0;
    let ann = (1.0 + total).max(0.0).powf(1.0 / years) - 1.0;
    let sd = stdev(&daily);
    let sharpe = if sd > 0.0 {
        mean(&daily) / sd * 252f64.sqrt()
    } else {
        0.0
    };
    let hits = sim.closed.iter().filter(|c| c.net_return > 0.0).count();
    // Months in which the portfolio held nothing on any day.
    let mut flat: BTreeMap<(i32, u32), bool> = BTreeMap::new();
    for (d, p) in sim.dates.iter().zip(&sim.positions) {
        let e = flat.entry(month_key(*d)).or_insert(true);
        if *p > 0 {
            *e = false;
        }
    }
    // Profit concentration by issuer.
    let mut by_issuer: BTreeMap<i64, f64> = BTreeMap::new();
    for c in &sim.closed {
        *by_issuer.entry(c.issuer).or_insert(0.0) += c.pnl;
    }
    let mut gains: Vec<f64> = by_issuer.values().copied().filter(|x| *x > 0.0).collect();
    gains.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let gross: f64 = gains.iter().sum();
    let (top1, top5) = if gross > 0.0 {
        (gains[0] / gross, gains.iter().take(5).sum::<f64>() / gross)
    } else {
        (0.0, 0.0)
    };
    Metrics {
        total_return: total,
        ann_return: ann,
        volatility: sd * 252f64.sqrt(),
        sharpe,
        max_drawdown: max_drawdown(&sim.equity),
        hit_rate: if sim.closed.is_empty() {
            0.0
        } else {
            hits as f64 / sim.closed.len() as f64
        },
        trades: sim.closed.len(),
        avg_positions: mean(&sim.positions.iter().map(|p| *p as f64).collect::<Vec<_>>()),
        turnover: sim.invested_total / mean(&sim.equity) / years,
        months_flat: flat.values().filter(|f| **f).count(),
        months: flat.len(),
        top1_profit_share: top1,
        top5_profit_share: top5,
    }
}

fn ann_from_total(total: f64, days: usize) -> f64 {
    if days < 2 {
        return 0.0;
    }
    (1.0 + total).max(0.0).powf(252.0 / days as f64) - 1.0
}

/// SPY over the same days as the strategy's equity curve, from 1.0 at the
/// first day's close.
fn spy_curve(inputs: &Inputs, dates: &[Date]) -> Vec<f64> {
    let spy = &inputs.spy;
    let base = dates
        .first()
        .and_then(|d| spy.last_at_or_before(*d))
        .map(|i| spy.close[i])
        .unwrap_or(1.0);
    dates
        .iter()
        .map(|d| {
            spy.last_at_or_before(*d)
                .map(|i| spy.close[i] / base)
                .unwrap_or(1.0)
        })
        .collect()
}

fn placebo_trades(
    inputs: &Inputs,
    st: &Strategy,
    real: &[Trade],
    w: &Window,
    rng: &mut Rng,
) -> (Vec<Trade>, usize) {
    let mut out = Vec::with_capacity(real.len());
    let mut dropped = 0usize;
    for t in real {
        if !matches!(t.kind, TradeKind::Normal { .. }) {
            out.push(t.clone()); // the same delisting exposure as the real trade
            continue;
        }
        let pool = inputs
            .pool
            .get(t.known_on.year(), t.known_on.month(), t.band);
        let mut found = None;
        if !pool.is_empty() {
            for _ in 0..30 {
                let cand = pool[rng.below(pool.len())];
                if cand == t.issuer {
                    continue;
                }
                let who = Who {
                    issuer: cand,
                    known_on: t.known_on,
                    band: t.band,
                    sic: None,
                    rank_value: t.rank_value,
                    reference: "",
                };
                if let Resolved::Trade(nt) = resolve(inputs, st, &who, w, false) {
                    if matches!(nt.kind, TradeKind::Normal { .. }) {
                        found = Some(nt);
                        break;
                    }
                }
            }
        }
        match found {
            Some(nt) => out.push(nt),
            None => dropped += 1,
        }
    }
    (out, dropped)
}

/// Run the whole evaluation of `st` on the window.
pub fn backtest(inputs: &Inputs, st: &Strategy, p: &BacktestParams) -> Backtest {
    let w = p.window;
    let (trades, counts0) = select_trades(inputs, st, &w);
    let seed = st.seed();

    // Three scenarios; the headline is the one named in the parameters.
    let mut scenarios = Vec::new();
    let mut headline_sim = SimResult::default();
    let mut headline_counts = counts0.clone();
    for scn in [-1.0, p.headline, 0.0] {
        if scenarios.iter().any(|s: &ScenarioResult| s.scenario == scn) {
            continue;
        }
        let mut c = counts0.clone();
        let sim = simulate(inputs, st, &trades, &w, scn, &mut c);
        let m = metrics(&sim);
        let spy = spy_curve(inputs, &sim.dates);
        let spy_total = spy.last().copied().unwrap_or(1.0) - 1.0;
        let spy_ann = ann_from_total(spy_total, sim.dates.len());
        scenarios.push(ScenarioResult {
            scenario: scn,
            excess_vs_spy_ann: m.ann_return - spy_ann,
            metrics: m,
        });
        if scn == p.headline {
            headline_sim = sim;
            headline_counts = c;
        }
    }
    let headline = scenarios
        .iter()
        .find(|s| s.scenario == p.headline)
        .cloned()
        .expect("headline scenario present");
    let dates = headline_sim.dates.clone();
    let spy = spy_curve(inputs, &dates);
    let spy_total = spy.last().copied().unwrap_or(1.0) - 1.0;
    let spy_ann = ann_from_total(spy_total, dates.len());

    // Placebo: same trades, random same-band issuers.
    let mut rng = Rng::new(seed ^ 0x9137);
    let mut placebo_eq: Vec<Vec<f64>> = Vec::new();
    let mut placebo_ann = Vec::new();
    let mut dropped = 0usize;
    let mut candidates_total = 0usize;
    for _ in 0..p.placebo_draws {
        let (pt, d) = placebo_trades(inputs, st, &trades, &w, &mut rng);
        dropped += d;
        candidates_total += trades.len();
        let mut c = Counts::default();
        let sim = simulate(inputs, st, &pt, &w, p.headline, &mut c);
        if sim.equity.len() == dates.len() && !sim.equity.is_empty() {
            placebo_ann.push(ann_from_total(
                sim.equity[sim.equity.len() - 1] - 1.0,
                sim.equity.len(),
            ));
            placebo_eq.push(sim.equity);
        }
    }
    let placebo = PlaceboStats {
        draws: placebo_eq.len(),
        median_ann: if placebo_ann.is_empty() {
            0.0
        } else {
            median(&placebo_ann)
        },
        p05_ann: if placebo_ann.is_empty() {
            0.0
        } else {
            quantile(&placebo_ann, 0.05)
        },
        p95_ann: if placebo_ann.is_empty() {
            0.0
        } else {
            quantile(&placebo_ann, 0.95)
        },
        dropped_share: if candidates_total == 0 {
            0.0
        } else {
            dropped as f64 / candidates_total as f64
        },
    };

    // Per-day placebo quantile curves.
    let mut pc05 = Vec::with_capacity(dates.len());
    let mut pcmed = Vec::with_capacity(dates.len());
    let mut pc95 = Vec::with_capacity(dates.len());
    for t in 0..dates.len() {
        let col: Vec<f64> = placebo_eq.iter().map(|e| e[t]).collect();
        if col.is_empty() {
            pc05.push(1.0);
            pcmed.push(1.0);
            pc95.push(1.0);
        } else {
            pc05.push(quantile(&col, 0.05));
            pcmed.push(quantile(&col, 0.5));
            pc95.push(quantile(&col, 0.95));
        }
    }

    // Monthly series for the bootstrap and the deflated Sharpe.
    let strat_m: Vec<f64> = period_returns(&dates, &headline_sim.equity, month_key)
        .into_iter()
        .map(|x| x.1)
        .collect();
    let spy_m: Vec<f64> = period_returns(&dates, &spy, month_key)
        .into_iter()
        .map(|x| x.1)
        .collect();
    let mut placebo_m_mean = vec![0.0; strat_m.len()];
    if !placebo_eq.is_empty() {
        for e in &placebo_eq {
            for (i, r) in period_returns(&dates, e, month_key).into_iter().enumerate() {
                if i < placebo_m_mean.len() {
                    placebo_m_mean[i] += r.1 / placebo_eq.len() as f64;
                }
            }
        }
    }
    let ex_spy: Vec<f64> = strat_m.iter().zip(&spy_m).map(|(a, b)| a - b).collect();
    let ex_pl: Vec<f64> = strat_m
        .iter()
        .zip(&placebo_m_mean)
        .map(|(a, b)| a - b)
        .collect();
    let ann = |b: Boot| Boot {
        mean: b.mean * 12.0,
        lo: b.lo * 12.0,
        hi: b.hi * 12.0,
    };
    let excess_spy = ann(block_bootstrap_mean(
        &ex_spy,
        p.boot_block,
        p.boot_draws,
        seed ^ 0x51,
    ));
    let excess_placebo = ann(block_bootstrap_mean(
        &ex_pl,
        p.boot_block,
        p.boot_draws,
        seed ^ 0x52,
    ));

    let sd_m = stdev(&strat_m);
    let sharpe_monthly = if sd_m > 0.0 {
        mean(&strat_m) / sd_m
    } else {
        0.0
    };
    let (skew, kurt) = skew_kurtosis(&strat_m);
    let dsr = deflated_sharpe(sharpe_monthly, strat_m.len(), skew, kurt, p.trials);

    // Per-year table.
    let year_key = |d: Date| d.year();
    let ys = period_returns(&dates, &headline_sim.equity, year_key);
    let ysp = period_returns(&dates, &spy, year_key);
    let mut ypl = vec![0.0; ys.len()];
    if !placebo_eq.is_empty() {
        for e in &placebo_eq {
            for (i, r) in period_returns(&dates, e, year_key).into_iter().enumerate() {
                if i < ypl.len() {
                    ypl[i] += r.1 / placebo_eq.len() as f64;
                }
            }
        }
    }
    let mut per_year = Vec::new();
    for (i, (y, r)) in ys.iter().enumerate() {
        let (mut sum, mut n) = (0.0, 0.0);
        for (d, pos) in headline_sim.dates.iter().zip(&headline_sim.positions) {
            if d.year() == *y {
                sum += *pos as f64;
                n += 1.0;
            }
        }
        per_year.push(YearRow {
            year: *y,
            strategy: *r,
            spy: ysp.get(i).map(|x| x.1).unwrap_or(0.0),
            placebo: ypl[i],
            avg_positions: if n > 0.0 { sum / n } else { 0.0 },
        });
    }

    let at_100 = scenarios.iter().find(|s| s.scenario == -1.0);
    let fragile =
        headline.excess_vs_spy_ann > 0.0 && at_100.is_some_and(|s| s.excess_vs_spy_ann <= 0.0);

    Backtest {
        hash: st.hash(),
        window: w,
        unpriceable_share: headline_counts.unpriceable_share(),
        headline,
        scenarios,
        spy_ann,
        spy_total,
        placebo,
        excess_spy,
        excess_placebo,
        sharpe_monthly,
        deflated_sharpe: dsr,
        per_year,
        counts: headline_counts,
        fragile_to_delistings: fragile,
        closed: headline_sim.closed.clone(),
        curves: Curves {
            dates,
            strategy: headline_sim.equity,
            spy,
            placebo_p05: pc05,
            placebo_median: pcmed,
            placebo_p95: pc95,
        },
    }
}

/// One current pick of a strategy.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub issuer_cik: i64,
    pub known_on: Date,
    pub reference: String,
    pub band: SizeBand,
    pub rank_value: f64,
    /// The close of the entry day when it has already passed.
    pub entry_date: Option<Date>,
    pub entry_close: Option<f64>,
    pub last_date: Date,
    pub last_close: f64,
    /// Price change since the entry close, when the entry has passed.
    pub change_since_entry: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct CandidateCounts {
    pub signals: usize,
    pub selected: usize,
    pub combined_out: usize,
    pub unpriceable: usize,
    pub stale_prices: usize,
    pub universe: usize,
}

/// Today's picks of `st`: signals known in the last `max_lag_days` days that
/// pass the filters, the combine rule and the universe, best rank first, at
/// most `max_positions` (one per issuer).
pub fn candidates(
    inputs: &Inputs,
    st: &Strategy,
    as_of: Date,
    max_lag_days: i32,
) -> (Vec<Candidate>, CandidateCounts) {
    let mut counts = CandidateCounts::default();
    let mut index: std::collections::HashMap<i64, Vec<(Date, &str)>> = Default::default();
    if st.combine.is_some() {
        for s in &inputs.signals {
            index
                .entry(s.issuer_cik)
                .or_default()
                .push((s.known_on, s.family.as_str()));
        }
    }
    let mut picks: Vec<Candidate> = Vec::new();
    for s in &inputs.signals {
        if s.family != st.family
            || s.known_on > as_of
            || s.known_on <= as_of.add_days(-max_lag_days)
        {
            continue;
        }
        counts.signals += 1;
        if !st.selects(s) {
            continue;
        }
        counts.selected += 1;
        if let Some(c) = &st.combine {
            let from = s.known_on.add_days(-(c.within_days as i32));
            let n = index.get(&s.issuer_cik).map_or(0, |rows| {
                rows.iter()
                    .filter(|(d, f)| {
                        *d > from && *d <= s.known_on && c.require_families.iter().any(|x| x == f)
                    })
                    .count()
            });
            if n < c.min_count as usize {
                counts.combined_out += 1;
                continue;
            }
        }
        let Some(series) = inputs.prices.get(&s.issuer_cik) else {
            counts.unpriceable += 1;
            continue;
        };
        let Some(li) = series.last_at_or_before(as_of) else {
            counts.unpriceable += 1;
            continue;
        };
        if series.days[li].add_days(10) < as_of {
            counts.stale_prices += 1;
            continue;
        }
        if series.close[li] < st.universe.min_price {
            counts.universe += 1;
            continue;
        }
        if let Some(sic) = s.text("sic_division") {
            if st.universe.exclude_sic_divisions.iter().any(|x| x == sic) {
                counts.universe += 1;
                continue;
            }
        }
        if st.universe.min_dollar_volume_20d > 0.0 {
            match series.median_dollar_volume_20d(li) {
                Some(dv) if dv >= st.universe.min_dollar_volume_20d => {}
                _ => {
                    counts.universe += 1;
                    continue;
                }
            }
        }
        let rank_value = {
            let raw = if st.rank.by == "known_on" {
                Some(epoch().days_until(s.known_on) as f64)
            } else {
                s.num(&st.rank.by)
            };
            match raw {
                None => f64::NEG_INFINITY,
                Some(x) if st.rank.descending => x,
                Some(x) => -x,
            }
        };
        let entry = series
            .first_after(s.known_on)
            .filter(|i| series.days[*i] <= as_of);
        let entry_close = entry.map(|i| series.close[i]);
        picks.push(Candidate {
            issuer_cik: s.issuer_cik,
            known_on: s.known_on,
            reference: s.reference.clone(),
            band: s.size_band(),
            rank_value,
            entry_date: entry.map(|i| series.days[i]),
            entry_close,
            last_date: series.days[li],
            last_close: series.close[li],
            change_since_entry: entry_close.map(|e| series.close[li] / e - 1.0),
        });
    }
    picks.sort_by(|a, b| {
        b.rank_value
            .partial_cmp(&a.rank_value)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.issuer_cik.cmp(&b.issuer_cik))
    });
    let mut seen = std::collections::HashSet::new();
    picks.retain(|c| seen.insert(c.issuer_cik));
    picks.truncate(st.portfolio.max_positions as usize);
    (picks, counts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{BandPool, PriceSeries, SignalRow, Val};
    use crate::sim::tests::{d, series, signal, strategy};

    /// Business days from 2016-01-04, `n` of them.
    fn bdays(n: usize) -> Vec<Date> {
        let mut out = Vec::new();
        let mut cur = d("2016-01-04");
        let e = epoch();
        while out.len() < n {
            if (e.days_until(cur) + 3).rem_euclid(7) < 5 {
                out.push(cur);
            }
            cur = cur.add_days(1);
        }
        out
    }

    /// A synthetic world: `issuers` random walks with the same drift and
    /// volatility, SPY with that drift too, signals on random issuer-days.
    fn world(issuers: usize, days: usize, seed: u64, n_signals: usize) -> Inputs {
        let mut rng = Rng::new(seed);
        let dates = bdays(days);
        let mut inputs = Inputs::default();
        let step = |rng: &mut Rng| 0.0003 + 0.006 * rng.normal();
        let mut spy_close = Vec::with_capacity(days);
        let mut v = 100.0;
        for _ in 0..days {
            v *= 1.0 + step(&mut rng);
            spy_close.push(v);
        }
        inputs.spy = PriceSeries::new(dates.clone(), spy_close, vec![Some(1e9); days]);
        for cik in 1..=issuers as i64 {
            let mut v = 20.0;
            let mut c = Vec::with_capacity(days);
            for _ in 0..days {
                v *= 1.0 + step(&mut rng);
                c.push(v);
            }
            inputs.prices.insert(
                cik,
                PriceSeries::new(dates.clone(), c, vec![Some(1e6); days]),
            );
        }
        let mut pool = BandPool::default();
        for y in 2016..=2020 {
            for m in 1..=12 {
                pool.by_month_band
                    .insert((y, m, SizeBand::Mid), (1..=issuers as i64).collect());
            }
        }
        inputs.pool = pool;
        for i in 0..n_signals {
            let cik = 1 + rng.below(issuers) as i64;
            let day = dates[20 + rng.below(days - 400)];
            let mut s = signal(cik, &day.to_string(), "mid");
            s.reference = format!("s{i}");
            s.attrs.insert(
                "value_usd".into(),
                Val::Num(1000.0 + rng.below(1000) as f64),
            );
            inputs.signals.push(s);
        }
        inputs
    }

    fn params(inputs: &Inputs, draws: usize) -> BacktestParams {
        let dates = &inputs.spy.days;
        let w = Window {
            start: dates[0],
            end: *dates.last().unwrap(),
        };
        let mut p = BacktestParams::standard(
            w,
            TrialStats {
                n: 1,
                sr_variance: 0.0,
            },
        );
        p.placebo_draws = draws;
        p.boot_draws = 200;
        p
    }

    #[test]
    fn placebo_of_random_picks_is_centred_on_zero_excess() {
        // The engine sanity check of the method (section 7): random picks,
        // compared with random same-band picks, must show no excess. Many
        // runs, each with a different seed; the median excess over them
        // must be within 0.5% a year.
        let mut excess = Vec::new();
        for run in 0..16u64 {
            let inputs = world(300, 1000, 1000 + run, 700);
            let mut st = strategy(63, 50);
            st.universe.min_price = 0.0;
            // A distinct strategy hash per run: vary the hold by a day.
            st.portfolio.hold_trading_days = 63 + run as u32;
            let p = params(&inputs, 12);
            let bt = backtest(&inputs, &st, &p);
            assert!(bt.placebo.draws >= 10);
            excess.push(bt.headline.metrics.ann_return - bt.placebo.median_ann);
        }
        let m = median(&excess);
        assert!(m.abs() < 0.005, "median excess vs placebo {m}: {excess:?}");
    }

    #[test]
    fn a_strategy_with_a_real_edge_beats_its_placebo() {
        // Signals precede a +15% drift on the chosen issuer.
        let mut inputs = world(200, 900, 5, 0);
        let mut rng = Rng::new(9);
        let dates = inputs.spy.days.clone();
        for i in 0..150 {
            let cik = 1 + rng.below(200) as i64;
            let at = 30 + rng.below(700);
            let sig = dates[at];
            let s = inputs.prices.get_mut(&cik).unwrap();
            for k in at + 1..dates.len() {
                s.close[k] *= 1.0 + 0.15 * ((k - at) as f64 / 63.0).min(1.0);
            }
            let mut row = signal(cik, &sig.to_string(), "mid");
            row.reference = format!("e{i}");
            inputs.signals.push(row);
        }
        let mut st = strategy(63, 40);
        st.universe.min_price = 0.0;
        let bt = backtest(&inputs, &st, &params(&inputs, 20));
        assert!(
            bt.headline.metrics.ann_return > bt.placebo.p95_ann,
            "strategy {} vs placebo p95 {}",
            bt.headline.metrics.ann_return,
            bt.placebo.p95_ann
        );
        assert!(bt.excess_placebo.lo > 0.0, "{:?}", bt.excess_placebo);
    }

    #[test]
    fn candidates_respect_lag_rank_and_staleness() {
        let mut inputs = Inputs::default();
        inputs.spy = series("2020-01-01", &[100.0; 30]);
        for cik in 1..=3 {
            inputs
                .prices
                .insert(cik, series("2020-01-01", &[10.0 + cik as f64; 30]));
        }
        let mut a = signal(1, "2020-01-20", "mid");
        a.attrs.insert("value_usd".into(), Val::Num(5.0));
        let mut b = signal(2, "2020-01-21", "mid");
        b.attrs.insert("value_usd".into(), Val::Num(9.0));
        let c = signal(3, "2019-12-01", "mid"); // too old
        inputs.signals = vec![a, b, c];
        let mut st = strategy(10, 5);
        st.rank = crate::strategy::Rank {
            by: "value_usd".into(),
            descending: true,
        };
        let (picks, counts) = candidates(&inputs, &st, d("2020-01-22"), 10);
        assert_eq!(counts.signals, 2);
        assert_eq!(
            picks.iter().map(|p| p.issuer_cik).collect::<Vec<_>>(),
            vec![2, 1]
        );
        assert_eq!(picks[0].entry_date, Some(d("2020-01-22")));
        // Stale prices drop a pick: a series that ended long ago.
        inputs.prices.insert(2, series("2020-01-01", &[10.0; 5]));
        let (picks, counts) = candidates(&inputs, &st, d("2020-01-22"), 10);
        assert_eq!(counts.stale_prices, 1);
        assert_eq!(picks.len(), 1);
    }

    #[test]
    fn empty_signals_give_an_empty_result_not_a_panic() {
        let mut inputs = world(20, 300, 3, 0);
        inputs.signals.clear();
        let st = strategy(21, 5);
        let bt = backtest(&inputs, &st, &params(&inputs, 3));
        assert_eq!(bt.headline.metrics.trades, 0);
        assert!(bt.headline.metrics.ann_return.abs() < 1e-12);
        let _: &SignalRow = &signal(1, "2020-01-02", "mid");
    }
}
