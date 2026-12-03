//! `oe fund-events` and shared helpers for Form 13F fund-position events
//! (`fund.new_position@1`, `fund.exit@1`, `fund.big_change@1`) and registry
//! investor enrichment across all alerts (Phase 2 P9).

use oe_alerts::watchlist::Watchlist;
use oe_alerts::{convert, render, Alert};
use oe_core::{Cik, Date};
use oe_events::{detect_fund_positions, FundPositionChange, FundPositionEvent, FundPositionParams};
use oe_store::{
    f13_position_changes, identity_key_for_alert, investor_ciks, latest_complete_period,
    resolve_identities, resolve_investor, Client, F13ChangeRow, F13EventScope,
};
use std::collections::HashSet;

/// Quarterly 13F data sets arrive weeks after `filed_on`, so `oe alerts --db`
/// anchors `fund.*` delivery freshness to `f13_data_set.loaded_at` for filings
/// whose `known_on` falls within this many days of today (covering the quarter,
/// the 45-day filing window, and SEC publication lag, without flooding when
/// older years are backfilled).
pub const FUND_RECENCY_DAYS: i32 = 150;

fn parse_date(s: &str) -> Option<Date> {
    s.parse().ok()
}

pub fn to_change(r: F13ChangeRow) -> Option<FundPositionChange> {
    Some(FundPositionChange {
        filer_cik: Cik(r.filer_cik as u64),
        filer_name: r.filer_name,
        investor_id: r.investor_id,
        issuer_cik: Cik(r.issuer_cik as u64),
        issuer_name: r.issuer_name,
        ticker: r.ticker,
        period: parse_date(&r.period)?,
        prev_period: parse_date(&r.prev_period)?,
        known_on: parse_date(&r.known_on)?,
        loaded_on: parse_date(&r.loaded_on),
        accession: r.accession,
        amendment_accessions: r.amendment_accessions,
        prev_accession: r.prev_accession,
        prev_amendment_accessions: r.prev_amendment_accessions,
        shares_before: r.shares_before,
        shares_after: r.shares_after,
        value_before: r.value_before,
        value_after: r.value_after,
        portfolio_before: r.portfolio_before,
        portfolio_after: r.portfolio_after,
        positions_before: r.positions_before,
        positions_after: r.positions_after,
        included_managers_changed: r.included_managers_changed,
        shares_outstanding_before: r.shares_outstanding_before,
        shares_outstanding_after: r.shares_outstanding_after,
        multi_class: r.multi_class,
        company_holders_before: r.company_holders_before,
        company_holders_after: r.company_holders_after,
        company_both_holders_before: r.company_both_holders_before,
        company_both_holders_after: r.company_both_holders_after,
        company_new_holders: r.company_new_holders,
        company_exited_holders: r.company_exited_holders,
        split_factor: r.split_factor,
        market_price_ratio: r.market_price_ratio,
    })
}

/// Runs the three `fund.*@1` rules over PostgreSQL 13F positions matching `scope`.
pub fn fund_position_events(
    client: &mut Client,
    scope: &F13EventScope,
    params: &FundPositionParams,
) -> Result<Vec<FundPositionEvent>, String> {
    let rows = f13_position_changes(client, scope).map_err(|e| e.to_string())?;
    let changes: Vec<FundPositionChange> = rows.into_iter().filter_map(to_change).collect();
    Ok(detect_fund_positions(&changes, params))
}

/// Populates `person.investor_id` on every alert from the registry `identity`
/// table in one batched query (never guessing ids not present in the registry).
pub fn enrich_alert_investors(client: &mut Client, alerts: &mut [Alert]) -> Result<usize, String> {
    let mut keys: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for a in alerts.iter() {
        let issuer = a.issuer_cik.map(|c| c.0);
        for p in &a.people {
            if p.investor_id.is_some() {
                continue;
            }
            if let Some(k) = identity_key_for_alert(a.rule_id, issuer, p.cik.map(|c| c.0), &p.name)
            {
                if seen.insert(k.clone()) {
                    keys.push(k);
                }
            }
        }
    }
    if keys.is_empty() {
        return Ok(0);
    }
    let resolved = resolve_identities(client, &keys).map_err(|e| e.to_string())?;
    let mut filled = 0usize;
    for a in alerts.iter_mut() {
        let issuer = a.issuer_cik.map(|c| c.0);
        for p in &mut a.people {
            if p.investor_id.is_some() {
                continue;
            }
            if let Some(k) = identity_key_for_alert(a.rule_id, issuer, p.cik.map(|c| c.0), &p.name)
            {
                if let Some(inv) = resolved.get(&k) {
                    p.investor_id = Some(inv.clone());
                    filled += 1;
                }
            }
        }
    }
    Ok(filled)
}

