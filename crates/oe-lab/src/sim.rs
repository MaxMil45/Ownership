//! The portfolio simulation (`lab/method.v1.md` section 2): turn signals into
//! trades with entry/exit rules and survivorship scenarios, then run a daily
//! equal-weight portfolio with slots, costs and idle cash.

use crate::data::{Inputs, SignalRow, SizeBand};
use crate::strategy::Strategy;
use oe_core::date::Date;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub start: Date,
    pub end: Date,
}

/// How many signals fell out of the backtest, and why, by year of `known_on`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YearCounts {
    /// Signals of the strategy's family known in the window.
    pub signals: u32,
    /// Passed the strategy's filters.
    pub selected: u32,
    /// Failed the `combine` rule.
    pub combined_out: u32,
    /// No usable price series and no delisting record: not tradable.
    pub unpriceable: u32,
    /// No close within 10 days after `known_on`.
    pub no_entry: u32,
    /// Below the price or dollar-volume floor, or an excluded sector.
    pub universe: u32,
    /// A volume floor was set but the series carries no volume.
    pub no_volume: u32,
    /// The series ended early with no delisting record to explain it.
    pub series_ended: u32,
    /// The hold is not complete inside the window.
    pub too_recent: u32,
    /// Included at the delisting scenario (no series, or the series ended).
    pub scenario: u32,
    /// Skipped: all slots taken.
    pub no_slot: u32,
    /// Skipped: the issuer is already held.
    pub already_held: u32,
    /// Skipped: the monthly cap on new positions.
    pub month_limit: u32,
    /// Entered.
    pub entered: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub by_year: BTreeMap<i32, YearCounts>,
}

impl Counts {
    fn year(&mut self, y: i32) -> &mut YearCounts {
        self.by_year.entry(y).or_default()
    }

    pub fn total(&self) -> YearCounts {
        let mut t = YearCounts::default();
        for c in self.by_year.values() {
            t.signals += c.signals;
            t.selected += c.selected;
            t.combined_out += c.combined_out;
            t.unpriceable += c.unpriceable;
            t.no_entry += c.no_entry;
            t.universe += c.universe;
            t.no_volume += c.no_volume;
            t.series_ended += c.series_ended;
            t.too_recent += c.too_recent;
            t.scenario += c.scenario;
            t.no_slot += c.no_slot;
            t.already_held += c.already_held;
            t.month_limit += c.month_limit;
            t.entered += c.entered;
        }
        t
    }

