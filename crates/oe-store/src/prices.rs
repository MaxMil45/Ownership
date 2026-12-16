//! Prices the user imported and what happened after events and trades
//! (migration `0010_prices`). History, not advice: every number here is a
//! past return measured from the first close after a filing became public.

use crate::db::{check_schema, StoreError};
use crate::rows::copy_field;
use oe_core::Date;
use postgres::Client;
use std::collections::HashMap;
use std::io::Write;

/// The market the outcomes are compared with: SPY, an S&P 500 fund.
pub const BENCHMARK: &str = "spy.us";
/// Prices before this are not kept (the ledger starts in 2015; one year more
/// gives the first events a starting price).
pub const SINCE: &str = "2014-01-01";
/// Horizons in trading days: about 1, 3, 6 and 12 months.
pub const HORIZONS: [i32; 4] = [21, 63, 126, 252];

/// Every company with a ticker in its Form 3/4/5 filings, as the Stooq
/// symbol of its latest ticker.
pub fn wanted_symbols(client: &mut Client) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(crate::events::latest_tickers(client)?
        .into_iter()
        .filter_map(|(cik, t)| oe_prices::stooq_symbol(&t).map(|s| (cik as i64, s)))
        .collect())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub symbols: u64,
    pub days: u64,
}

/// Replaces every stored price with what `fill` hands over, in one
/// transaction: `fill` gets a sink taking (symbol, days oldest first) and
/// calls it once per series. Days before [`SINCE`] are dropped.
pub fn import_prices(
    client: &mut Client,
    source: &str,
    fill: impl FnOnce(&mut dyn FnMut(&str, &[(Date, f64)]) -> Result<(), String>) -> Result<(), String>,
) -> Result<Result<ImportReport, String>, StoreError> {
    import_prices_with_raw(client, source, |raw_sink| {
        let mut adapter = |symbol: &str, days: &[(Date, f64)]| -> Result<(), String> {
            raw_sink(symbol, days, &[])
        };
        fill(&mut adapter)
    })
}

/// Like [`import_prices`], additionally storing optional unadjusted closes in
/// `price_daily.raw_close` when the user's price file provides them.
pub fn import_prices_with_raw(
    client: &mut Client,
    source: &str,
    fill: impl FnOnce(
        &mut dyn FnMut(&str, &[(Date, f64)], &[Option<f64>]) -> Result<(), String>,
    ) -> Result<(), String>,
) -> Result<Result<ImportReport, String>, StoreError> {
    import_prices_full(client, source, |full| {
        let mut adapter =
            |symbol: &str, days: &[(Date, f64)], raw: &[Option<f64>]| full(symbol, days, raw, &[]);
        fill(&mut adapter)
    })
}

/// A price sink that takes volumes as well (`price_daily.volume`).
pub type FullSink<'a> =
    dyn FnMut(&str, &[(Date, f64)], &[Option<f64>], &[Option<f64>]) -> Result<(), String> + 'a;