/// Canonicalizes `investor` entries in `watchlist` via `investor_redirect` and
/// `identity`, warning on stderr for ids not present in the registry.
pub fn resolve_watchlist_investors(
    client: &mut Client,
    watchlist: &mut Watchlist,
) -> Result<(), String> {
    let mut out = Vec::with_capacity(watchlist.investors.len());
    for raw in &watchlist.investors {
        match resolve_investor(client, raw).map_err(|e| e.to_string())? {
            Some((canonical, Some(old))) => {
                eprintln!("watchlist: investor {old} redirected to {canonical}");
                if !out.contains(&canonical) {
                    out.push(canonical);
                }
                if old.starts_with("inv:cik:") && !out.contains(&old) {
                    out.push(old);
                }
            }
            Some((canonical, None)) => {
                if !out.contains(&canonical) {
                    out.push(canonical);
                }
            }
            None => {
                eprintln!(
                    "watchlist warning: investor {raw:?} is not in the registry (run `oe registry-build` or check the id)"
                );
                if !out.contains(raw) {
                    out.push(raw.clone());
                }
            }
        }
    }
    watchlist.investors = out;
    Ok(())
}

/// Builds 13F alerts for `oe alerts` (either recent/newly-loaded for normal
/// runs, or `filed_since` for explicit `--today` / `--max-age` replays).
pub fn alerts_from_db(
    today: Date,
    max_age_days: i32,
    use_loaded_freshness: bool,
) -> Result<(Vec<Alert>, String), String> {
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "--f13 / --db needs DATABASE_URL (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let params = FundPositionParams::default();
    let scope = if use_loaded_freshness {
        F13EventScope {
            periods: None,
            filers: None,
            filed_since: Some(today.add_days(-FUND_RECENCY_DAYS).to_string()),
            loaded_since: Some(today.add_days(-max_age_days).to_string()),
            min_value_usd: params.min_value_usd,
        }
    } else {
        F13EventScope {
            periods: None,
            filers: None,
            filed_since: Some(today.add_days(-max_age_days).to_string()),
            loaded_since: None,
            min_value_usd: params.min_value_usd,
        }
    };
    let events = fund_position_events(&mut client, &scope, &params)?;
    let alerts: Vec<Alert> = events
        .iter()
        .map(|e| {
            let mut a = convert::fund_position(e);
            if use_loaded_freshness && e.known_on.days_until(today) <= FUND_RECENCY_DAYS {
                a.fresh_on = e.loaded_on;
            }
            a
        })
        .collect();
    let note = format!("Form 13F: {} fund-position event(s)", alerts.len());
    Ok((alerts, note))
}

#[derive(Debug, Default, PartialEq)]
struct FundEventsArgs {
    period: Option<String>,
    investor: Option<String>,
    cik: Option<i64>,
    min_value: Option<f64>,
    min_weight: Option<f64>,
    limit: usize,
}

fn parse_args(argv: &[String]) -> Result<FundEventsArgs, String> {
    let mut a = FundEventsArgs {
        limit: 50,
        ..Default::default()
    };
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--period" => {
                let s = it
                    .next()
                    .ok_or("--period needs a quarter end such as 2026-06-30")?;
                super::args::date(s, "2026-06-30")?;
                a.period = Some(s.clone());
            }
            "--investor" => {
                let s = it
                    .next()
                    .ok_or("--investor needs an id such as inv:cik:1067983")?;
                a.investor = Some(s.clone());
            }
            "--cik" => {
                let s = it.next().ok_or("--cik needs a manager CIK number")?;
                let c: i64 = s
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("{s:?} is not a positive CIK number"))?;
                a.cik = Some(c);
            }
            "--min-value" => {
                a.min_value = Some(super::args::value(
                    &mut it,
                    "--min-value",
                    "a dollar amount",
                    |v: &f64| v.is_finite() && *v >= 0.0,
                )?);
            }
            "--min-weight" => {
                a.min_weight = Some(super::args::value(
                    &mut it,
                    "--min-weight",
                    "a percentage such as 1.0",
                    |v: &f64| v.is_finite() && *v >= 0.0,
                )?);
            }
            "--limit" => {
                a.limit = super::args::value(&mut it, "--limit", "a positive number", |n| *n > 0)?;
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    Ok(a)
}