    /// Share of selected signals that could not be priced at all.
    pub fn unpriceable_share(&self) -> f64 {
        let t = self.total();
        if t.selected == 0 {
            0.0
        } else {
            t.unpriceable as f64 / t.selected as f64
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TradeKind {
    /// A complete hold inside the issuer's own series.
    Normal { entry: usize, exit: usize },
    /// The series ends before the hold does and a delisting filing explains it.
    DelistedSeries { entry: usize, last: usize },
    /// No series; a delisting filing falls inside the hold.
    NoSeries,
}

#[derive(Debug, Clone)]
pub struct Trade {
    pub issuer: i64,
    pub known_on: Date,
    pub entry: Date,
    pub exit: Date,
    pub band: SizeBand,
    pub kind: TradeKind,
    /// Higher is better; used when more signals than slots enter on a day.
    pub rank_value: f64,
    pub reference: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    Unpriceable,
    NoEntry,
    Universe,
    NoVolume,
    SeriesEnded,
    TooRecent,
}

pub enum Resolved {
    Trade(Trade),
    Skip(Skip),
}

/// Parameters that decide a trade, apart from the signal itself.
pub struct Who<'a> {
    pub issuer: i64,
    pub known_on: Date,
    pub band: SizeBand,
    /// `None` for placebo draws: the sector is not known, so not excluded.
    pub sic: Option<&'a str>,
    pub rank_value: f64,
    pub reference: &'a str,
}

const ENTRY_WINDOW_DAYS: i32 = 10;
const DELIST_NEAR_END_DAYS: i32 = 45;

fn spy_exit(inputs: &Inputs, entry: Date, hold: usize) -> Option<Date> {
    let i = inputs.spy.first_after(entry.add_days(-1))?;
    inputs.spy.days.get(i + hold).copied()
}

fn has_delisting(inputs: &Inputs, issuer: i64, from: Date, to: Date) -> bool {
    inputs
        .delistings
        .get(&issuer)
        .is_some_and(|v| v.iter().any(|d| *d >= from && *d <= to))
}

/// Turn one issuer-day into a trade, or say why not (method section 2).
pub fn resolve(
    inputs: &Inputs,
    st: &Strategy,
    who: &Who,
    w: &Window,
    allow_scenario: bool,
) -> Resolved {
    let hold = st.portfolio.hold_trading_days as usize;
    let rank_value = who.rank_value;
    let mk = |entry: Date, exit: Date, kind: TradeKind| {
        Resolved::Trade(Trade {
            issuer: who.issuer,
            known_on: who.known_on,
            entry,
            exit,
            band: who.band,
            kind,
            rank_value,
            reference: who.reference.to_string(),
        })
    };
    let spy_last = inputs.spy.days.last().copied();

    if let Some(series) = inputs.prices.get(&who.issuer) {
        // The series ended before the signal: nothing to enter on.
        let entry_idx = series.first_after(who.known_on);
        if let Some(ei) = entry_idx {
            if series.days[ei] > who.known_on.add_days(ENTRY_WINDOW_DAYS) {
                return Resolved::Skip(Skip::NoEntry);
            }
            if series.close[ei] < st.universe.min_price {
                return Resolved::Skip(Skip::Universe);
            }
            if let Some(sic) = who.sic {
                if st.universe.exclude_sic_divisions.iter().any(|x| x == sic) {
                    return Resolved::Skip(Skip::Universe);
                }
            }
            if st.universe.min_dollar_volume_20d > 0.0 {
                if ei == 0 {
                    return Resolved::Skip(Skip::NoVolume);
                }
                match series.median_dollar_volume_20d(ei - 1) {
                    None => return Resolved::Skip(Skip::NoVolume),
                    Some(dv) if dv < st.universe.min_dollar_volume_20d => {
                        return Resolved::Skip(Skip::Universe)
                    }
                    Some(_) => {}
                }
            }
            let entry_date = series.days[ei];
            if ei + hold < series.len() {
                let exit_date = series.days[ei + hold];
                if exit_date > w.end {
                    return Resolved::Skip(Skip::TooRecent);
                }
                return mk(
                    entry_date,
                    exit_date,
                    TradeKind::Normal {
                        entry: ei,
                        exit: ei + hold,
                    },
                );
            }
            // The series ends inside the hold.
            let last = series.len() - 1;
            let last_day = series.days[last];
            if spy_last.is_some_and(|s| last_day.add_days(ENTRY_WINDOW_DAYS) >= s) {
                return Resolved::Skip(Skip::TooRecent); // still alive, hold incomplete
            }
            if allow_scenario
                && has_delisting(
                    inputs,
                    who.issuer,
                    who.known_on,
                    last_day.add_days(DELIST_NEAR_END_DAYS),
                )
            {
                let Some(exit_date) = spy_exit(inputs, entry_date, hold) else {
                    return Resolved::Skip(Skip::TooRecent);
                };
                if exit_date > w.end {
                    return Resolved::Skip(Skip::TooRecent);
                }
                return mk(
                    entry_date,
                    exit_date,
                    TradeKind::DelistedSeries { entry: ei, last },
                );
            }
            return Resolved::Skip(Skip::SeriesEnded);
        }
        // The series ended before the signal's next close: fall through to
        // the no-series rules (a delisting may explain it).
    }

    if allow_scenario {
        let horizon = who.known_on.add_days((hold as i32 * 7) / 5 + 14);
        if has_delisting(inputs, who.issuer, who.known_on, horizon) {
            let Some(si) = inputs.spy.first_after(who.known_on) else {
                return Resolved::Skip(Skip::TooRecent);
            };
            let entry_date = inputs.spy.days[si];
            let Some(exit_date) = inputs.spy.days.get(si + hold).copied() else {
                return Resolved::Skip(Skip::TooRecent);
            };
            if exit_date > w.end {
                return Resolved::Skip(Skip::TooRecent);
            }
            return mk(entry_date, exit_date, TradeKind::NoSeries);
        }
    }
    Resolved::Skip(Skip::Unpriceable)
}

fn rank_value(st: &Strategy, s: &SignalRow) -> f64 {
    let raw = if st.rank.by == "known_on" {
        Some(
            Date::from_ymd(1970, 1, 1)
                .map(|e| e.days_until(s.known_on) as f64)
                .unwrap_or(0.0),
        )
    } else {
        s.num(&st.rank.by)
    };
    match raw {
        None => f64::NEG_INFINITY,
        Some(x) if st.rank.descending => x,
        Some(x) => -x,
    }
}

/// Does the signal satisfy the strategy's `combine` rule?
/// Excludes `s` itself, requires every family in `require_families` to appear
/// at least once inside `(known_on - within_days, known_on]`, and requires the
/// total count of matching signals across `require_families` to be >= `min_count`.
pub(crate) fn combine_ok(
    st: &Strategy,
    s: &SignalRow,
    index: &HashMap<i64, Vec<(Date, &str, &str)>>,
) -> bool {
    let Some(c) = &st.combine else { return true };
    let from = s.known_on.add_days(-(c.within_days as i32));
    let Some(rows) = index.get(&s.issuer_cik) else {
        return false;
    };
    let mut total = 0usize;
    let mut seen_fams = vec![false; c.require_families.len()];
    for &(d, fam, reference) in rows {
        if d <= from || d > s.known_on || (fam == s.family && reference == s.reference) {
            continue;
        }
        if let Some(pos) = c.require_families.iter().position(|f| f == fam) {
            seen_fams[pos] = true;
            total += 1;
        }
    }
    seen_fams.iter().all(|&ok| ok) && total >= c.min_count as usize
}

/// All trades the strategy would make from its signals in the window, with
/// every exclusion counted.
pub fn select_trades(inputs: &Inputs, st: &Strategy, w: &Window) -> (Vec<Trade>, Counts) {
    let mut counts = Counts::default();
    let mut index: HashMap<i64, Vec<(Date, &str, &str)>> = HashMap::new();
    if st.combine.is_some() {
        for s in &inputs.signals {
            index.entry(s.issuer_cik).or_default().push((
                s.known_on,
                s.family.as_str(),
                s.reference.as_str(),
            ));
        }
    }
    let mut trades = Vec::new();
    for s in &inputs.signals {
        if s.family != st.family || s.known_on < w.start || s.known_on > w.end {
            continue;
        }
        let y = s.known_on.year();
        counts.year(y).signals += 1;
        if !st.selects(s) {
            continue;
        }
        if !combine_ok(st, s, &index) {
            counts.year(y).combined_out += 1;
            continue;
        }
        counts.year(y).selected += 1;
        let who = Who {
            issuer: s.issuer_cik,
            known_on: s.known_on,
            band: s.size_band(),
            sic: s.text("sic_division"),
            rank_value: rank_value(st, s),
            reference: &s.reference,
        };
        match resolve(inputs, st, &who, w, true) {
            Resolved::Trade(t) => {
                if !matches!(t.kind, TradeKind::Normal { .. }) {
                    counts.year(y).scenario += 1;
                }
                trades.push(t);
            }
            Resolved::Skip(why) => {
                let c = counts.year(y);
                match why {
                    Skip::Unpriceable => c.unpriceable += 1,
                    Skip::NoEntry => c.no_entry += 1,
                    Skip::Universe => c.universe += 1,
                    Skip::NoVolume => c.no_volume += 1,
                    Skip::SeriesEnded => c.series_ended += 1,
                    Skip::TooRecent => c.too_recent += 1,
                }
            }
        }
    }
    (trades, counts)
}

/// The value of one unit invested at entry, on day `d` (before costs).
pub fn factor(inputs: &Inputs, t: &Trade, d: Date, scenario: f64) -> f64 {
    match t.kind {
        TradeKind::Normal { entry, exit } => {
            let s = &inputs.prices[&t.issuer];
            let idx = if d >= t.exit {
                exit
            } else {
                s.last_at_or_before(d).unwrap_or(entry).clamp(entry, exit)
            };
            s.close[idx] / s.close[entry]
        }
        TradeKind::DelistedSeries { entry, last } => {
            let s = &inputs.prices[&t.issuer];
            if d >= t.exit {
                s.close[last] / s.close[entry] * (1.0 + scenario)
            } else {
                let idx = s.last_at_or_before(d).unwrap_or(entry).clamp(entry, last);
                s.close[idx] / s.close[entry]
            }
        }
        TradeKind::NoSeries => {
            if d >= t.exit {
                1.0 + scenario
            } else {
                1.0
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Closed {
    pub issuer: i64,
    pub known_on: Date,
    pub entry: Date,
    pub exit: Date,
    pub band: SizeBand,
    pub scenario: bool,
    pub reference: String,
    /// Return of the position after both halves of the cost.
    pub net_return: f64,
    /// Profit in units of the starting equity.
    pub pnl: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SimResult {
    pub dates: Vec<Date>,
    /// Equity at each day's close, starting from 1.0 before the first day.
    pub equity: Vec<f64>,
    pub positions: Vec<u32>,
    pub closed: Vec<Closed>,
    pub invested_total: f64,
}

struct Open {
    trade: usize,
    invested: f64,
    alloc: f64,
    half_cost: f64,
}

/// Run the daily portfolio over the SPY calendar inside `w`.
pub fn simulate(
    inputs: &Inputs,
    st: &Strategy,
    trades: &[Trade],
    w: &Window,
    scenario: f64,
    counts: &mut Counts,
) -> SimResult {
    let spy = &inputs.spy;
    let lo = spy.days.partition_point(|d| *d < w.start);
    let hi = spy.days.partition_point(|d| *d <= w.end);
    let mut res = SimResult::default();
    if lo >= hi {
        return res;
    }
    let mut order: Vec<usize> = (0..trades.len()).collect();
    order.sort_by(|&a, &b| {
        trades[a]
            .entry
            .cmp(&trades[b].entry)
            .then(
                trades[b]
                    .rank_value
                    .partial_cmp(&trades[a].rank_value)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(trades[a].issuer.cmp(&trades[b].issuer))
    });
    let max_pos = st.portfolio.max_positions as usize;
    let mut cash = 1.0f64;
    let mut open: Vec<Open> = Vec::new();
    let mut held: HashSet<i64> = HashSet::new();
    let mut new_in_month: HashMap<(i32, u32), u32> = HashMap::new();
    let mut ptr = 0usize;

    for &d in &spy.days[lo..hi] {
        // Exits first, so their slots can be used today.
        let mut i = 0;
        while i < open.len() {
            let t = &trades[open[i].trade];
            if t.exit <= d {
                let o = open.swap_remove(i);
                let f = factor(inputs, t, d, scenario);
                let proceeds = o.invested * f * (1.0 - o.half_cost);
                cash += proceeds;
                held.remove(&t.issuer);
                res.closed.push(Closed {
                    issuer: t.issuer,
                    known_on: t.known_on,
                    entry: t.entry,
                    exit: t.exit,
                    band: t.band,
                    scenario: !matches!(t.kind, TradeKind::Normal { .. }),
                    reference: t.reference.clone(),
                    net_return: proceeds / o.alloc - 1.0,
                    pnl: proceeds - o.alloc,
                });
            } else {
                i += 1;
            }
        }
        // Entries whose entry day has come.
        if ptr < order.len() && trades[order[ptr]].entry <= d {
            let equity_now = cash
                + open
                    .iter()
                    .map(|o| o.invested * factor(inputs, &trades[o.trade], d, scenario))
                    .sum::<f64>();
            while ptr < order.len() && trades[order[ptr]].entry <= d {
                let ti = order[ptr];
                ptr += 1;
                let t = &trades[ti];
                let y = t.known_on.year();
                if open.len() >= max_pos {
                    counts.year(y).no_slot += 1;
                    continue;
                }
                if st.portfolio.one_position_per_issuer && held.contains(&t.issuer) {
                    counts.year(y).already_held += 1;
                    continue;
                }
                let key = (t.entry.year(), t.entry.month());
                if let Some(cap) = st.portfolio.max_new_per_month {
                    if new_in_month.get(&key).copied().unwrap_or(0) >= cap {
                        counts.year(y).month_limit += 1;
                        continue;
                    }
                }
                let alloc = (equity_now / max_pos as f64).min(cash);
                if alloc <= 1e-12 {
                    counts.year(y).no_slot += 1;
                    continue;
                }
                let half = st.costs.round_trip(t.band) / 2.0;
                cash -= alloc;
                res.invested_total += alloc;
                open.push(Open {
                    trade: ti,
                    invested: alloc * (1.0 - half),
                    alloc,
                    half_cost: half,
                });
                held.insert(t.issuer);
                *new_in_month.entry(key).or_insert(0) += 1;
                counts.year(y).entered += 1;
            }
        }
        let eq = cash
            + open
                .iter()
                .map(|o| o.invested * factor(inputs, &trades[o.trade], d, scenario))
                .sum::<f64>();
        res.dates.push(d);
        res.equity.push(eq);
        res.positions.push(open.len() as u32);
    }
    res
}

/// Returns for each period (the key function names it) from a value series:
/// the last value of the period over the last value of the one before, the
/// first period measured from the first value.
pub fn period_returns<K: Ord + Copy>(
    dates: &[Date],
    values: &[f64],
    key: impl Fn(Date) -> K,
) -> Vec<(K, f64)> {
    let mut out: Vec<(K, f64)> = Vec::new();
    if dates.is_empty() {
        return out;
    }
    let mut prev = values[0];
    let mut cur = key(dates[0]);
    let mut last = values[0];
    for i in 0..dates.len() {
        let k = key(dates[i]);
        if k != cur {
            let ret = if prev > 0.0 { last / prev - 1.0 } else { 0.0 };
            out.push((cur, ret));
            prev = last;
            cur = k;
        }
        last = values[i];
    }
    let ret = if prev > 0.0 { last / prev - 1.0 } else { 0.0 };
    out.push((cur, ret));
    out
}

pub fn month_key(d: Date) -> (i32, u32) {
    (d.year(), d.month())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::data::{PriceSeries, Val};

    pub fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    /// Business days from `start`, `n` of them (Mon-Fri), with the closes.
    pub fn series(start: &str, closes: &[f64]) -> PriceSeries {
        let mut days = Vec::new();
        let mut cur = d(start);
        let epoch = Date::from_ymd(1970, 1, 1).unwrap();
        while days.len() < closes.len() {
            let wd = (epoch.days_until(cur) + 3).rem_euclid(7); // 0 = Monday
            if wd < 5 {
                days.push(cur);
            }
            cur = cur.add_days(1);
        }
        PriceSeries::new(days, closes.to_vec(), vec![Some(1_000_000.0); closes.len()])
    }

    pub fn strategy(hold: u32, max_pos: u32) -> Strategy {
        let text = format!(
            r#"{{"grammar":1,"name":"t","signal":{{"family":"insider.buy"}},
            "portfolio":{{"max_positions":{max_pos},"hold_trading_days":{hold}}},
            "universe":{{"min_price":0,"min_dollar_volume_20d":0}},
            "costs":{{"model":"explicit","large":0.0,"mid":0.0,"small":0.0}}}}"#
        );
        Strategy::from_json(&text).unwrap()
    }

    pub fn signal(issuer: i64, known_on: &str, band: &str) -> SignalRow {
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("size_band".to_string(), Val::Text(band.to_string()));
        SignalRow {
            issuer_cik: issuer,
            known_on: d(known_on),
            family: "insider.buy".into(),
            reference: format!("r{issuer}"),
            attrs,
        }
    }

    fn flat_spy(n: usize) -> PriceSeries {
        series("2020-01-01", &vec![100.0; n])
    }

    #[test]
    fn hand_computed_two_positions_with_costs_and_slots() {
        // 2020-01-01 (Wed) is day 0. Signal known Fri 2020-01-03 -> entry is
        // the next close, Mon 2020-01-06 (index 3).
        let mut inputs = Inputs::default();
        inputs.spy = flat_spy(30);
        let a = series(
            "2020-01-01",
            &[
                10.0, 10.0, 10.0, 10.0, 11.0, 12.0, 12.0, 12.0, 13.0, 14.0, 15.0, 16.0,
            ],
        );
        let b = series(
            "2020-01-01",
            &[
                50.0, 50.0, 50.0, 50.0, 50.0, 40.0, 40.0, 45.0, 45.0, 45.0, 45.0, 45.0,
            ],
        );
        inputs.prices.insert(1, a);
        inputs.prices.insert(2, b);
        inputs.signals = vec![
            signal(1, "2020-01-03", "large"),
            signal(2, "2020-01-03", "large"),
            signal(3, "2020-01-03", "large"), // no series, no delisting: unpriceable
        ];
        let mut st = strategy(4, 2);
        st.costs = crate::strategy::Costs {
            large: 0.02,
            mid: 0.02,
            small: 0.02,
            explicit: true,
        };
        let w = Window {
            start: d("2020-01-01"),
            end: d("2020-02-14"),
        };
        let (trades, mut counts) = select_trades(&inputs, &st, &w);
        assert_eq!(trades.len(), 2);
        assert_eq!(counts.total().unpriceable, 1);
        let r = simulate(&inputs, &st, &trades, &w, -0.3, &mut counts);
        // Entry index 3 (2020-01-06): a=10, b=50. Exit index 7 (2020-01-10):
        // a=12 (+20%), b=45 (-10%). Each gets 1/2 of equity 1.0, minus the
        // half cost (1%) at both ends.
        let a_proceeds = 0.5 * 0.99 * 1.2 * 0.99;
        let b_proceeds = 0.5 * 0.99 * 0.9 * 0.99;
        let final_eq = *r.equity.last().unwrap();
        assert!(
            (final_eq - (a_proceeds + b_proceeds)).abs() < 1e-12,
            "{final_eq}"
        );
        assert_eq!(r.closed.len(), 2);
        let ca = r.closed.iter().find(|c| c.issuer == 1).unwrap();
        assert!((ca.net_return - (0.99 * 1.2 * 0.99 - 1.0)).abs() < 1e-12);
        assert_eq!(counts.total().entered, 2);
        // The entry day is the first close strictly after known_on.
        assert_eq!(ca.entry, d("2020-01-06"));
    }

    #[test]
    fn slots_are_limited_and_skips_are_counted() {
        let mut inputs = Inputs::default();
        inputs.spy = flat_spy(40);
        for cik in 1..=3 {
            inputs.prices.insert(cik, series("2020-01-01", &[10.0; 20]));
        }
        inputs.signals = vec![
            signal(1, "2020-01-03", "large"),
            signal(2, "2020-01-03", "large"),
            signal(3, "2020-01-03", "large"),
        ];
        let st = strategy(5, 2);
        let w = Window {
            start: d("2020-01-01"),
            end: d("2020-02-28"),
        };
        let (trades, mut counts) = select_trades(&inputs, &st, &w);
        let r = simulate(&inputs, &st, &trades, &w, -0.3, &mut counts);
        assert_eq!(counts.total().entered, 2);
        assert_eq!(counts.total().no_slot, 1);
        assert_eq!(r.closed.len(), 2);
        // Flat prices, zero cost: equity stays 1.0, and cash idles in the gaps.
        assert!(r.equity.iter().all(|e| (e - 1.0).abs() < 1e-12));
    }

    #[test]
    fn entry_skips_weekends_and_holidays() {
        let mut inputs = Inputs::default();
        inputs.spy = flat_spy(30);
        // The series has no bar on Mon 2020-01-06 (a "holiday"): entry moves
        // to Tuesday.
        let mut s = series("2020-01-01", &[10.0; 12]);
        let i = s.days.iter().position(|x| *x == d("2020-01-06")).unwrap();
        s.days.remove(i);
        s.close.remove(i);
        s.volume.remove(i);
        inputs.prices.insert(1, s);
        inputs.signals = vec![signal(1, "2020-01-03", "large")]; // a Friday
        let st = strategy(3, 5);
        let w = Window {
            start: d("2020-01-01"),
            end: d("2020-02-28"),
        };
        let (trades, _) = select_trades(&inputs, &st, &w);
        assert_eq!(trades[0].entry, d("2020-01-07"));
        // A signal known on a Saturday enters on Monday.
        let mut inputs2 = inputs.clone();
        inputs2.prices.insert(1, series("2020-01-01", &[10.0; 12]));
        inputs2.signals = vec![signal(1, "2020-01-04", "large")];
        let (t2, _) = select_trades(&inputs2, &st, &w);
        assert_eq!(t2[0].entry, d("2020-01-06"));
    }

    #[test]
    fn delisting_scenarios_use_the_hand_computed_numbers() {
        let mut inputs = Inputs::default();
        inputs.spy = flat_spy(60);
        // Issuer 1: series ends 3 days after entry; a delisting filing explains it.
        inputs.prices.insert(
            1,
            series("2020-01-01", &[10.0, 10.0, 10.0, 10.0, 8.0, 8.0, 5.0]),
        );
        inputs.delistings.insert(1, vec![d("2020-01-10")]);
        // Issuer 2: no series at all, a delisting filing inside the hold.
        inputs.delistings.insert(2, vec![d("2020-01-20")]);
        // Issuer 3: no series, no filing: unpriceable. Issuer 4: series ends, no filing.
        inputs
            .prices
            .insert(4, series("2020-01-01", &[10.0, 10.0, 10.0, 10.0, 9.0]));
        inputs.signals = vec![
            signal(1, "2020-01-03", "large"),
            signal(2, "2020-01-03", "large"),
            signal(3, "2020-01-03", "large"),
            signal(4, "2020-01-03", "large"),
        ];
        let st = strategy(10, 4);
        let w = Window {
            start: d("2020-01-01"),
            end: d("2020-03-31"),
        };
        let (trades, counts) = select_trades(&inputs, &st, &w);
        assert_eq!(trades.len(), 2);
        let t = counts.total();
        assert_eq!((t.scenario, t.unpriceable, t.series_ended), (2, 1, 1));
        for scn in [-1.0, -0.3] {
            let mut c = counts.clone();
            let r = simulate(&inputs, &st, &trades, &w, scn, &mut c);
            assert_eq!(r.closed.len(), 2);
            let one = r.closed.iter().find(|x| x.issuer == 1).unwrap();
            let two = r.closed.iter().find(|x| x.issuer == 2).unwrap();
            // Issuer 1 entered at 10 (index 3) and ended at 5 (index 6): x0.5 then the scenario.
            assert!((one.net_return - (0.5 * (1.0 + scn) - 1.0)).abs() < 1e-12);
            // Issuer 2 is held flat, then takes the scenario.
            assert!((two.net_return - scn).abs() < 1e-12);
        }
        // Zero scenario: the delisted-with-series position keeps its last close.
        let mut c = counts.clone();
        let r = simulate(&inputs, &st, &trades, &w, 0.0, &mut c);
        let one = r.closed.iter().find(|x| x.issuer == 1).unwrap();
        assert!((one.net_return - (0.5 - 1.0)).abs() < 1e-12);
    }

    #[test]
    fn a_hold_that_is_not_complete_in_the_window_is_too_recent() {
        let mut inputs = Inputs::default();
        inputs.spy = flat_spy(60);
        inputs.prices.insert(1, series("2020-01-01", &[10.0; 40]));
        inputs.signals = vec![signal(1, "2020-01-03", "large")];
        let st = strategy(20, 5);
        let w = Window {
            start: d("2020-01-01"),
            end: d("2020-01-20"),
        };
        let (trades, counts) = select_trades(&inputs, &st, &w);
        assert!(trades.is_empty());
        assert_eq!(counts.total().too_recent, 1);
    }

    #[test]
    fn period_returns_chain_to_the_total() {
        let dates: Vec<Date> = [
            "2020-01-02",
            "2020-01-31",
            "2020-02-14",
            "2020-02-28",
            "2020-03-02",
        ]
        .iter()
        .map(|s| d(s))
        .collect();
        let v = [100.0, 110.0, 121.0, 99.0, 120.0];
        let m = period_returns(&dates, &v, month_key);
        assert_eq!(m.len(), 3);
        assert!((m[0].1 - 0.10).abs() < 1e-12);
        assert!((m[1].1 - (99.0 / 110.0 - 1.0)).abs() < 1e-12);
        let total: f64 = m.iter().map(|x| 1.0 + x.1).product();
        assert!((total - 1.2).abs() < 1e-12);
    }

    #[test]
    fn period_returns_survives_zero_equity_without_nan() {
        let dates: Vec<Date> = ["2020-01-02", "2020-01-31", "2020-02-28"]
            .iter()
            .map(|s| d(s))
            .collect();
        let v = [100.0, 0.0, 0.0];
        let m = period_returns(&dates, &v, month_key);
        assert_eq!(m.len(), 2);
        assert!((m[0].1 - (-1.0)).abs() < 1e-12);
        assert!(m[1].1.is_finite());
    }

    #[test]
    fn combine_requires_all_families_excludes_self_and_does_not_inflate_selected() {
        let mut inputs = Inputs::default();
        inputs.spy = flat_spy(60);
        inputs.prices.insert(1, series("2020-01-01", &[10.0; 60]));
        inputs.prices.insert(2, series("2020-01-01", &[10.0; 60]));
        let mut s1 = signal(1, "2020-01-03", "large");
        s1.reference = "p1".into();
        let mut s2 = signal(2, "2020-01-03", "large");
        s2.reference = "p2".into();
        let mut aux_a = signal(2, "2020-01-02", "large");
        aux_a.family = "activist.new_13d".into();
        aux_a.reference = "a2".into();
        let mut aux_b = signal(2, "2020-01-01", "large");
        aux_b.family = "f13.new_position".into();
        aux_b.reference = "b2".into();
        inputs.signals = vec![s1, s2, aux_a, aux_b];

        let mut st = strategy(5, 5);
        st.combine = Some(crate::strategy::Combine {
            require_families: vec!["activist.new_13d".into(), "f13.new_position".into()],
            within_days: 10,
            min_count: 2,
        });
        let w = Window {
            start: d("2020-01-01"),
            end: d("2020-02-20"),
        };
        let (trades, counts) = select_trades(&inputs, &st, &w);
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].issuer, 2);
        let t = counts.total();
        assert_eq!(t.signals, 2);
        assert_eq!(t.combined_out, 1);
        assert_eq!(t.selected, 1);
    }
}