/// The full import: closes, optional unadjusted closes and optional volumes.
pub fn import_prices_full(
    client: &mut Client,
    source: &str,
    fill: impl FnOnce(&mut FullSink<'_>) -> Result<(), String>,
) -> Result<Result<ImportReport, String>, StoreError> {
    check_schema(client)?;
    let since: Date = SINCE.parse().expect("a valid date");
    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE price_daily")?;
    let mut report = ImportReport::default();
    let mut first: Option<Date> = None;
    let mut last: Option<Date> = None;
    let outcome = {
        let mut w =
            tx.copy_in("COPY price_daily (symbol, day, close, raw_close, volume, n) FROM STDIN")?;
        let mut sink = |symbol: &str,
                        days: &[(Date, f64)],
                        raw: &[Option<f64>],
                        vols: &[Option<f64>]|
         -> Result<(), String> {
            let mut n = 0i32;
            let mut buf = String::new();
            for (i, (d, c)) in days.iter().enumerate() {
                if *d < since {
                    continue;
                }
                n += 1;
                let rc = raw.get(i).copied().flatten();
                let vol = vols.get(i).copied().flatten();
                buf.push_str(&format!(
                    "{}\t{d}\t{c}\t{}\t{}\t{n}\n",
                    copy_field(symbol),
                    crate::rows::copy_opt_num(rc),
                    crate::rows::copy_opt_num(vol)
                ));
                first = Some(first.map_or(*d, |f| f.min(*d)));
                last = Some(last.map_or(*d, |l| l.max(*d)));
            }
            if n > 0 {
                w.write_all(buf.as_bytes()).map_err(|e| e.to_string())?;
                report.symbols += 1;
                report.days += n as u64;
            }
            Ok(())
        };
        let r = fill(&mut sink);
        match r {
            Ok(()) => {
                w.finish()?;
                Ok(())
            }
            Err(e) => Err(e),
        }
    };
    if let Err(e) = outcome {
        // Nothing is kept: the transaction is dropped without a commit.
        return Ok(Err(e));
    }
    tx.execute(
        "INSERT INTO price_import (source, symbols, days, first_day, last_day)
         VALUES ($1, $2, $3, $4::text::date, $5::text::date)",
        &[
            &source,
            &(report.symbols as i32),
            &(report.days as i64),
            &first.map(|d| d.to_string()),
            &last.map(|d| d.to_string()),
        ],
    )?;
    tx.commit()?;
    Ok(Ok(report))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckReport {
    pub ok: i64,
    /// Split-adjusted series recovered via piecewise-constant `price_adjustment` segments.
    pub ok_adjusted: i64,
    pub mismatch: i64,
    pub unchecked: i64,
    /// Companies with a ticker but no price series in the file.
    pub no_prices: i64,
}

/// One piecewise-constant segment of `reported_price / adjusted_close` used to
/// recover unadjusted prices `P_0 = factor * close(t_0)` and accept split series.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceAdjustmentSegment {
    pub from_day: Date,
    pub to_day: Date,
    pub factor: f64,
    pub source: String,
}

fn median_f64(vals: &mut [f64]) -> f64 {
    vals.sort_by(f64::total_cmp);
    let n = vals.len();
    if n % 2 == 1 {
        vals[n / 2]
    } else {
        0.5 * (vals[n / 2 - 1] + vals[n / 2])
    }
}

/// Whether `r` (or `1 / r`) matches a realistic stock-split ratio (integers
/// `2..=20`, multiples of 5 up to 50, multiples of 10 up to 1000, or simple
/// rationals `5/4`, `4/3`, `3/2`, `5/3`, `5/2`, `7/2`), using tighter relative
/// tolerance at higher integers so arbitrary non-split numbers are rejected.
fn is_split_like_factor(r: f64) -> bool {
    if !(r.is_finite() && r > 0.0) {
        return false;
    }
    let x = if r >= 1.0 { r } else { 1.0 / r };
    if x < 1.18 {
        return false;
    }
    let nearest_int = x.round();
    if (2.0..=20.0).contains(&nearest_int) {
        let tol = (0.35 / nearest_int).min(0.10);
        if (x / nearest_int - 1.0).abs() <= tol {
            return true;
        }
    } else if (20.0..=50.0).contains(&nearest_int) {
        let nearest_5 = (x / 5.0).round() * 5.0;
        if nearest_5 >= 20.0 && (x / nearest_5 - 1.0).abs() <= 0.04 {
            return true;
        }
    } else if (50.0..=1000.0).contains(&nearest_int) {
        let nearest_10 = (x / 10.0).round() * 10.0;
        if nearest_10 >= 50.0 && (x / nearest_10 - 1.0).abs() <= 0.03 {
            return true;
        }
    }
    for q in [1.25_f64, 4.0 / 3.0, 1.5, 5.0 / 3.0, 2.5, 3.5] {
        if (x / q - 1.0).abs() <= 0.08 {
            return true;
        }
    }
    false
}

/// Segments time-ordered `(day, reported_price / adjusted_close, source)`
/// ratios into piecewise-constant split regimes. Returns `Some(segments)` when
/// every segment has stable intra-segment ratios (within split/dividend
/// tolerance), or `None` if the series looks like a wrong/reused ticker.
pub fn segment_price_ratios(
    raw_obs: &[(Date, f64, &str)],
    series_end: Date,
) -> Option<Vec<PriceAdjustmentSegment>> {
    let mut by_day: std::collections::BTreeMap<Date, (Vec<f64>, &str)> =
        std::collections::BTreeMap::new();
    for &(day, ratio, src) in raw_obs {
        if ratio.is_finite() && ratio > 0.0 {
            let entry = by_day.entry(day).or_insert_with(|| (Vec::new(), src));
            entry.0.push(ratio);
            if src == "form4" {
                entry.1 = "form4";
            }
        }
    }
    let pts: Vec<(Date, f64, &str)> = by_day
        .into_iter()
        .map(|(d, (mut rs, src))| (d, median_f64(&mut rs), src))
        .collect();
    if pts.is_empty() {
        return None;
    }

    const JUMP_LOG: f64 = 0.35;
    let mut raw_segs: Vec<Vec<(Date, f64, &str)>> = Vec::new();
    for pt in pts {
        let start_new = if let Some(cur) = raw_segs.last() {
            let mut logs: Vec<f64> = cur.iter().map(|p| p.1.ln()).collect();
            let med_log = median_f64(&mut logs);
            (pt.1.ln() - med_log).abs() > JUMP_LOG
        } else {
            true
        };
        if start_new {
            raw_segs.push(vec![pt]);
        } else {
            raw_segs.last_mut().unwrap().push(pt);
        }
    }

    let mut segs: Vec<Vec<(Date, f64, &str)>> = Vec::new();
    let mut i = 0;
    while i < raw_segs.len() {
        if raw_segs[i].len() == 1 && !segs.is_empty() && i + 1 < raw_segs.len() {
            let mut prev_l: Vec<f64> = segs.last().unwrap().iter().map(|p| p.1.ln()).collect();
            let mut next_l: Vec<f64> = raw_segs[i + 1].iter().map(|p| p.1.ln()).collect();
            if (median_f64(&mut prev_l) - median_f64(&mut next_l)).abs() <= JUMP_LOG {
                segs.last_mut().unwrap().extend_from_slice(&raw_segs[i + 1]);
                i += 2;
                continue;
            }
        }
        segs.push(raw_segs[i].clone());
        i += 1;
    }

    let mut out = Vec::with_capacity(segs.len());
    let total_pts: usize = segs.iter().map(|s| s.len()).sum();
    for seg in &segs {
        let mut rs: Vec<f64> = seg.iter().map(|p| p.1).collect();
        let factor = median_f64(&mut rs);
        let mut ok_pts = 0usize;
        for &(d, r, _) in seg {
            let years = d.days_until(series_end).max(0) as f64 / 365.25;
            let allow = MAX_MEDIAN_GAP + GAP_PER_YEAR * years;
            if (r / factor - 1.0).abs() <= allow {
                ok_pts += 1;
            }
        }
        if (ok_pts as f64) / (seg.len() as f64) < 0.75 {
            return None;
        }
        let has_form4 = seg.iter().any(|p| p.2 == "form4");
        let has_f13 = seg.iter().any(|p| p.2 == "f13");
        let source = match (has_form4, has_f13) {
            (true, true) => "form4+f13",
            (true, false) => "form4",
            _ => "f13",
        };
        out.push(PriceAdjustmentSegment {
            from_day: seg.first().unwrap().0,
            to_day: seg.last().unwrap().0,
            factor,
            source: source.to_string(),
        });
    }

    if out.len() == 1 {
        let f = out[0].factor;
        let near_one = (f - 1.0).abs() <= 0.35;
        if !near_one {
            if total_pts < 2 || !is_split_like_factor(f) {
                return None;
            }
            let seg = &segs[0];
            let mut rel_devs: Vec<f64> = seg.iter().map(|p| (p.1 / f - 1.0).abs()).collect();
            if median_f64(&mut rel_devs) > 0.15 {
                return None;
            }
        }
    } else {
        // Multi-segment split series must have genuine plateaus, not every
        // trade jumping to a new singleton ratio (the hallmark of a wrong ticker).
        let multi_pt_segs = segs.iter().filter(|s| s.len() >= 2).count();
        if out.len() * 2 > total_pts || multi_pt_segs == 0 {
            return None;
        }
        for pair in out.windows(2) {
            let jump = pair[0].factor / pair[1].factor;
            if !is_split_like_factor(jump) {
                return None;
            }
        }
        let last_f = out.last().unwrap().factor;
        if (last_f - 1.0).abs() > 0.35 && !is_split_like_factor(last_f) {
            return None;
        }
    }

    Some(out)
}

/// A company's series is used only when its closes agree with what its
/// insiders reported paying or getting on the same days, either directly
/// (`ok`) or across piecewise-constant split segments (`ok_adjusted`, stored in
/// `price_adjustment`). Superseded amendment rows are excluded.
pub const MAX_MEDIAN_GAP: f64 = 0.20;
pub const GAP_PER_YEAR: f64 = 0.05;

pub fn check_series(client: &mut Client) -> Result<CheckReport, StoreError> {
    check_schema(client)?;
    let wanted = wanted_symbols(client)?;
    let mut tx = client.transaction()?;
    tx.batch_execute(
        "TRUNCATE issuer_price_series, price_adjustment;
         CREATE TEMP TABLE stage_wanted (issuer_cik bigint, symbol text) ON COMMIT DROP;",
    )?;
    {
        let mut w = tx.copy_in("COPY stage_wanted FROM STDIN")?;
        for (cik, sym) in &wanted {
            w.write_all(format!("{cik}\t{}\n", copy_field(sym)).as_bytes())?;
        }
        w.finish()?;
    }
    tx.execute(
        "INSERT INTO issuer_price_series (issuer_cik, symbol, compared, median_gap, status)
         SELECT w.issuer_cik, w.symbol, count(c.gap),
                percentile_cont(0.5) WITHIN GROUP (ORDER BY c.gap),
                CASE WHEN count(c.gap) >= 3
                          AND percentile_cont(0.5) WITHIN GROUP (ORDER BY c.score) <= 1 THEN 'ok'
                     WHEN count(c.gap) BETWEEN 1 AND 2 AND max(c.score) <= 0.5 THEN 'ok'
                     WHEN count(c.gap) >= 1 THEN 'mismatch'
                     ELSE 'unchecked' END
         FROM stage_wanted w
         LEFT JOIN LATERAL (
             SELECT abs(p.close / t.price_per_share::float8 - 1) AS gap,
                    -- the gap against this trade's allowance (1 = just within)
                    abs(p.close / t.price_per_share::float8 - 1)
                      / ($1::float8 + $2::float8
                         * ((SELECT max(day) FROM price_daily x WHERE x.symbol = w.symbol)
                            - t.transaction_date)::float8 / 365.25) AS score
             FROM insider_transaction t
             JOIN price_daily p ON p.symbol = w.symbol AND p.day = t.transaction_date
             WHERE t.issuer_cik = w.issuer_cik AND NOT t.is_derivative AND t.code IN ('P', 'S')
               AND t.price_per_share > 0 AND t.price_per_share <= 2000000
               AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
             ORDER BY t.transaction_date DESC
             LIMIT 20
         ) c ON true
         WHERE EXISTS (SELECT 1 FROM price_daily p WHERE p.symbol = w.symbol)
         GROUP BY w.issuer_cik, w.symbol",
        &[&MAX_MEDIAN_GAP, &GAP_PER_YEAR],
    )?;

    let obs_rows = tx.query(
        "WITH sym_end AS (
             SELECT symbol, max(day) AS last_day FROM price_daily GROUP BY symbol
         ),
         f4 AS (
             SELECT ips.issuer_cik, ips.symbol, ips.status, se.last_day::text AS end_day,
                    t.transaction_date::text AS day,
                    (t.price_per_share::float8 / p.close) AS ratio,
                    'form4'::text AS source
             FROM issuer_price_series ips
             JOIN sym_end se ON se.symbol = ips.symbol
             JOIN insider_transaction t ON t.issuer_cik = ips.issuer_cik
             JOIN price_daily p ON p.symbol = ips.symbol AND p.day = t.transaction_date
             WHERE ips.status IN ('ok', 'mismatch')
               AND NOT t.is_derivative AND t.code IN ('P', 'S')
               AND t.price_per_share > 0 AND t.price_per_share <= 2000000
               AND p.close > 0
               AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
         ),
         f13 AS (
             SELECT ips.issuer_cik, ips.symbol, ips.status, se.last_day::text AS end_day,
                    fp.period::text AS day,
                    (fp.median_price / p.close) AS ratio,
                    'f13'::text AS source
             FROM issuer_price_series ips
             JOIN sym_end se ON se.symbol = ips.symbol
             JOIN f13_implied_price fp ON fp.issuer_cik = ips.issuer_cik
             JOIN LATERAL (
                 SELECT close FROM price_daily p
                 WHERE p.symbol = ips.symbol AND p.day <= fp.period AND p.day >= fp.period - 7
                 ORDER BY p.day DESC LIMIT 1
             ) p ON p.close > 0
             WHERE ips.status IN ('ok', 'mismatch', 'unchecked')
               AND fp.median_price > 0
         )
         SELECT issuer_cik, symbol, status, end_day, day, ratio, source FROM f4
         UNION ALL
         SELECT issuer_cik, symbol, status, end_day, day, ratio, source FROM f13
         ORDER BY 1, 5",
        &[],
    )?;

    type IssuerObs = (String, String, Date, Vec<(Date, f64, &'static str)>);
    let mut by_issuer: HashMap<i64, IssuerObs> = HashMap::new();
    for row in &obs_rows {
        let cik: i64 = row.get(0);
        let sym: String = row.get(1);
        let status: String = row.get(2);
        let end_s: String = row.get(3);
        let day_s: String = row.get(4);
        let ratio: f64 = row.get(5);
        let src: String = row.get(6);
        let (Ok(end_day), Ok(day)) = (end_s.parse::<Date>(), day_s.parse::<Date>()) else {
            continue;
        };
        let src_ref: &'static str = if src == "form4" { "form4" } else { "f13" };
        let entry = by_issuer
            .entry(cik)
            .or_insert_with(|| (sym, status, end_day, Vec::new()));
        entry.3.push((day, ratio, src_ref));
    }

    let mut promoted_ok: Vec<i64> = Vec::new();
    let mut promoted_adj: Vec<i64> = Vec::new();
    {
        let mut w = tx.copy_in(
            "COPY price_adjustment (issuer_cik, symbol, from_day, to_day, factor, source) FROM STDIN",
        )?;
        let mut buf = String::new();
        for (cik, (sym, status, end_day, obs)) in &by_issuer {
            // Unchecked companies have no priced Form 4 P/S trades; require at
            // least 2 distinct 13F quarters before trusting a price series.
            if status == "unchecked" {
                let distinct_days: std::collections::HashSet<Date> =
                    obs.iter().map(|(d, _, _)| *d).collect();
                if distinct_days.len() < 2 {
                    continue;
                }
            }
            if let Some(segs) = segment_price_ratios(obs, *end_day) {
                for seg in &segs {
                    buf.push_str(&format!(
                        "{cik}\t{}\t{}\t{}\t{}\t{}\n",
                        copy_field(sym),
                        seg.from_day,
                        seg.to_day,
                        seg.factor,
                        copy_field(&seg.source)
                    ));
                }
                if status == "mismatch" {
                    promoted_adj.push(*cik);
                } else if status == "unchecked" {
                    // Single unsplit segment near 1.0 whose age-adjusted scores
                    // pass the same threshold as Form 4 promotes to `ok`; clean
                    // split-adjusted 13F series promote to `ok_adjusted`.
                    let mut scores: Vec<f64> = obs
                        .iter()
                        .filter(|(_, r, _)| r.is_finite() && *r > 0.0)
                        .map(|(d, r, _)| {
                            let years = d.days_until(*end_day).max(0) as f64 / 365.25;
                            let allow = MAX_MEDIAN_GAP + GAP_PER_YEAR * years;
                            (1.0 / r - 1.0).abs() / allow
                        })
                        .collect();
                    let direct_ok = segs.len() == 1
                        && (segs[0].factor - 1.0).abs() <= 0.35
                        && ((scores.len() >= 3 && median_f64(&mut scores) <= 1.0)
                            || (scores.len() == 2
                                && scores.iter().copied().fold(0.0_f64, f64::max) <= 0.5));
                    if direct_ok {
                        promoted_ok.push(*cik);
                    } else {
                        promoted_adj.push(*cik);
                    }
                }
            }
        }
        if !buf.is_empty() {
            w.write_all(buf.as_bytes())?;
        }
        w.finish()?;
    }

    if !promoted_ok.is_empty() {
        tx.execute(
            "UPDATE issuer_price_series SET status = 'ok' WHERE issuer_cik = ANY($1)",
            &[&promoted_ok],
        )?;
    }
    if !promoted_adj.is_empty() {
        tx.execute(
            "UPDATE issuer_price_series SET status = 'ok_adjusted' WHERE issuer_cik = ANY($1)",
            &[&promoted_adj],
        )?;
    }

    let counts = tx.query_one(
        "SELECT count(*) FILTER (WHERE status = 'ok'),
                count(*) FILTER (WHERE status = 'ok_adjusted'),
                count(*) FILTER (WHERE status = 'mismatch'),
                count(*) FILTER (WHERE status = 'unchecked')
         FROM issuer_price_series",
        &[],
    )?;
    tx.commit()?;
    let (ok, ok_adjusted, mismatch, unchecked): (i64, i64, i64, i64) =
        (counts.get(0), counts.get(1), counts.get(2), counts.get(3));
    Ok(CheckReport {
        ok,
        ok_adjusted,
        mismatch,
        unchecked,
        no_prices: wanted.len() as i64 - ok - ok_adjusted - mismatch - unchecked,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutcomeReport {
    pub events: i64,
    pub buys: i64,
    pub sales: i64,
    /// Of all, those with a 12-month result (the rest are too recent).
    pub with_12m: i64,
}

const BUILD_OUTCOMES: &str = "
WITH spy_cal AS (
    SELECT day, n, close,
           coalesce(lag(day, 5) OVER (ORDER BY n), day - 10) AS stale_floor
    FROM price_daily
    WHERE symbol = $1
),
first_ps AS (
    -- As first reported (#12): known_on is the earliest filing day across all
    -- rows (including rows later superseded by an amendment); value sums only
    -- rows accepted on that first day.
    SELECT t.issuer_cik, t.owner_cik, t.transaction_date, t.code,
           (f.accepted_at AT TIME ZONE 'America/New_York')::date AS acc_day,
           min((f.accepted_at AT TIME ZONE 'America/New_York')::date)
             OVER (PARTITION BY t.issuer_cik, t.owner_cik, t.transaction_date, t.code) AS first_day,
           t.shares, t.price_per_share
    FROM insider_transaction t
    JOIN filing f ON f.accession = t.accession
    WHERE NOT t.is_derivative
      AND ((t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D')
           OR (t.code = 'S' AND t.acquired_disposed IS DISTINCT FROM 'A'))
      AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
      AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
      AND EXISTS (SELECT 1 FROM issuer_price_series s
                  WHERE s.issuer_cik = t.issuer_cik AND s.status IN ('ok', 'ok_adjusted'))
),
src AS (
    SELECT 'event'::text AS kind, e.alert_key AS ref, e.issuer_cik, NULL::bigint AS owner_cik,
           split_part(e.rule_id, '@', 1) AS family, NULL::date AS traded_on, e.known_on,
           e.amount_usd AS value, NULL::text AS bioguide_id
    FROM event_feed e
    WHERE e.issuer_cik IS NOT NULL AND e.known_on IS NOT NULL
    UNION ALL
    SELECT CASE WHEN code = 'P' THEN 'buy' ELSE 'sale' END,
           issuer_cik || '|' || owner_cik || '|' || transaction_date || '|' || code,
           issuer_cik, owner_cik,
           CASE WHEN code = 'P' THEN 'insider.buy' ELSE 'insider.sale' END,
           transaction_date, first_day,
           sum(shares * price_per_share) FILTER (WHERE acc_day = first_day
               AND price_per_share > 0 AND price_per_share <= 2000000
               AND shares * price_per_share <= 2000000000)::float8,
           NULL::text
    FROM first_ps
    GROUP BY issuer_cik, owner_cik, transaction_date, code, first_day
    UNION ALL
    -- Members of Congress: public from the report's filing date (the House
    -- posts reports within days; ADR 0010 3.3).
    SELECT CASE WHEN h.tx_type = 'P' THEN 'official_buy' ELSE 'official_sale' END,
           h.doc_id || '|' || h.line_no, h.issuer_cik, NULL::bigint,
           CASE WHEN h.tx_type = 'P' THEN 'official.buy' ELSE 'official.sale' END,
           h.tx_date, r.filed_on, h.amount_min::float8, l.bioguide_id
    FROM house_transaction h
    JOIN house_report r USING (doc_id)
    JOIN house_report_link l USING (doc_id)
    WHERE h.issuer_cik IS NOT NULL AND h.tx_type IN ('P', 'S', 'S (partial)')
      AND r.filed_on IS NOT NULL AND l.bioguide_id IS NOT NULL
)
INSERT INTO outcome (kind, ref, issuer_cik, owner_cik, family, traded_on, known_on, value, entry_day,
                     r21, r63, r126, r252, x21, x63, x126, x252, bioguide_id)
SELECT s.kind, s.ref, s.issuer_cik, s.owner_cik, s.family, s.traded_on, s.known_on, s.value, en.day,
       p21.close / en.close - 1, p63.close / en.close - 1, p126.close / en.close - 1, p252.close / en.close - 1,
       (p21.close / en.close) - (m21.close / me.close), (p63.close / en.close) - (m63.close / me.close),
       (p126.close / en.close) - (m126.close / me.close), (p252.close / en.close) - (m252.close / me.close),
       s.bioguide_id
FROM src s
JOIN issuer_price_series ips ON ips.issuer_cik = s.issuer_cik AND ips.status IN ('ok', 'ok_adjusted')
JOIN LATERAL (
    SELECT day, n, close FROM price_daily
    WHERE symbol = ips.symbol AND day > s.known_on ORDER BY day LIMIT 1
) en ON en.day <= s.known_on + 10
JOIN LATERAL (
    SELECT n, close FROM spy_cal
    WHERE day >= en.day ORDER BY day LIMIT 1
) me ON true
LEFT JOIN spy_cal m21  ON m21.n  = me.n + 21
LEFT JOIN spy_cal m63  ON m63.n  = me.n + 63
LEFT JOIN spy_cal m126 ON m126.n = me.n + 126
LEFT JOIN spy_cal m252 ON m252.n = me.n + 252
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = ips.symbol AND day <= m21.day AND day >= m21.stale_floor
    ORDER BY day DESC LIMIT 1
) p21 ON m21.day IS NOT NULL
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = ips.symbol AND day <= m63.day AND day >= m63.stale_floor
    ORDER BY day DESC LIMIT 1
) p63 ON m63.day IS NOT NULL
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = ips.symbol AND day <= m126.day AND day >= m126.stale_floor
    ORDER BY day DESC LIMIT 1
) p126 ON m126.day IS NOT NULL
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = ips.symbol AND day <= m252.day AND day >= m252.stale_floor
    ORDER BY day DESC LIMIT 1
) p252 ON m252.day IS NOT NULL";

/// The yardstick: every company with a checked series, from the first trading
/// day of every month since 2015, measured on SPY's trading calendar (matching
/// `BUILD_OUTCOMES`: target day `me.n + h`, stock close within 5 trading days).
const BUILD_BASELINE: &str = "
WITH spy_cal AS (
    SELECT day, n, close,
           coalesce(lag(day, 5) OVER (ORDER BY n), day - 10) AS stale_floor
    FROM price_daily
    WHERE symbol = $1
),
starts AS (
    SELECT DISTINCT ON (ips.issuer_cik, date_trunc('month', p.day))
           ips.issuer_cik, ips.symbol, p.day, p.n, p.close
    FROM issuer_price_series ips
    JOIN price_daily p ON p.symbol = ips.symbol
    WHERE ips.status IN ('ok', 'ok_adjusted') AND p.day >= DATE '2015-01-01'
    ORDER BY ips.issuer_cik, date_trunc('month', p.day), p.day
)
INSERT INTO outcome (kind, ref, issuer_cik, family, known_on, entry_day,
                     r21, r63, r126, r252, x21, x63, x126, x252)
SELECT 'event', 'baseline|' || s.issuer_cik || '|' || s.day, s.issuer_cik, 'baseline.any_month',
       s.day - 1, s.day,
       p21.close / s.close - 1, p63.close / s.close - 1, p126.close / s.close - 1, p252.close / s.close - 1,
       (p21.close / s.close) - (m21.close / me.close), (p63.close / s.close) - (m63.close / me.close),
       (p126.close / s.close) - (m126.close / me.close), (p252.close / s.close) - (m252.close / me.close)
FROM starts s
JOIN LATERAL (
    SELECT n, close FROM spy_cal WHERE day >= s.day ORDER BY day LIMIT 1
) me ON true
LEFT JOIN spy_cal m21  ON m21.n  = me.n + 21
LEFT JOIN spy_cal m63  ON m63.n  = me.n + 63
LEFT JOIN spy_cal m126 ON m126.n = me.n + 126
LEFT JOIN spy_cal m252 ON m252.n = me.n + 252
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = s.symbol AND day <= m21.day AND day >= m21.stale_floor
    ORDER BY day DESC LIMIT 1
) p21 ON m21.day IS NOT NULL
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = s.symbol AND day <= m63.day AND day >= m63.stale_floor
    ORDER BY day DESC LIMIT 1
) p63 ON m63.day IS NOT NULL
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = s.symbol AND day <= m126.day AND day >= m126.stale_floor
    ORDER BY day DESC LIMIT 1
) p126 ON m126.day IS NOT NULL
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = s.symbol AND day <= m252.day AND day >= m252.stale_floor
    ORDER BY day DESC LIMIT 1
) p252 ON m252.day IS NOT NULL";

