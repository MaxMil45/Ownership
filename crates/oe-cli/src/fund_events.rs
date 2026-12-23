//! `oe fund-events` and shared helpers for Form 13F fund-position events
//! (`fund.new_position@2`, `fund.exit@2`, `fund.big_change@2`) and registry
//! investor enrichment across all alerts (Phase 2 P9).

use oe_alerts::watchlist::Watchlist;
use oe_alerts::{convert, render, Alert};
use oe_core::{Cik, Date};
use oe_events::{
    detect_fund_positions, price_agrees, FundAction, FundPositionChange, FundPositionEvent,
    FundPositionParams, FUND_BIG_CHANGE_RULE_ID, FUND_EXIT_RULE_ID, FUND_NEW_POSITION_RULE_ID,
};
use oe_store::{
    directory_names, f13_cached_periods, f13_load_cached_events, f13_period_fingerprints,
    f13_position_changes, f13_store_cached_events, f13_unusable, identity_key_for_alert,
    investor_ciks, latest_complete_period, resolve_identities, resolve_investor, Client,
    F13CachedEvent, F13ChangeRow, F13EventScope, F13Holding, F13PeriodFingerprint,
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

/// Runs the three `fund.*@2` rules over PostgreSQL 13F positions matching `scope`.
pub fn fund_position_events(
    client: &mut Client,
    scope: &F13EventScope,
    params: &FundPositionParams,
) -> Result<Vec<FundPositionEvent>, String> {
    let rows = f13_position_changes(client, scope).map_err(|e| e.to_string())?;
    let changes: Vec<FundPositionChange> = rows.into_iter().filter_map(to_change).collect();
    let events = detect_fund_positions(&changes, params);
    let mut events = drop_unusable(client, events)?;
    name_companies(client, &mut events)?;
    Ok(events)
}

/// Leaves out events built on figures that do not hold up: a value per share the
/// other managers did not report, notes counted as shares, or a value put right
/// alone in its report (guards G1, G7 and G8 of the `fund.*@2` specs).
fn drop_unusable(
    client: &mut Client,
    events: Vec<FundPositionEvent>,
) -> Result<Vec<FundPositionEvent>, String> {
    let sides = |e: &FundPositionEvent| -> Vec<F13Holding> {
        let side = |d: Date| (e.filer_cik.0 as i64, e.issuer_cik.0 as i64, d.to_string());
        match e.action {
            FundAction::NewPosition => vec![side(e.period)],
            FundAction::Exit => vec![side(e.prev_period)],
            FundAction::Added | FundAction::Cut => vec![side(e.prev_period), side(e.period)],
        }
    };
    let all: Vec<F13Holding> = events.iter().flat_map(sides).collect();
    let off = f13_unusable(client, &all, price_agrees).map_err(|e| e.to_string())?;
    let before = events.len();
    let kept: Vec<FundPositionEvent> = events
        .into_iter()
        .filter(|e| !sides(e).iter().any(|s| off.contains(s)))
        .collect();
    if kept.len() < before {
        eprintln!(
            "13F: {} event(s) left out, their figures do not fit the other managers' or are not shares",
            before - kept.len()
        );
    }
    Ok(kept)
}

/// The company's own name instead of the one a filer typed.
fn name_companies(client: &mut Client, events: &mut [FundPositionEvent]) -> Result<(), String> {
    if events.is_empty() {
        return Ok(());
    }
    let names = directory_names(client).map_err(|e| e.to_string())?;
    for e in events {
        if let Some(n) = names.get(&e.issuer_cik.0) {
            e.issuer_name.clone_from(n);
        }
    }
    Ok(())
}

/// Summary of how many 13F quarters were served from `f13_event_cache` vs
/// recomputed from `f13_position`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct F13CacheStats {
    pub total_periods: usize,
    pub cached_periods: usize,
    pub computed_periods: usize,
}

