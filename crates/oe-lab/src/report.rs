//! A backtest result as JSON (stored in `lab_run.result`, served by the API)
//! and the evidence tier a result earns (`lab/method.v1.md` section 4).

use crate::backtest::{Backtest, Metrics, ScenarioResult};
use crate::sim::YearCounts;
use crate::stats::TrialStats;
use std::fmt::Write;

fn n(x: f64) -> String {
    if x.is_finite() {
        // Enough digits to redraw a chart, few enough to keep the JSON small.
        let s = format!("{x:.6}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s.is_empty() || s == "-" || s == "-0" {
            "0".into()
        } else {
            s.into()
        }
    } else {
        "null".into()
    }
}

fn s(x: &str) -> String {
    let mut o = String::from("\"");
    for c in x.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn list(xs: &[f64]) -> String {
    let parts: Vec<String> = xs.iter().map(|x| n(*x)).collect();
    format!("[{}]", parts.join(","))
}

fn metrics_json(m: &Metrics, extra: &str) -> String {
    format!(
        "{{{extra}\"total_return\":{},\"ann_return\":{},\"volatility\":{},\"sharpe\":{},\"max_drawdown\":{},\"hit_rate\":{},\"trades\":{},\"avg_positions\":{},\"turnover\":{},\"months_flat\":{},\"months\":{},\"top1_profit_share\":{},\"top5_profit_share\":{}}}",
        n(m.total_return),
        n(m.ann_return),
        n(m.volatility),
        n(m.sharpe),
        n(m.max_drawdown),
        n(m.hit_rate),
        m.trades,
        n(m.avg_positions),
        n(m.turnover),
        m.months_flat,
        m.months,
        n(m.top1_profit_share),
        n(m.top5_profit_share)
    )
}

fn scenario_json(r: &ScenarioResult) -> String {
    metrics_json(
        &r.metrics,
        &format!(
            "\"scenario\":{},\"excess_vs_spy_ann\":{},",
            n(r.scenario),
            n(r.excess_vs_spy_ann)
        ),
    )
}

fn counts_json(c: &YearCounts) -> String {
    format!(
        "{{\"signals\":{},\"selected\":{},\"combined_out\":{},\"unpriceable\":{},\"no_entry\":{},\"universe\":{},\"no_volume\":{},\"series_ended\":{},\"too_recent\":{},\"scenario\":{},\"no_slot\":{},\"already_held\":{},\"month_limit\":{},\"entered\":{}}}",
        c.signals, c.selected, c.combined_out, c.unpriceable, c.no_entry, c.universe, c.no_volume,
        c.series_ended, c.too_recent, c.scenario, c.no_slot, c.already_held, c.month_limit, c.entered
    )
}

/// The whole result as one JSON object.
pub fn result_json(b: &Backtest, trials: TrialStats) -> String {
    let mut o = String::with_capacity(1 << 16);
    let _ = write!(
        o,
        "{{\"hash\":{},\"window\":{{\"start\":{},\"end\":{}}},\"headline_scenario\":{},",
        s(&b.hash),
        s(&b.window.start.to_string()),
        s(&b.window.end.to_string()),
        n(b.headline.scenario)
    );
    let sc: Vec<String> = b.scenarios.iter().map(scenario_json).collect();
    let _ = write!(o, "\"scenarios\":[{}],", sc.join(","));
    let _ = write!(
        o,
        "\"headline\":{},\"spy\":{{\"ann_return\":{},\"total_return\":{}}},",
        scenario_json(&b.headline),
        n(b.spy_ann),
        n(b.spy_total)
    );
    let _ = write!(
        o,
        "\"placebo\":{{\"draws\":{},\"median_ann\":{},\"p05_ann\":{},\"p95_ann\":{},\"dropped_share\":{}}},",
        b.placebo.draws,
        n(b.placebo.median_ann),
        n(b.placebo.p05_ann),
        n(b.placebo.p95_ann),
        n(b.placebo.dropped_share)
    );
    let _ = write!(
        o,
        "\"excess_spy\":{{\"mean\":{},\"lo\":{},\"hi\":{}}},\"excess_placebo\":{{\"mean\":{},\"lo\":{},\"hi\":{}}},",
        n(b.excess_spy.mean),
        n(b.excess_spy.lo),
        n(b.excess_spy.hi),
        n(b.excess_placebo.mean),
        n(b.excess_placebo.lo),
        n(b.excess_placebo.hi)
    );
    let _ = write!(
        o,
        "\"sharpe_monthly\":{},\"deflated_sharpe\":{},\"trials\":{{\"n\":{},\"sr_variance\":{}}},\"fragile_to_delistings\":{},\"unpriceable_share\":{},",
        n(b.sharpe_monthly),
        n(b.deflated_sharpe),
        trials.n,
        n(trials.sr_variance),
        b.fragile_to_delistings,
        n(b.unpriceable_share)
    );
    let py: Vec<String> = b
        .per_year
        .iter()
        .map(|y| {
            format!(
                "{{\"year\":{},\"strategy\":{},\"spy\":{},\"placebo\":{},\"avg_positions\":{}}}",
                y.year,
                n(y.strategy),
                n(y.spy),
                n(y.placebo),
                n(y.avg_positions)
            )
        })
        .collect();
    let _ = write!(o, "\"per_year\":[{}],", py.join(","));
    let by_year: Vec<String> = b
        .counts
        .by_year
        .iter()
        .map(|(y, c)| format!("\"{y}\":{}", counts_json(c)))
        .collect();
    let _ = write!(
        o,
        "\"counts\":{{\"total\":{},\"by_year\":{{{}}}}},",
        counts_json(&b.counts.total()),
        by_year.join(",")
    );
    let dates: Vec<String> = b.curves.dates.iter().map(|d| s(&d.to_string())).collect();
    let _ = write!(
        o,
        "\"curves\":{{\"dates\":[{}],\"strategy\":{},\"spy\":{},\"placebo_p05\":{},\"placebo_median\":{},\"placebo_p95\":{}}},",
        dates.join(","),
        list(&b.curves.strategy),
        list(&b.curves.spy),
        list(&b.curves.placebo_p05),
        list(&b.curves.placebo_median),
        list(&b.curves.placebo_p95)
    );
    let tr: Vec<String> = b
        .closed
        .iter()
        .map(|c| {
            format!(
                "{{\"issuer_cik\":{},\"known_on\":{},\"entry\":{},\"exit\":{},\"band\":{},\"scenario\":{},\"ref\":{},\"net_return\":{},\"pnl\":{}}}",
                c.issuer,
                s(&c.known_on.to_string()),
                s(&c.entry.to_string()),
                s(&c.exit.to_string()),
                s(c.band.name()),
                c.scenario,
                s(&c.reference),
                n(c.net_return),
                n(c.pnl)
            )
        })
        .collect();
    let _ = write!(o, "\"trades\":[{}]}}", tr.join(","));
    o
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// Written, not backtested.
    T0,
    /// Development window run.
    T1,
    /// One holdout look passed.
    T2,
    /// Twelve months of forward paper trading passed.
    T3,
    /// Failed its holdout look or forward test, or retired by the user.
    Retired,
}

impl Tier {
    pub fn code(self) -> &'static str {
        match self {
            Tier::T0 => "T0",
            Tier::T1 => "T1",
            Tier::T2 => "T2",
            Tier::T3 => "T3",
            Tier::Retired => "retired",
        }
    }
}