/// A short text that changes whenever any input of [`build_outcomes`] changes:
/// the prices, the checked price series, the event feed, the insider trades and
/// the House trades. Cheap on purpose (aggregates; the 5 M insider rows are
/// only counted, because the ledger is append-only), a few seconds against the
/// minutes of the build. The integer sum of closes (not a float sum, whose
/// rounding depends on the order parallel workers add in) catches a price
/// edited in place.
const INPUT_FINGERPRINT: &str = "
SELECT concat_ws('|',
  (SELECT concat(count(*), ':', max(day), ':', sum((close * 10000)::bigint)) FROM price_daily),
  (SELECT concat(count(*), ':', md5(string_agg(concat(issuer_cik, ',', symbol, ',', status), ';' ORDER BY issuer_cik)))
     FROM issuer_price_series),
  (SELECT concat(count(*), ':', md5(string_agg(concat(alert_key, ',', issuer_cik, ',', known_on, ',', amount_usd), ';'
                                              ORDER BY alert_key)))
     FROM event_feed),
  (SELECT concat(count(*), ':', max(id)) FROM insider_transaction),
  (SELECT concat(count(*), ':', md5(string_agg(concat(doc_id, ',', line_no, ',', issuer_cik, ',', tx_type, ',', tx_date, ',', amount_min),
                                              ';' ORDER BY doc_id, line_no)))
     FROM house_transaction),
  (SELECT md5(string_agg(concat(doc_id, ',', filed_on), ';' ORDER BY doc_id)) FROM house_report),
  (SELECT md5(string_agg(concat(doc_id, ',', bioguide_id), ';' ORDER BY doc_id)) FROM house_report_link)
)";