/// Canonical cache version string covering the rule version and every
/// threshold in `FundPositionParams`, so changing any threshold automatically
/// invalidates cached quarters.
pub fn f13_cache_version(params: &FundPositionParams) -> String {
    format!(
        "fund@2|mv={:x}|mlv={:x}|mp={:x}|mc={:x}|ma={:x}|mcut={:x}",
        params.min_value_usd.to_bits(),
        params.min_large_value_usd.to_bits(),
        params.min_portfolio_pct.to_bits(),
        params.min_company_pct.to_bits(),
        params.min_add_pct.to_bits(),
        params.min_cut_pct.to_bits(),
    )
}

fn action_to_str(action: FundAction, by_value: bool) -> &'static str {
    match action {
        FundAction::Added if by_value => "added_by_value",
        FundAction::Cut if by_value => "cut_by_value",
        FundAction::NewPosition => "new",
        FundAction::Exit => "exit",
        FundAction::Added => "added",
        FundAction::Cut => "cut",
    }
}

fn str_to_action(s: &str) -> Option<FundAction> {
    match s {
        "new" => Some(FundAction::NewPosition),
        "exit" => Some(FundAction::Exit),
        "added" | "added_by_value" => Some(FundAction::Added),
        "cut" | "cut_by_value" => Some(FundAction::Cut),
        _ => None,
    }
}

fn str_to_rule_id(s: &str) -> Option<&'static str> {
    match s {
        FUND_NEW_POSITION_RULE_ID => Some(FUND_NEW_POSITION_RULE_ID),
        FUND_EXIT_RULE_ID => Some(FUND_EXIT_RULE_ID),
        FUND_BIG_CHANGE_RULE_ID => Some(FUND_BIG_CHANGE_RULE_ID),
        _ => None,
    }
}

fn to_cached_event(e: &FundPositionEvent) -> F13CachedEvent {
    let (extra_receipt_accessions, extra_receipt_labels): (Vec<String>, Vec<String>) =
        e.extra_receipts.iter().cloned().unzip();
    F13CachedEvent {
        period: e.period.to_string(),
        prev_period: e.prev_period.to_string(),
        rule_id: e.rule_id.to_string(),
        action: action_to_str(e.action, e.change_by_value).to_string(),
        filer_cik: e.filer_cik.0 as i64,
        filer_name: e.filer_name.clone(),
        issuer_cik: e.issuer_cik.0 as i64,
        issuer_name: e.issuer_name.clone(),
        known_on: e.known_on.to_string(),
        loaded_on: e.loaded_on.map(|d| d.to_string()),
        accession: e.accession.clone(),
        extra_receipt_accessions,
        extra_receipt_labels,
        shares_before: e.shares_before,
        shares_after: e.shares_after,
        value_before: e.value_before,
        value_after: e.value_after,
        amount_usd: e.amount_usd,
        portfolio_pct: e.portfolio_pct,
        pct_of_company: e.pct_of_company,
        share_change_pct: e.share_change_pct,
        split_adjusted: e.split_adjusted,
    }
}

fn from_cached_event(r: F13CachedEvent) -> Option<FundPositionEvent> {
    Some(FundPositionEvent {
        rule_id: str_to_rule_id(&r.rule_id)?,
        action: str_to_action(&r.action)?,
        change_by_value: r.action.ends_with("_by_value"),
        filer_cik: Cik(r.filer_cik as u64),
        filer_name: r.filer_name,
        investor_id: None,
        issuer_cik: Cik(r.issuer_cik as u64),
        issuer_name: r.issuer_name,
        ticker: None,
        period: parse_date(&r.period)?,
        prev_period: parse_date(&r.prev_period)?,
        known_on: parse_date(&r.known_on)?,
        loaded_on: r.loaded_on.as_deref().and_then(parse_date),
        accession: r.accession,
        extra_receipts: r
            .extra_receipt_accessions
            .into_iter()
            .zip(r.extra_receipt_labels)
            .collect(),
        shares_before: r.shares_before,
        shares_after: r.shares_after,
        value_before: r.value_before,
        value_after: r.value_after,
        amount_usd: r.amount_usd,
        portfolio_pct: r.portfolio_pct,
        pct_of_company: r.pct_of_company,
        share_change_pct: r.share_change_pct,
        split_adjusted: r.split_adjusted,
    })
}

