//! JSON for the personal Strategy Lab (`/v1/lab*`, ADR 0018). Local use only:
//! the lab is never part of alerts, the digest, the extension or the event
//! feed. Aggregates and the strategy's own definition; no per-trade prices.

use super::json::opt_str;
use oe_alerts::render::{json_number, json_string};
use oe_store::lab::{DevRunSummary, StoredRun, StrategyRow};
use oe_store::lab_recommend::{Recommendations, SENTENCE};

fn run_json(r: &Option<StoredRun>) -> String {
    match r {
        None => "null".into(),
        Some(r) => format!(
            "{{\"run_id\":{},\"run_at\":{},\"price_end\":{},\"window_start\":{},\"window_end\":{},\"is_holdout\":{},\"trial_number\":{},\"result\":{}}}",
            r.run_id,
            json_string(&r.run_at),
            json_string(&r.price_end),
            json_string(&r.window_start),
            json_string(&r.window_end),
            r.is_holdout,
            r.trial_number.map_or("null".to_string(), |n| n.to_string()),
            r.result
        ),
    }
}

pub(crate) struct StrategyLine<'a> {
    pub row: &'a StrategyRow,
    pub tier: &'static str,
    pub family: String,
    /// Headline figures of the latest development run, extracted in SQL.
    pub dev: Option<&'a DevRunSummary>,
}

/// Serialises a pre-extracted `DevRunSummary` into the `/v1/lab` `development`
/// object without parsing the full multi-megabyte backtest JSONB blob.
pub(crate) fn dev_summary_json(d: &DevRunSummary) -> String {
    format!(
        "{{\"window_start\":{},\"window_end\":{},\"ann_return\":{},\"spy_ann_return\":{},\"trades\":{},\"excess_placebo\":{{\"mean\":{},\"lo\":{},\"hi\":{}}}}}",
        opt_str(d.window_start.as_deref()),
        opt_str(d.window_end.as_deref()),
        json_number(d.ann_return),
        json_number(d.spy_ann_return),
        json_number(d.trades),
        json_number(d.excess_mean),
        json_number(d.excess_lo),
        json_number(d.excess_hi),
    )
}

/// The headline figures of a stored result: `{window_start, window_end,
/// ann_return, spy_ann_return, trades, excess_placebo: {mean, lo, hi}}`.
#[cfg(test)]
pub(crate) fn run_summary(result: &str) -> String {
    use oe_edgar::json::{parse, Json};
    let Ok(j) = parse(result) else {
        return "null".into();
    };
    let num = |path: &[&str]| -> String {
        let mut cur: &Json = &j;
        for k in path {
            match cur.get(k) {
                Some(n) => cur = n,
                None => return "null".into(),
            }
        }
        json_number(cur.as_f64())
    };
    let text = |path: &[&str]| -> String {
        let mut cur: &Json = &j;
        for k in path {
            match cur.get(k) {
                Some(n) => cur = n,
                None => return "null".into(),
            }
        }
        match cur {
            Json::String(s) => json_string(s),
            _ => "null".into(),
        }
    };
    format!(
        "{{\"window_start\":{},\"window_end\":{},\"ann_return\":{},\"spy_ann_return\":{},\"trades\":{},\"excess_placebo\":{{\"mean\":{},\"lo\":{},\"hi\":{}}}}}",
        text(&["window", "start"]),
        text(&["window", "end"]),
        num(&["headline", "ann_return"]),
        num(&["spy", "ann_return"]),
        num(&["headline", "trades"]),
        num(&["excess_placebo", "mean"]),
        num(&["excess_placebo", "lo"]),
        num(&["excess_placebo", "hi"]),
    )
}