/// FNV-1a of the measuring SQL, so editing it invalidates the stored build.
fn sql_version() -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in BUILD_OUTCOMES
        .bytes()
        .chain(BUILD_BASELINE.bytes())
        .chain(BENCHMARK.bytes())
    {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn input_fingerprint(client: &mut impl postgres::GenericClient) -> Result<String, StoreError> {
    let db: String = client.query_one(INPUT_FINGERPRINT, &[])?.get(0);
    Ok(format!("{:016x}|{db}", sql_version()))
}

/// When `outcome` was last built, if nothing it reads has changed since (same
/// prices, series, events, trades and measuring SQL). `None` means it should be
/// built again.
pub fn outcomes_up_to_date(client: &mut Client) -> Result<Option<String>, StoreError> {
    check_schema(client)?;
    let now = input_fingerprint(client)?;
    let row = client.query_opt(
        "SELECT fingerprint, built_at::text FROM outcome_build WHERE id = 1",
        &[],
    )?;
    Ok(row.and_then(|r| (r.get::<_, String>(0) == now).then(|| r.get::<_, String>(1))))
}

/// Empties and refills `outcome`: every event of the feed and every
/// insider buy or sale day at a company whose price series passed
/// [`check_series`], with SPY as the market. Records what it was built from
/// (see [`outcomes_up_to_date`]).
pub fn build_outcomes(client: &mut Client) -> Result<OutcomeReport, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    // Taken before the build: an input that changes while it runs makes the
    // next run build again instead of being missed.
    let fingerprint = input_fingerprint(&mut tx)?;
    tx.batch_execute("TRUNCATE outcome")?;
    tx.execute(BUILD_OUTCOMES, &[&BENCHMARK])?;
    tx.execute(BUILD_BASELINE, &[&BENCHMARK])?;
    let r = tx.query_one(
        "SELECT count(*) FILTER (WHERE kind = 'event' AND family <> 'baseline.any_month'),
                count(*) FILTER (WHERE kind = 'buy'),
                count(*) FILTER (WHERE kind = 'sale'), count(r252) FROM outcome",
        &[],
    )?;
    tx.execute(
        "INSERT INTO outcome_build (id, fingerprint, built_at) VALUES (1, $1, now())
         ON CONFLICT (id) DO UPDATE SET fingerprint = EXCLUDED.fingerprint, built_at = EXCLUDED.built_at",
        &[&fingerprint],
    )?;
    tx.commit()?;
    // Fresh statistics for the table that was just emptied and refilled.
    client.batch_execute("ANALYZE outcome")?;
    Ok(OutcomeReport {
        events: r.get(0),
        buys: r.get(1),
        sales: r.get(2),
        with_12m: r.get(3),
    })
}