/// Returns all `fund.*@2` events across loaded consecutive 13F quarters,
/// reusing `f13_event_cache` for quarters whose inputs and rule thresholds are
/// unchanged and recomputing only missing/changed quarters (or all quarters
/// when `force_rebuild` is true).
///
/// Callers should fill `ticker` from `latest_tickers` BEFORE calling
/// `oe_alerts::convert::fund_position` so cached events build identical
/// ticker-based headlines.
pub fn cached_fund_position_events(
    client: &mut Client,
    params: &FundPositionParams,
    force_rebuild: bool,
) -> Result<(Vec<FundPositionEvent>, F13CacheStats), String> {
    let version = f13_cache_version(params);
    let live = f13_period_fingerprints(client, &version).map_err(|e| e.to_string())?;
    let cached = f13_cached_periods(client).map_err(|e| e.to_string())?;

    let mut clean_periods: Vec<String> = Vec::new();
    let mut dirty: Vec<F13PeriodFingerprint> = Vec::new();
    for fp in &live {
        let hit = !force_rebuild
            && cached
                .get(&fp.period)
                .is_some_and(|(v, f)| v == &version && f == &fp.fingerprint);
        if hit {
            clean_periods.push(fp.period.clone());
        } else {
            dirty.push(fp.clone());
        }
    }

    let valid_periods: Vec<String> = live.iter().map(|p| p.period.clone()).collect();
    let valid_set: HashSet<&str> = valid_periods.iter().map(String::as_str).collect();
    let has_stale = cached.keys().any(|p| !valid_set.contains(p.as_str()));

    let mut events: Vec<FundPositionEvent> = Vec::new();
    if !clean_periods.is_empty() {
        let rows =
            f13_load_cached_events(client, Some(&clean_periods)).map_err(|e| e.to_string())?;
        events.extend(rows.into_iter().filter_map(from_cached_event));
        // The directory may have been rebuilt since the quarter was cached.
        name_companies(client, &mut events)?;
    }

    if !dirty.is_empty() {
        let dirty_names: Vec<String> = dirty.iter().map(|p| p.period.clone()).collect();
        let scope = F13EventScope {
            periods: Some(dirty_names),
            filers: None,
            filed_since: None,
            loaded_since: None,
            min_value_usd: params.min_value_usd,
        };
        let computed = fund_position_events(client, &scope, params)?;
        let cache_rows: Vec<F13CachedEvent> = computed.iter().map(to_cached_event).collect();
        f13_store_cached_events(client, &version, &dirty, &cache_rows, &valid_periods)
            .map_err(|e| e.to_string())?;
        events.extend(computed);
    } else if has_stale {
        f13_store_cached_events(client, &version, &[], &[], &valid_periods)
            .map_err(|e| e.to_string())?;
    }

    let stats = F13CacheStats {
        total_periods: live.len(),
        cached_periods: clean_periods.len(),
        computed_periods: dirty.len(),
    };
    Ok((events, stats))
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

    #[test]
    fn cache_version_changes_when_any_param_changes() {
        let base = FundPositionParams::default();
        let v0 = f13_cache_version(&base);
        let mut p1 = base.clone();
        p1.min_value_usd += 1.0;
        assert_ne!(v0, f13_cache_version(&p1));
        let mut p2 = base.clone();
        p2.min_portfolio_pct = 2.0;
        assert_ne!(v0, f13_cache_version(&p2));
        let mut p3 = base;
        p3.min_cut_pct = 40.0;
        assert_ne!(v0, f13_cache_version(&p3));
    }
}