pub(crate) fn lab_json(
    price_end: Option<&str>,
    trials: i64,
    looks: i64,
    worn_after: i64,
    lines: &[StrategyLine],
) -> String {
    let items: Vec<String> = lines
        .iter()
        .map(|l| {
            format!(
                "{{\"hash\":{},\"name\":{},\"family\":{},\"tier\":{},\"dev_runs\":{},\"holdout_looked\":{},\"frozen\":{},\"created_at\":{},\"development\":{}}}",
                json_string(&l.row.hash),
                json_string(&l.row.name),
                json_string(&l.family),
                json_string(l.tier),
                l.row.dev_runs,
                l.row.holdout_runs > 0,
                l.row.frozen,
                json_string(&l.row.created_at),
                l.dev
                    .map_or_else(|| "null".to_string(), dev_summary_json)
            )
        })
        .collect();
    format!(
        "{{\"caveat\":{},\"price_end\":{},\"trials\":{trials},\"holdout_looks\":{looks},\"worn_after_looks\":{worn_after},\"strategies\":[{}]}}",
        json_string(SENTENCE),
        opt_str(price_end),
        items.join(",")
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn strategy_json(
    row: &StrategyRow,
    tier: &str,
    dev: &Option<StoredRun>,
    holdout: &Option<StoredRun>,
    paper_rows: usize,
    chain_problems: &[String],
) -> String {
    let problems: Vec<String> = chain_problems.iter().map(|p| json_string(p)).collect();
    format!(
        "{{\"caveat\":{},\"hash\":{},\"name\":{},\"tier\":{},\"frozen\":{},\"definition\":{},\"development\":{},\"holdout\":{},\"paper_rows\":{paper_rows},\"chain_problems\":[{}]}}",
        json_string(SENTENCE),
        json_string(&row.hash),
        json_string(&row.name),
        json_string(tier),
        row.frozen,
        row.json.trim(),
        run_json(dev),
        run_json(holdout),
        problems.join(",")
    )
}

pub(crate) fn recommendations_json(r: &Recommendations) -> String {
    let rows: Vec<String> = r
        .rows
        .iter()
        .map(|x| {
            let picks: Vec<String> = x
                .picks
                .iter()
                .map(|p| {
                    format!(
                        "{{\"strategy\":{},\"hash\":{},\"tier\":{},\"family\":{},\"known_on\":{},\"receipt\":{},\"rank_value\":{},\"last_close\":{},\"change_since_entry\":{},\"excess_lo\":{},\"excess_mean\":{},\"excess_hi\":{},\"deflated_sharpe\":{},\"from_holdout\":{},\"forward\":{},\"frozen\":{}}}",
                        json_string(&p.strategy),
                        json_string(&p.hash),
                        json_string(p.tier.code()),
                        json_string(&p.family),
                        json_string(&p.known_on),
                        json_string(&p.receipt),
                        json_number(Some(p.rank_value)),
                        json_number(Some(p.last_close)),
                        json_number(p.change_since_entry),
                        json_number(p.excess_lo),
                        json_number(p.excess_mean),
                        json_number(p.excess_hi),
                        json_number(p.deflated_sharpe),
                        p.from_holdout,
                        opt_str(p.forward.as_deref()),
                        p.frozen
                    )
                })
                .collect();
            let against: Vec<String> = x
                .against
                .iter()
                .map(|f| {
                    format!(
                        "{{\"severity\":{},\"text\":{}}}",
                        json_string(f.severity),
                        json_string(&f.text)
                    )
                })
                .collect();
            let evidence: Vec<String> = x.evidence.iter().map(|e| json_string(e)).collect();
            format!(
                "{{\"issuer_cik\":{},\"name\":{},\"ticker\":{},\"best_tier\":{},\"serious\":{},\"picks\":[{}],\"evidence\":[{}],\"against\":[{}]}}",
                x.issuer_cik,
                opt_str(x.name.as_deref()),
                opt_str(x.ticker.as_deref()),
                json_string(x.best_tier.code()),
                x.serious,
                picks.join(","),
                evidence.join(","),
                against.join(",")
            )
        })
        .collect();
    let caveats: Vec<String> = r.caveats.iter().map(|c| json_string(c)).collect();
    format!(
        "{{\"as_of\":{},\"price_end\":{},\"price_age_days\":{},\"stale\":{},\"heading\":{},\"sentence\":{},\"frozen_strategies\":{},\"trials\":{},\"holdout_looks\":{},\"rows\":[{}],\"caveats\":[{}]}}",
        json_string(&r.as_of),
        json_string(&r.price_end),
        r.price_age_days,
        r.stale,
        json_string(&r.heading),
        json_string(r.sentence),
        r.frozen_strategies,
        r.trials,
        r.holdout_looks,
        rows.join(","),
        caveats.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_summary_reads_the_headline_figures() {
        let s = run_summary(
            r#"{"window":{"start":"2016-01-01","end":"2024-12-13"},"headline":{"ann_return":0.05,"trades":340},"spy":{"ann_return":0.15},"excess_placebo":{"mean":0.01,"lo":-0.05,"hi":0.14}}"#,
        );
        let v = oe_edgar::json::parse(&s).expect("valid json");
        assert_eq!(v.get("trades").and_then(|x| x.as_f64()), Some(340.0));
        assert!(s.contains("\"lo\":-0.05"));
        assert_eq!(run_summary("not json"), "null");
    }

    #[test]
    fn recommendations_json_is_valid_json_and_keeps_the_caveat() {
        let r = Recommendations {
            as_of: "2025-03-27".into(),
            price_end: "2025-03-31".into(),
            price_age_days: 1,
            stale: false,
            heading: "Heading \"quoted\"".into(),
            sentence: SENTENCE,
            frozen_strategies: 0,
            trials: 4,
            holdout_looks: 0,
            rows: Vec::new(),
            caveats: vec!["line\nbreak".into()],
        };
        let text = recommendations_json(&r);
        let v = oe_edgar::json::parse(&text).expect("valid json");
        assert!(matches!(v, oe_edgar::json::Json::Object(_)));
        assert!(text.contains("does not know your finances"));
    }
}