/// One horizon's numbers for a group of outcomes.
#[derive(Debug, Clone, PartialEq)]
pub struct HorizonStats {
    pub days: i32,
    /// How many had this horizon (the others are too recent).
    pub n: i64,
    pub median_return: Option<f64>,
    /// Median of the return minus SPY's over the same days.
    pub median_excess: Option<f64>,
    pub mean_excess: Option<f64>,
    /// Share that went up / share that beat SPY.
    pub share_up: Option<f64>,
    pub share_beat: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutcomeSummary {
    pub kind: String,
    pub family: String,
    pub count: i64,
    pub horizons: Vec<HorizonStats>,
}

pub fn outcome_summary(client: &mut Client) -> Result<Vec<OutcomeSummary>, StoreError> {
    check_schema(client)?;
    let cols: Vec<String> = HORIZONS
        .iter()
        .map(|h| {
            format!(
                "count(r{h}), percentile_cont(0.5) WITHIN GROUP (ORDER BY r{h}),
                 percentile_cont(0.5) WITHIN GROUP (ORDER BY x{h}), avg(x{h}),
                 avg((r{h} > 0)::int)::float8, avg((x{h} > 0)::int)::float8"
            )
        })
        .collect();
    let rows = client.query(
        &format!(
            "SELECT kind, family, count(*), {} FROM outcome GROUP BY 1, 2 ORDER BY 1, 2",
            cols.join(", ")
        ),
        &[],
    )?;
    Ok(rows
        .iter()
        .map(|r| OutcomeSummary {
            kind: r.get(0),
            family: r.get(1),
            count: r.get(2),
            horizons: HORIZONS
                .iter()
                .enumerate()
                .map(|(i, &days)| {
                    let at = 3 + i * 6;
                    HorizonStats {
                        days,
                        n: r.get(at),
                        median_return: r.get(at + 1),
                        median_excess: r.get(at + 2),
                        mean_excess: r.get(at + 3),
                        share_up: r.get(at + 4),
                        share_beat: r.get(at + 5),
                    }
                })
                .collect(),
        })
        .collect())
}

/// An insider's record: what the company's shares did in the year after the
/// insider's open-market buys became public.
#[derive(Debug, Clone, PartialEq)]
pub struct InsiderRecord {
    pub owner_cik: i64,
    pub name: String,
    pub buys: i64,
    /// Buys old enough for a 12-month result.
    pub measured: i64,
    /// Distinct entry months with a measured 12-month buy.
    pub months: i64,
    pub companies: i64,
    pub median_return_12m: Option<f64>,
    pub median_excess_12m: Option<f64>,
    /// Empirical-Bayes shrunk 12-month excess estimate (shrunk toward the
    /// eligible-pool average using within-insider month-level variance).
    pub shrunk_excess_12m: Option<f64>,
    /// Two-way (month x company) bootstrap 95% confidence interval on median excess.
    pub ci_low_12m: Option<f64>,
    pub ci_high_12m: Option<f64>,
    pub share_beat_12m: Option<f64>,
    pub last_buy: Option<String>,
}

/// Empirical-Bayes normal-normal shrinkage of per-insider estimates toward the
/// pool average. Inputs are `(estimate, within_variance_of_estimate)`.
pub(crate) fn empirical_bayes_shrink(items: &[(f64, f64)]) -> Vec<f64> {
    if items.is_empty() {
        return Vec::new();
    }
    let n = items.len() as f64;
    let mu0 = items.iter().map(|(x, _)| *x).sum::<f64>() / n;
    let total_var = if items.len() > 1 {
        items.iter().map(|(x, _)| (x - mu0).powi(2)).sum::<f64>() / (n - 1.0)
    } else {
        0.0
    };
    let avg_within = items.iter().map(|(_, v)| v.max(0.0)).sum::<f64>() / n;
    // Clamp between-insider variance tau^2 so noisy insiders shrink strongly toward mu0.
    let tau2 = (total_var - avg_within).max(0.0);
    items
        .iter()
        .map(|(x, v)| {
            let v = v.max(1e-6);
            let w = if tau2 > 0.0 { tau2 / (tau2 + v) } else { 0.0 };
            w * x + (1.0 - w) * mu0
        })
        .collect()
}

/// Two-way (month x company) bootstrap 95% confidence interval for the median of `x`.
/// Each observation is `(month_key, issuer_cik, x)`.
pub(crate) fn two_way_bootstrap_median(obs: &[(String, i64, f64)]) -> Option<(f64, f64)> {
    if obs.len() < 2 {
        return None;
    }
    let mut months: Vec<&str> = obs.iter().map(|(m, _, _)| m.as_str()).collect();
    months.sort_unstable();
    months.dedup();
    let mut companies: Vec<i64> = obs.iter().map(|(_, c, _)| *c).collect();
    companies.sort_unstable();
    companies.dedup();
    let nm = months.len();
    let nc = companies.len();
    let indexed: Vec<(usize, usize, f64)> = obs
        .iter()
        .map(|(m, c, x)| {
            let mi = months.binary_search(&m.as_str()).unwrap();
            let ci = companies.binary_search(c).unwrap();
            (mi, ci, *x)
        })
        .collect();
    let mut sorted_idx: Vec<usize> = (0..indexed.len()).collect();
    sorted_idx.sort_by(|&a, &b| indexed[a].2.total_cmp(&indexed[b].2));

    let draws = 1000usize;
    let mut rng: u64 = 0x517c_c1b7_2722_0a95 ^ (obs.len() as u64);
    let mut next_usize = |bound: usize| -> usize {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((rng >> 33) as usize) % bound
    };
    let mut mw = vec![0u32; nm];
    let mut cw = vec![0u32; nc];
    let mut meds = Vec::with_capacity(draws);
    for _ in 0..draws {
        mw.fill(0);
        cw.fill(0);
        for _ in 0..nm {
            mw[next_usize(nm)] += 1;
        }
        for _ in 0..nc {
            cw[next_usize(nc)] += 1;
        }
        let total_w: u64 = sorted_idx
            .iter()
            .map(|&i| {
                let (mi, ci, _) = indexed[i];
                (mw[mi] as u64) * (cw[ci] as u64)
            })
            .sum();
        if total_w == 0 {
            continue;
        }
        let target = total_w.div_ceil(2);
        let mut acc = 0u64;
        for &i in &sorted_idx {
            let (mi, ci, x) = indexed[i];
            acc += (mw[mi] as u64) * (cw[ci] as u64);
            if acc >= target {
                meds.push(x);
                break;
            }
        }
    }
    if meds.is_empty() {
        return None;
    }
    meds.sort_by(f64::total_cmp);
    let lo = meds[((meds.len() as f64) * 0.025).floor() as usize];
    let hi = meds[(((meds.len() as f64) * 0.975).floor() as usize).min(meds.len() - 1)];
    Some((lo, hi))
}

/// Insiders with at least `min_measured` measured buys (and at least 6 distinct
/// entry months when `min_measured >= 10`), the `limit` best (`best`) or worst
/// ranked by empirical-Bayes shrunk 12-month excess return against SPY, with
/// two-way (month x company) bootstrap 95% confidence intervals.
pub fn insider_records(
    client: &mut Client,
    min_measured: i64,
    limit: i64,
    best: bool,
) -> Result<Vec<InsiderRecord>, StoreError> {
    check_schema(client)?;
    let min_months: i64 = if min_measured >= 10 { 6 } else { 1 };
    struct RawRec {
        owner_cik: i64,
        name: String,
        buys: i64,
        measured: i64,
        months: i64,
        companies: i64,
        mr: Option<f64>,
        mx: Option<f64>,
        var_x: Option<f64>,
        beat: Option<f64>,
        last: Option<String>,
    }
    let raw: Vec<RawRec> = client
        .query(
            "WITH r AS (
                 SELECT owner_cik, count(*) AS buys, count(x252) AS measured,
                        count(DISTINCT date_trunc('month', entry_day)) FILTER (WHERE x252 IS NOT NULL) AS months,
                        count(DISTINCT issuer_cik) AS companies,
                        percentile_cont(0.5) WITHIN GROUP (ORDER BY r252) AS mr,
                        percentile_cont(0.5) WITHIN GROUP (ORDER BY x252) AS mx,
                        var_samp(x252)::float8 AS var_x,
                        avg((x252 > 0)::int)::float8 AS beat, max(traded_on)::text AS last
                 FROM outcome WHERE kind = 'buy' GROUP BY owner_cik
             )
             SELECT r.owner_cik,
                    coalesce((SELECT o.owner_name FROM filing_owner_role o
                              WHERE o.owner_cik = r.owner_cik ORDER BY o.accession DESC LIMIT 1), ''),
                    r.buys, r.measured, r.months, r.companies, r.mr, r.mx, r.var_x, r.beat, r.last
             FROM r WHERE r.measured >= $1 AND r.months >= $2 AND r.mx IS NOT NULL",
            &[&min_measured, &min_months],
        )?
        .iter()
        .map(|r| RawRec {
            owner_cik: r.get(0),
            name: r.get(1),
            buys: r.get(2),
            measured: r.get(3),
            months: r.get(4),
            companies: r.get(5),
            mr: r.get(6),
            mx: r.get(7),
            var_x: r.get(8),
            beat: r.get(9),
            last: r.get(10),
        })
        .collect();