/// `oe fund-events [--period YYYY-MM-DD] [--investor <id>] [--cik <n>] [--min-value <usd>] [--min-weight <pct>] [--limit <n>]`
pub fn cmd(argv: &[String]) -> Result<(), String> {
    let a = parse_args(argv)?;
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;

    let mut params = FundPositionParams::default();
    if let Some(v) = a.min_value {
        params.min_value_usd = v;
    }
    if let Some(w) = a.min_weight {
        params.min_portfolio_pct = w;
    }

    let filers = match (&a.investor, a.cik) {
        (Some(inv), _) => match investor_ciks(&mut client, inv).map_err(|e| e.to_string())? {
            Some((_, ciks)) if !ciks.is_empty() => Some(ciks),
            Some((id, _)) => {
                println!("investor {id} has no SEC CIK linked in the registry");
                return Ok(());
            }
            None => return Err(format!("investor {inv:?} not found in the registry")),
        },
        (None, Some(c)) => Some(vec![c]),
        (None, None) => None,
    };

    // Default to the latest complete quarter when no period or manager filter is given.
    let periods = match a.period {
        Some(p) => Some(vec![p]),
        None if filers.is_none() => latest_complete_period(&mut client)
            .map_err(|e| e.to_string())?
            .map(|p| vec![p]),
        None => None,
    };

    let scope = F13EventScope {
        periods: periods.clone(),
        filers,
        filed_since: None,
        loaded_since: None,
        min_value_usd: params.min_value_usd,
    };
    let mut events = fund_position_events(&mut client, &scope, &params)?;
    events.sort_by(|x, y| {
        y.known_on
            .cmp(&x.known_on)
            .then_with(|| {
                y.amount_usd
                    .partial_cmp(&x.amount_usd)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| x.filer_cik.cmp(&y.filer_cik))
            .then_with(|| x.issuer_cik.cmp(&y.issuer_cik))
    });
    let total = events.len();
    let mut by_rule: std::collections::BTreeMap<&str, usize> = Default::default();
    for e in &events {
        *by_rule.entry(e.rule_id).or_default() += 1;
    }
    let breakdown: Vec<String> = by_rule.iter().map(|(r, n)| format!("{r} {n}")).collect();
    println!(
        "{total} fund-position event(s){}{}",
        periods
            .as_ref()
            .map_or(String::new(), |p| format!(" for {}", p.join(", "))),
        if breakdown.is_empty() {
            String::new()
        } else {
            format!(" ({})", breakdown.join(", "))
        }
    );
    for e in events.iter().take(a.limit) {
        let al = convert::fund_position(e);
        println!("\n{}", render::text(&al).trim_end());
    }
    if total > a.limit {
        println!(
            "\n... showing {} of {total} (use --limit to see more)",
            a.limit
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(list: &[&str]) -> Vec<String> {
        list.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_fund_events_args() {
        let a = parse_args(&s(&[
            "--period",
            "2026-06-30",
            "--investor",
            "inv:cik:1067983",
            "--min-value",
            "50000000",
            "--min-weight",
            "2.0",
            "--limit",
            "10",
        ]))
        .unwrap();
        assert_eq!(a.period.as_deref(), Some("2026-06-30"));
        assert_eq!(a.investor.as_deref(), Some("inv:cik:1067983"));
        assert_eq!(a.min_value, Some(50_000_000.0));
        assert_eq!(a.min_weight, Some(2.0));
        assert_eq!(a.limit, 10);
        assert!(parse_args(&s(&["--period", "2026-Q2"])).is_err());
        assert!(parse_args(&s(&["--cik", "0"])).is_err());
        assert!(parse_args(&s(&["--nope"])).is_err());
    }
}