/// What the tier rules read from a backtest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Evidence {
    /// Lower end of the 95% bootstrap range of annualised excess vs placebo
    /// under the -30% scenario.
    pub excess_placebo_lo: f64,
    pub excess_placebo_mean: f64,
    pub deflated_sharpe: f64,
    pub unpriceable_share: f64,
}

/// Forward paper-trading record of a frozen strategy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Forward {
    pub months: f64,
    pub closed_positions: usize,
    pub excess_placebo_lo: f64,
    pub excess_placebo_mean: f64,
}

pub const MAX_UNPRICEABLE_SHARE: f64 = 0.40;
pub const MIN_DEFLATED_SHARPE: f64 = 0.95;
pub const FORWARD_MIN_MONTHS: f64 = 12.0;
pub const FORWARD_MIN_POSITIONS: usize = 30;

/// Does a holdout result earn T2?
pub fn passes_holdout(e: &Evidence) -> bool {
    e.excess_placebo_lo > 0.0
        && e.excess_placebo_mean > 0.0
        && e.deflated_sharpe >= MIN_DEFLATED_SHARPE
        && e.unpriceable_share <= MAX_UNPRICEABLE_SHARE
}

/// The tier of a strategy from its records. `retired` is the user's call.
pub fn evidence_tier(
    development: Option<&Evidence>,
    holdout: Option<&Evidence>,
    frozen: bool,
    forward: Option<&Forward>,
    retired: bool,
) -> Tier {
    if retired {
        return Tier::Retired;
    }
    let Some(_dev) = development else {
        return Tier::T0;
    };
    let Some(h) = holdout else {
        return Tier::T1;
    };
    if !passes_holdout(h) {
        return Tier::Retired;
    }
    if frozen {
        if let Some(f) = forward {
            if f.months >= FORWARD_MIN_MONTHS && f.closed_positions >= FORWARD_MIN_POSITIONS {
                return if f.excess_placebo_lo > 0.0 && f.excess_placebo_mean > 0.0 {
                    Tier::T3
                } else {
                    Tier::Retired
                };
            }
        }
    }
    Tier::T2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(lo: f64, dsr: f64, unp: f64) -> Evidence {
        Evidence {
            excess_placebo_lo: lo,
            excess_placebo_mean: lo + 0.02,
            deflated_sharpe: dsr,
            unpriceable_share: unp,
        }
    }

    #[test]
    fn tiers_follow_the_method() {
        let dev = ev(0.01, 0.5, 0.1);
        assert_eq!(evidence_tier(None, None, false, None, false), Tier::T0);
        assert_eq!(
            evidence_tier(Some(&dev), None, false, None, false),
            Tier::T1
        );
        // Holdout passed.
        let good = ev(0.01, 0.97, 0.2);
        assert_eq!(
            evidence_tier(Some(&dev), Some(&good), false, None, false),
            Tier::T2
        );
        // Each way to fail the one look retires the strategy.
        for bad in [
            ev(-0.01, 0.97, 0.2),
            ev(0.01, 0.9, 0.2),
            ev(0.01, 0.97, 0.5),
        ] {
            assert_eq!(
                evidence_tier(Some(&dev), Some(&bad), false, None, false),
                Tier::Retired
            );
        }
        // Forward record: needs 12 months and 30 positions.
        let short = Forward {
            months: 8.0,
            closed_positions: 40,
            excess_placebo_lo: 0.05,
            excess_placebo_mean: 0.07,
        };
        assert_eq!(
            evidence_tier(Some(&dev), Some(&good), true, Some(&short), false),
            Tier::T2
        );
        let few = Forward {
            months: 14.0,
            closed_positions: 12,
            excess_placebo_lo: 0.05,
            excess_placebo_mean: 0.07,
        };
        assert_eq!(
            evidence_tier(Some(&dev), Some(&good), true, Some(&few), false),
            Tier::T2
        );
        let ok = Forward {
            months: 14.0,
            closed_positions: 40,
            excess_placebo_lo: 0.01,
            excess_placebo_mean: 0.03,
        };
        assert_eq!(
            evidence_tier(Some(&dev), Some(&good), true, Some(&ok), false),
            Tier::T3
        );
        let lost = Forward {
            months: 14.0,
            closed_positions: 40,
            excess_placebo_lo: -0.02,
            excess_placebo_mean: 0.01,
        };
        assert_eq!(
            evidence_tier(Some(&dev), Some(&good), true, Some(&lost), false),
            Tier::Retired
        );
        assert_eq!(
            evidence_tier(Some(&dev), Some(&good), true, Some(&ok), true),
            Tier::Retired
        );
        // Not frozen: forward is ignored.
        assert_eq!(
            evidence_tier(Some(&dev), Some(&good), false, Some(&ok), false),
            Tier::T2
        );
    }

    #[test]
    fn numbers_are_compact_and_safe() {
        assert_eq!(n(0.1234567891), "0.123457");
        assert_eq!(n(1.0), "1");
        assert_eq!(n(f64::NAN), "null");
        assert_eq!(n(-0.0000001), "0");
        assert_eq!(s("a\"b"), "\"a\\\"b\"");
    }
}