    if raw.is_empty() {
        return Ok(Vec::new());
    }
    // Pool-wide fallback variance for insiders with identical or degenerate returns.
    let fallback_var = {
        let vs: Vec<f64> = raw
            .iter()
            .filter_map(|r| r.var_x.filter(|v| v.is_finite() && *v > 0.0))
            .collect();
        if vs.is_empty() {
            0.25
        } else {
            vs.iter().sum::<f64>() / (vs.len() as f64)
        }
    };
    let eb_inputs: Vec<(f64, f64)> = raw
        .iter()
        .map(|r| {
            let x = r.mx.unwrap_or(0.0);
            let s2 = r
                .var_x
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(fallback_var);
            // Effective sample size is bounded by distinct entry months.
            let n_eff = (r.months.max(1)) as f64;
            // Asymptotic variance of the sample median is ~ (pi/2) * s^2 / n_eff.
            let se2 = (std::f64::consts::FRAC_PI_2 * s2) / n_eff;
            (x, se2)
        })
        .collect();
    let shrunk = empirical_bayes_shrink(&eb_inputs);

    let mut ranked: Vec<(RawRec, f64)> = raw.into_iter().zip(shrunk).collect();
    ranked.sort_by(|(a, sa), (b, sb)| {
        let ord = if best {
            sb.total_cmp(sa)
        } else {
            sa.total_cmp(sb)
        };
        ord.then_with(|| b.measured.cmp(&a.measured))
            .then_with(|| a.owner_cik.cmp(&b.owner_cik))
    });
    ranked.truncate(limit.max(0) as usize);

    let chosen_ciks: Vec<i64> = ranked.iter().map(|(r, _)| r.owner_cik).collect();
    let mut obs_by_owner: HashMap<i64, Vec<(String, i64, f64)>> = HashMap::new();
    if !chosen_ciks.is_empty() {
        for row in client.query(
            "SELECT owner_cik, to_char(entry_day, 'YYYY-MM'), issuer_cik, x252
             FROM outcome
             WHERE kind = 'buy' AND x252 IS NOT NULL AND owner_cik = ANY($1)",
            &[&chosen_ciks],
        )? {
            obs_by_owner
                .entry(row.get(0))
                .or_default()
                .push((row.get(1), row.get(2), row.get(3)));
        }
    }

    Ok(ranked
        .into_iter()
        .map(|(r, s)| {
            let ci = obs_by_owner
                .get(&r.owner_cik)
                .and_then(|v| two_way_bootstrap_median(v));
            InsiderRecord {
                owner_cik: r.owner_cik,
                name: r.name,
                buys: r.buys,
                measured: r.measured,
                months: r.months,
                companies: r.companies,
                median_return_12m: r.mr,
                median_excess_12m: r.mx,
                shrunk_excess_12m: Some(s),
                ci_low_12m: ci.map(|(lo, _)| lo),
                ci_high_12m: ci.map(|(_, hi)| hi),
                share_beat_12m: r.beat,
                last_buy: r.last,
            }
        })
        .collect())
}

/// One measured event or trade, for lists and per-person records.
#[derive(Debug, Clone, PartialEq)]
pub struct OutcomeRow {
    pub kind: String,
    pub reference: String,
    pub family: String,
    pub issuer_cik: i64,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub owner_cik: Option<i64>,
    pub traded_on: Option<String>,
    pub known_on: String,
    pub value: Option<f64>,
    pub entry_day: String,
    /// r21, r63, r126, r252, then x21 .. x252.
    pub returns: [Option<f64>; 8],
}

/// Which outcomes [`outcomes`] lists.
#[derive(Debug, Clone, PartialEq)]
pub enum OutcomesOf {
    Owner(i64),
    Issuer(i64),
    /// The `limit` events of one family with the highest (`best`) or lowest
    /// 12-month return against SPY.
    Extremes {
        family: String,
        best: bool,
        limit: i64,
    },
}

pub fn outcomes(client: &mut Client, of: &OutcomesOf) -> Result<Vec<OutcomeRow>, StoreError> {
    check_schema(client)?;
    let base = "SELECT o.kind, o.ref, o.family, o.issuer_cik,
                       coalesce((SELECT i.issuer_name FROM ownership_issuer i WHERE i.issuer_cik = o.issuer_cik
                                 ORDER BY i.accession DESC LIMIT 1), ''),
                       (SELECT s.symbol FROM issuer_price_series s WHERE s.issuer_cik = o.issuer_cik),
                       o.owner_cik, o.traded_on::text, o.known_on::text, o.value, o.entry_day::text,
                       o.r21, o.r63, o.r126, o.r252, o.x21, o.x63, o.x126, o.x252
                FROM outcome o";
    let rows = match of {
        OutcomesOf::Owner(c) => client.query(
            &format!("{base} WHERE o.owner_cik = $1 ORDER BY o.known_on"),
            &[c],
        )?,
        OutcomesOf::Issuer(c) => client.query(
            &format!(
                "{base} WHERE o.issuer_cik = $1 AND o.kind = 'event'
                       AND o.family <> 'baseline.any_month' ORDER BY o.known_on"
            ),
            &[c],
        )?,
        OutcomesOf::Extremes {
            family,
            best,
            limit,
        } => client.query(
            &format!(
                "{base} WHERE o.family = $1 AND o.x252 IS NOT NULL
                 ORDER BY o.x252 {} LIMIT $2",
                if *best { "DESC" } else { "ASC" }
            ),
            &[family, limit],
        )?,
    };
    Ok(rows
        .iter()
        .map(|r| OutcomeRow {
            kind: r.get(0),
            reference: r.get(1),
            family: r.get(2),
            issuer_cik: r.get(3),
            issuer_name: r.get(4),
            ticker: r
                .get::<_, Option<String>>(5)
                .map(|s| s.trim_end_matches(".us").to_ascii_uppercase()),
            owner_cik: r.get(6),
            traded_on: r.get(7),
            known_on: r.get(8),
            value: r.get(9),
            entry_day: r.get(10),
            returns: std::array::from_fn(|i| r.get(11 + i)),
        })
        .collect())
}

/// A Stooq symbol and its closes: (`YYYY-MM-DD`, close), oldest first.
pub type PriceSeries = (String, Vec<(String, f64)>);

/// A company's daily closes, when its series passed the check.
pub fn prices_for(client: &mut Client, issuer_cik: i64) -> Result<Option<PriceSeries>, StoreError> {
    check_schema(client)?;
    let Some(row) = client.query_opt(
        "SELECT symbol FROM issuer_price_series WHERE issuer_cik = $1 AND status IN ('ok', 'ok_adjusted')",
        &[&issuer_cik],
    )?
    else {
        return Ok(None);
    };
    let symbol: String = row.get(0);
    let days = client
        .query(
            "SELECT day::text, close FROM price_daily WHERE symbol = $1 ORDER BY day",
            &[&symbol],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    Ok(Some((symbol, days)))
}

/// What was imported and checked, for the page's coverage note.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceStatus {
    pub imported_at: Option<String>,
    pub source: Option<String>,
    pub symbols: i64,
    pub first_day: Option<String>,
    pub last_day: Option<String>,
    pub series_ok: i64,
    pub series_mismatch: i64,
    pub series_unchecked: i64,
    pub outcomes: i64,
    pub benchmark: bool,
}

pub fn price_status(client: &mut Client) -> Result<PriceStatus, StoreError> {
    check_schema(client)?;
    let r = client.query_one(
        "SELECT (SELECT to_char(imported_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI') FROM price_import ORDER BY imported_at DESC LIMIT 1),
                (SELECT source FROM price_import ORDER BY imported_at DESC LIMIT 1),
                (SELECT coalesce(max(symbols), 0)::bigint FROM (SELECT symbols FROM price_import ORDER BY imported_at DESC LIMIT 1) x),
                (SELECT first_day::text FROM price_import ORDER BY imported_at DESC LIMIT 1),
                (SELECT last_day::text FROM price_import ORDER BY imported_at DESC LIMIT 1),
                (SELECT count(*) FROM issuer_price_series WHERE status IN ('ok', 'ok_adjusted')),
                (SELECT count(*) FROM issuer_price_series WHERE status = 'mismatch'),
                (SELECT count(*) FROM issuer_price_series WHERE status = 'unchecked'),
                (SELECT count(*) FROM outcome),
                EXISTS (SELECT 1 FROM price_daily WHERE symbol = $1)",
        &[&BENCHMARK],
    )?;
    Ok(PriceStatus {
        imported_at: r.get(0),
        source: r.get(1),
        symbols: r.get(2),
        first_day: r.get(3),
        last_day: r.get(4),
        series_ok: r.get(5),
        series_mismatch: r.get(6),
        series_unchecked: r.get(7),
        outcomes: r.get(8),
        benchmark: r.get(9),
    })
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    #[test]
    fn segment_price_ratios_recovers_forward_and_reverse_splits_and_rejects_wrong_ticker() {
        let end = d("2026-11-24");
        // Forward 10:1 split in mid-2024: pre-split ratio ~10.0, post-split ~1.0.
        let fwd = vec![
            (d("2023-02-01"), 9.95, "form4"),
            (d("2023-08-01"), 10.05, "form4"),
            (d("2024-02-01"), 10.0, "f13"),
            (d("2024-09-01"), 1.01, "form4"),
            (d("2025-03-01"), 0.99, "form4"),
        ];
        let segs = segment_price_ratios(&fwd, end).expect("forward split accepted");
        assert_eq!(segs.len(), 2);
        assert!((segs[0].factor - 10.0).abs() < 0.1);
        assert!((segs[1].factor - 1.0).abs() < 0.1);

        // Post-trade 1:30 reverse split: all trades before split have ratio ~1/30.
        let rev = vec![
            (d("2022-03-01"), 1.0 / 30.0, "form4"),
            (d("2022-06-01"), 1.02 / 30.0, "form4"),
            (d("2022-09-01"), 0.98 / 30.0, "form4"),
        ];
        let segs = segment_price_ratios(&rev, end).expect("reverse split accepted");
        assert_eq!(segs.len(), 1);
        assert!((segs[0].factor - 1.0 / 30.0).abs() < 0.005);

        // Unrelated wrong ticker with wildly drifting ratios -> rejected.
        let wrong = vec![
            (d("2022-01-01"), 0.37, "form4"),
            (d("2022-06-01"), 1.83, "form4"),
            (d("2023-01-01"), 0.61, "form4"),
            (d("2023-06-01"), 4.19, "form4"),
        ];
        assert!(segment_price_ratios(&wrong, end).is_none());
    }

    #[test]
    fn empirical_bayes_shrinks_noisy_extremes_toward_mean() {
        // Two noisy insiders (high variance) and one high-precision insider.
        let shrunk = empirical_bayes_shrink(&[(2.0, 4.0), (-0.5, 4.0), (0.2, 0.01)]);
        assert!(shrunk[0] < 2.0, "noisy outlier shrinks down: {:?}", shrunk);
        assert!(shrunk[1] > -0.5, "noisy low shrinks up: {:?}", shrunk);
    }
}
