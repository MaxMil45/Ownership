//! Form 13F quarter-to-quarter position changes for `fund.new_position@2`,
//! `fund.exit@2` and `fund.big_change@2` (Phase 2 P9).
//!
//! Uses two execution strategies over `f13_position` depending on scope size:
//! * **Targeted** (`<= 500` active managers — e.g. `oe fund-events --cik`,
//!   `--investor`, or incremental `oe alerts --db`): direct primary-key seeks
//!   (`filer_cik = ANY(...)`) and `f13_position_issuer` lookups (sub-second to
//!   a few seconds).
//! * **Full history** (`> 500` active managers — e.g. `oe events-build` or
//!   whole-quarter `oe fund-events`): a few linear sequential scans over the
//!   `f13_position` heap into session-scoped `ON COMMIT DROP` temp tables
//!   instead of thousands of random-I/O index seeks across the 8+ GB table.

use crate::db::{check_schema, StoreError};
use crate::events::{latest_tickers, pg_text_array};
use crate::registry::resolve_identities;
use crate::rows::copy_field;
use oe_core::sha256_hex;
use postgres::{Client, GenericClient};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::time::Instant;

/// Above this many active managers, linear sequential scans over `f13_position`
/// beat per-manager and per-issuer random-I/O index lookups.
const BULK_FILER_THRESHOLD: usize = 500;

/// Which managers and quarters to scan for 13F fund-position events.
#[derive(Debug, Clone, Default)]
pub struct F13EventScope {
    /// Only evaluate these quarter-end dates (`YYYY-MM-DD`). `None` = every
    /// loaded quarter that has an immediately preceding calendar quarter.
    pub periods: Option<Vec<String>>,
    /// Only evaluate these manager CIKs. `None` = every manager that filed
    /// holdings or combination reports in two consecutive quarters.
    pub filers: Option<Vec<i64>>,
    /// Only keep manager-quarter pairs whose effective `filed_on` (on either
    /// quarter) is on or after this date (`YYYY-MM-DD`).
    pub filed_since: Option<String>,
    /// Only keep manager-quarter pairs whose data set was loaded (US Eastern
    /// date) on or after this date (`YYYY-MM-DD`).
    pub loaded_since: Option<String>,
    /// Pre-filter dollar floor matching `FundPositionParams::min_value_usd`.
    pub min_value_usd: f64,
}

/// One candidate quarter-to-quarter position change, ready for
/// `oe_events::detect_fund_positions`.
#[derive(Debug, Clone, PartialEq)]
pub struct F13ChangeRow {
    pub filer_cik: i64,
    pub filer_name: String,
    pub investor_id: Option<String>,
    pub issuer_cik: i64,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub period: String,
    pub prev_period: String,
    pub known_on: String,
    pub loaded_on: String,
    pub accession: String,
    pub amendment_accessions: Vec<String>,
    pub prev_accession: Option<String>,
    pub prev_amendment_accessions: Vec<String>,
    pub shares_before: f64,
    pub shares_after: f64,
    pub value_before: f64,
    pub value_after: f64,
    pub portfolio_before: f64,
    pub portfolio_after: f64,
    pub positions_before: u32,
    pub positions_after: u32,
    pub included_managers_changed: bool,
    pub shares_outstanding_before: Option<f64>,
    pub shares_outstanding_after: Option<f64>,
    pub multi_class: bool,
    pub company_holders_before: u32,
    pub company_holders_after: u32,
    pub company_both_holders_before: u32,
    pub company_both_holders_after: u32,
    pub company_new_holders: u32,
    pub company_exited_holders: u32,
    pub split_factor: Option<f64>,
    pub market_price_ratio: Option<f64>,
}

struct FilerQuarter {
    base_accession: String,
    base_filed_on: String,
    max_filed_on: String,
    has_new_holdings: bool,
    loaded_on: String,
    filer_name: String,
}

struct RawCandidate {
    filer_cik: i64,
    prev_period: String,
    period: String,
    issuer_cik: i64,
    issuer_name: String,
    shares_before: f64,
    shares_after: f64,
    value_before: f64,
    value_after: f64,
    portfolio_before: f64,
    portfolio_after: f64,
    positions_before: u32,
    positions_after: u32,
    prev_pos_filed_on: Option<String>,
    curr_pos_filed_on: Option<String>,
}

#[derive(Default)]
struct CompanyStats {
    holders_before: u32,
    holders_after: u32,
    both_holders_before: u32,
    both_holders_after: u32,
    new_holders: u32,
    exited_holders: u32,
    multi_class: bool,
    split_factor: Option<f64>,
    market_price_ratio: Option<f64>,
}

use crate::rows::period_months;

/// Infers `(split_factor, split_adjusted_market_price_ratio)` from common-holder
/// medians (`common_n >= 5`). A split is only accepted when `med_share` falls
/// outside `[0.85, 1.15]` AND `med_price` moves in the opposite direction so
/// that `med_share * med_price` stays roughly flat (`[0.60, 1.60]`), preventing
/// secondary offerings or correlated buying from being mistaken for a split.
pub(crate) fn infer_split_and_mpr(
    common_n: i32,
    med_share: Option<f64>,
    med_price: Option<f64>,
) -> (Option<f64>, Option<f64>) {
    if common_n < 5 {
        return (None, None);
    }
    let mp = med_price.filter(|m| m.is_finite() && *m > 0.0);
    // A usual split ratio is read as one even when the price also moved a lot.
    let usual = match (med_share, mp) {
        (Some(s), Some(p)) => crate::f13_moves::split_factor(common_n.into(), s, p),
        _ => None,
    };
    let split = usual.or(
        match (med_share.filter(|s| s.is_finite() && *s > 0.0), mp) {
            (Some(s), Some(p)) if (s > 1.15 && p <= 0.85) || (s < 0.85 && p >= 1.15) => {
                let prod = s * p;
                (0.60..=1.60).contains(&prod).then_some(s)
            }
            _ => None,
        },
    );
    let mpr = mp.map(|m| m * split.unwrap_or(1.0));
    (split, mpr)
}

fn candidate_from_row(r: &postgres::Row) -> RawCandidate {
    RawCandidate {
        filer_cik: r.get(0),
        prev_period: r.get(1),
        period: r.get(2),
        issuer_cik: r.get(3),
        issuer_name: r.get(4),
        shares_before: r.get(5),
        shares_after: r.get(6),
        value_before: r.get(7),
        value_after: r.get(8),
        portfolio_before: r.get(9),
        portfolio_after: r.get(10),
        positions_before: r.get::<_, i32>(11).max(0) as u32,
        positions_after: r.get::<_, i32>(12).max(0) as u32,
        prev_pos_filed_on: r.get(13),
        curr_pos_filed_on: r.get(14),
    }
}

fn stats_from_row(r: &postgres::Row) -> ((i64, String, String), CompanyStats) {
    let common_n: i32 = r.get(10);
    let (split_factor, market_price_ratio) = infer_split_and_mpr(common_n, r.get(11), r.get(12));
    (
        (r.get(0), r.get(1), r.get(2)),
        CompanyStats {
            holders_before: r.get::<_, i32>(3).max(0) as u32,
            holders_after: r.get::<_, i32>(4).max(0) as u32,
            both_holders_before: r.get::<_, i32>(5).max(0) as u32,
            both_holders_after: r.get::<_, i32>(6).max(0) as u32,
            new_holders: r.get::<_, i32>(7).max(0) as u32,
            exited_holders: r.get::<_, i32>(8).max(0) as u32,
            multi_class: r.get(9),
            split_factor,
            market_price_ratio,
        },
    )
}

type StatsMap = HashMap<(i64, String, String), CompanyStats>;
type ScanOutput = (Vec<RawCandidate>, StatsMap);

/// Fast indexed path for targeted scopes (`<= 500` active managers): direct PK
/// seeks on `f13_position` and `f13_position_issuer` lookups.
fn scan_targeted(
    client: &mut Client,
    active_by_filer: &BTreeMap<i64, Vec<(String, String)>>,
    min_val: f64,
) -> Result<ScanOutput, StoreError> {
    let active_filer_list: Vec<i64> = active_by_filer.keys().copied().collect();
    let cut_pre_floor = min_val / 2.0;
    let mut raw_candidates: Vec<RawCandidate> = Vec::new();

    for chunk in active_filer_list.chunks(250) {
        let chunk_ciks: Vec<i64> = chunk.to_vec();
        let mut ap_filers: Vec<i64> = Vec::new();
        let mut ap_prevs: Vec<String> = Vec::new();
        let mut ap_currs: Vec<String> = Vec::new();
        let mut chunk_periods: BTreeSet<String> = BTreeSet::new();
        for &cik in chunk {
            for (prev_p, curr_p) in &active_by_filer[&cik] {
                ap_filers.push(cik);
                ap_prevs.push(prev_p.clone());
                ap_currs.push(curr_p.clone());
                chunk_periods.insert(prev_p.clone());
                chunk_periods.insert(curr_p.clone());
            }
        }
        let chunk_period_list: Vec<String> = chunk_periods.into_iter().collect();
        let rows = client.query(
            "WITH active(filer_cik, prev_period, period) AS (
                 SELECT * FROM unnest($3::bigint[], $4::text[]::date[], $5::text[]::date[])
             ),
             raw AS (
                 SELECT filer_cik, period, issuer_cik, issuer_name,
                        shares, value_usd, filed_on, shares_suspect
                 FROM f13_position
                 WHERE filer_cik = ANY($1)
                   AND period = ANY($2::text[]::date[])
                   AND put_call IS NULL AND share_type = 'SH'
             ),
             port AS (
                 SELECT filer_cik, period,
                        coalesce(sum(value_usd) FILTER (WHERE NOT shares_suspect), 0.0)::float8 AS portfolio_usd,
                        count(*) FILTER (WHERE issuer_cik IS NOT NULL AND NOT shares_suspect)::int AS linked_positions
                 FROM raw
                 GROUP BY filer_cik, period
             ),
             agg AS (
                 SELECT filer_cik, period, issuer_cik,
                        min(issuer_name) AS issuer_name,
                        sum(shares)::float8 AS shares,
                        sum(value_usd)::float8 AS value_usd,
                        bool_or(shares_suspect) AS any_suspect,
                        max(filed_on)::text AS pos_filed_on
                 FROM raw
                 WHERE issuer_cik IS NOT NULL
                 GROUP BY filer_cik, period, issuer_cik
             ),
             joined AS (
                 SELECT coalesce(c.filer_cik, p.filer_cik) AS filer_cik,
                        coalesce(c.prev_period, p.prev_period) AS prev_period,
                        coalesce(c.period, p.period) AS period,
                        coalesce(c.issuer_cik, p.issuer_cik) AS issuer_cik,
                        coalesce(c.issuer_name, p.issuer_name) AS issuer_name,
                        coalesce(p.shares, 0.0)::float8 AS shares_before,
                        coalesce(c.shares, 0.0)::float8 AS shares_after,
                        coalesce(p.value_usd, 0.0)::float8 AS value_before,
                        coalesce(c.value_usd, 0.0)::float8 AS value_after,
                        coalesce(p.any_suspect, false) OR coalesce(c.any_suspect, false) AS any_suspect,
                        p.pos_filed_on AS prev_pos_filed_on,
                        c.pos_filed_on AS curr_pos_filed_on
                 FROM (
                     SELECT a.filer_cik, ap.prev_period, ap.period, a.issuer_cik, a.issuer_name,
                            a.shares, a.value_usd, a.any_suspect, a.pos_filed_on
                     FROM agg a JOIN active ap ON ap.filer_cik = a.filer_cik AND ap.period = a.period
                 ) c
                 FULL OUTER JOIN (
                     SELECT a.filer_cik, ap.prev_period, ap.period, a.issuer_cik, a.issuer_name,
                            a.shares, a.value_usd, a.any_suspect, a.pos_filed_on
                     FROM agg a JOIN active ap ON ap.filer_cik = a.filer_cik AND ap.prev_period = a.period
                 ) p
                   ON p.filer_cik = c.filer_cik AND p.period = c.period AND p.issuer_cik = c.issuer_cik
             )
             SELECT j.filer_cik, j.prev_period::text, j.period::text, j.issuer_cik, j.issuer_name,
                    j.shares_before, j.shares_after, j.value_before, j.value_after,
                    coalesce(pp_port.portfolio_usd, 0.0)::float8,
                    coalesce(pc.portfolio_usd, 0.0)::float8,
                    coalesce(pp_port.linked_positions, 0)::int,
                    coalesce(pc.linked_positions, 0)::int,
                    j.prev_pos_filed_on, j.curr_pos_filed_on
             FROM joined j
             LEFT JOIN port pp_port ON pp_port.filer_cik = j.filer_cik AND pp_port.period = j.prev_period
             LEFT JOIN port pc ON pc.filer_cik = j.filer_cik AND pc.period = j.period
             WHERE NOT j.any_suspect
               AND (
                   (j.shares_before = 0 AND j.shares_after > 0 AND j.value_after >= $6)
                OR (j.shares_after = 0 AND j.shares_before > 0 AND j.value_before >= $6)
                OR (j.shares_before > 0 AND j.shares_after > 0
                    AND greatest(
                        j.value_before,
                        j.value_after,
                        j.shares_before * (j.value_after / NULLIF(j.shares_after, 0))
                    ) >= $7
                    AND (j.shares_after >= j.shares_before * 1.35
                      OR j.shares_after <= j.shares_before * 0.70
                      OR j.value_after >= j.value_before * 1.35
                      OR j.value_after <= j.value_before * 0.70))
               )",
            &[
                &chunk_ciks,
                &chunk_period_list,
                &ap_filers,
                &ap_prevs,
                &ap_currs,
                &min_val,
                &cut_pre_floor,
            ],
        )?;
        raw_candidates.extend(rows.iter().map(candidate_from_row));
    }

    if raw_candidates.is_empty() {
        return Ok((raw_candidates, HashMap::new()));
    }

    let targets: Vec<(i64, String, String)> = raw_candidates
        .iter()
        .map(|c| (c.issuer_cik, c.prev_period.clone(), c.period.clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut stats_map: HashMap<(i64, String, String), CompanyStats> =
        HashMap::with_capacity(targets.len());
    for chunk in targets.chunks(250) {
        let t_issuers: Vec<i64> = chunk.iter().map(|t| t.0).collect();
        let t_prevs: Vec<String> = chunk.iter().map(|t| t.1.clone()).collect();
        let t_currs: Vec<String> = chunk.iter().map(|t| t.2.clone()).collect();
        let t_periods: Vec<String> = chunk
            .iter()
            .flat_map(|t| [t.1.clone(), t.2.clone()])
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        for r in client.query(
            "WITH targets(issuer_cik, prev_period, period) AS (
                 SELECT * FROM unnest($1::bigint[], $2::text[]::date[], $3::text[]::date[])
             ),
             filed AS (
                 SELECT DISTINCT filer_cik, period
                 FROM f13_filing
                 WHERE period = ANY($4::text[]::date[])
                   AND report_type <> '13F NOTICE'
             ),
             curr_raw AS (
                 SELECT t.issuer_cik, t.prev_period, t.period, p.filer_cik,
                        p.security_key, p.shares, p.value_usd, p.shares_suspect
                 FROM targets t
                 JOIN f13_position p ON p.issuer_cik = t.issuer_cik AND p.period = t.period
                 WHERE p.put_call IS NULL AND p.share_type = 'SH'
             ),
             prev_raw AS (
                 SELECT t.issuer_cik, t.prev_period, t.period, p.filer_cik,
                        p.security_key, p.shares, p.value_usd, p.shares_suspect
                 FROM targets t
                 JOIN f13_position p ON p.issuer_cik = t.issuer_cik AND p.period = t.prev_period
                 WHERE p.put_call IS NULL AND p.share_type = 'SH'
             ),
             key_shares AS (
                 SELECT issuer_cik, prev_period, period, 'c' AS side, security_key,
                        sum(shares) FILTER (WHERE NOT shares_suspect) AS ks,
                        sum(sum(shares) FILTER (WHERE NOT shares_suspect)) OVER (PARTITION BY issuer_cik, prev_period, period) AS tot
                 FROM curr_raw GROUP BY 1, 2, 3, 5
                 UNION ALL
                 SELECT issuer_cik, prev_period, period, 'p' AS side, security_key,
                        sum(shares) FILTER (WHERE NOT shares_suspect) AS ks,
                        sum(sum(shares) FILTER (WHERE NOT shares_suspect)) OVER (PARTITION BY issuer_cik, prev_period, period) AS tot
                 FROM prev_raw GROUP BY 1, 2, 3, 5
             ),
             mc_keys AS (
                 SELECT issuer_cik, prev_period, period,
                        (count(*) FILTER (WHERE side = 'c' AND tot > 0 AND ks >= tot * 0.05) > 1
                      OR count(*) FILTER (WHERE side = 'p' AND tot > 0 AND ks >= tot * 0.05) > 1) AS has_multi_keys
                 FROM key_shares GROUP BY 1, 2, 3
             ),
             curr AS (
                 SELECT issuer_cik, prev_period, period, filer_cik,
                        sum(shares)::float8 AS shares,
                        sum(value_usd)::float8 AS value_usd,
                        bool_or(shares_suspect) AS any_suspect,
                        count(DISTINCT security_key)::int AS classes
                 FROM curr_raw GROUP BY 1, 2, 3, 4
             ),
             prev AS (
                 SELECT issuer_cik, prev_period, period, filer_cik,
                        sum(shares)::float8 AS shares,
                        sum(value_usd)::float8 AS value_usd,
                        bool_or(shares_suspect) AS any_suspect,
                        count(DISTINCT security_key)::int AS classes
                 FROM prev_raw GROUP BY 1, 2, 3, 4
             ),
             joined AS (
                 SELECT coalesce(c.issuer_cik, p.issuer_cik) AS issuer_cik,
                        coalesce(c.prev_period, p.prev_period) AS prev_period,
                        coalesce(c.period, p.period) AS period,
                        coalesce(c.filer_cik, p.filer_cik) AS filer_cik,
                        p.shares AS prev_shares, p.value_usd AS prev_val,
                        c.shares AS curr_shares, c.value_usd AS curr_val,
                        coalesce(p.any_suspect, false) AS prev_sus,
                        coalesce(c.any_suspect, false) AS curr_sus,
                        coalesce(p.classes, 0) AS prev_classes,
                        coalesce(c.classes, 0) AS curr_classes,
                        (fp.filer_cik IS NOT NULL) AS filed_prev,
                        (fc.filer_cik IS NOT NULL) AS filed_curr
                 FROM curr c
                 FULL OUTER JOIN prev p
                   ON p.issuer_cik = c.issuer_cik AND p.period = c.period AND p.filer_cik = c.filer_cik
                 LEFT JOIN filed fp
                   ON fp.filer_cik = coalesce(c.filer_cik, p.filer_cik)
                  AND fp.period = coalesce(c.prev_period, p.prev_period)
                 LEFT JOIN filed fc
                   ON fc.filer_cik = coalesce(c.filer_cik, p.filer_cik)
                  AND fc.period = coalesce(c.period, p.period)
             )
             SELECT j.issuer_cik, j.prev_period::text, j.period::text,
                    count(*) FILTER (WHERE j.prev_shares IS NOT NULL)::int,
                    count(*) FILTER (WHERE j.curr_shares IS NOT NULL)::int,
                    count(*) FILTER (WHERE j.prev_shares IS NOT NULL AND j.filed_prev AND j.filed_curr)::int,
                    count(*) FILTER (WHERE j.curr_shares IS NOT NULL AND j.filed_prev AND j.filed_curr)::int,
                    count(*) FILTER (WHERE j.prev_shares IS NULL AND j.curr_shares IS NOT NULL AND j.filed_prev AND j.filed_curr)::int,
                    count(*) FILTER (WHERE j.curr_shares IS NULL AND j.prev_shares IS NOT NULL AND j.filed_prev AND j.filed_curr)::int,
                    (max(j.prev_classes) > 1 OR max(j.curr_classes) > 1 OR coalesce(bool_or(mk.has_multi_keys), false)),
                    count(*) FILTER (WHERE j.prev_shares > 0 AND j.curr_shares > 0 AND j.prev_val > 0 AND j.curr_val > 0 AND NOT j.prev_sus AND NOT j.curr_sus)::int,
                    percentile_cont(0.5) WITHIN GROUP (ORDER BY j.curr_shares / j.prev_shares)
                        FILTER (WHERE j.prev_shares > 0 AND j.curr_shares > 0 AND j.prev_val > 0 AND j.curr_val > 0 AND NOT j.prev_sus AND NOT j.curr_sus),
                    percentile_cont(0.5) WITHIN GROUP (ORDER BY (j.curr_val / j.curr_shares) / (j.prev_val / j.prev_shares))
                        FILTER (WHERE j.prev_shares > 0 AND j.curr_shares > 0 AND j.prev_val > 0 AND j.curr_val > 0 AND NOT j.prev_sus AND NOT j.curr_sus)
             FROM joined j
             LEFT JOIN mc_keys mk
               ON mk.issuer_cik = j.issuer_cik AND mk.prev_period = j.prev_period AND mk.period = j.period
             GROUP BY 1, 2, 3",
            &[&t_issuers, &t_prevs, &t_currs, &t_periods],
        )? {
            let (k, v) = stats_from_row(&r);
            stats_map.insert(k, v);
        }
    }
    Ok((raw_candidates, stats_map))
}

/// Fast sequential-scan path for wide scopes (`> 500` active managers, e.g.
/// `oe events-build` over 50M rows): replaces thousands of random-I/O index
/// reads with three linear heap scans into `ON COMMIT DROP` temp tables.
fn scan_bulk(
    client: &mut Client,
    active_by_filer: &BTreeMap<i64, Vec<(String, String)>>,
    scan_periods: &[String],
    quarter_pairs: &[(String, String)],
    min_val: f64,
) -> Result<ScanOutput, StoreError> {
    let t0 = Instant::now();
    let mut tx = client.transaction()?;
    // Force linear Hash Joins instead of Nested Loop random index scans over
    // the multi-GB f13_position heap (random_page_cost=1.1 otherwise tempts
    // the planner into tens of thousands of random index lookups). Automatically
    // resets on tx.commit().
    tx.batch_execute("SET LOCAL work_mem = '128MB'; SET LOCAL enable_nestloop = off;")?;

    // Pass 1: per-(filer_cik, period) portfolio totals and linked position counts
    // via a Parallel Seq Scan + Parallel HashAggregate (no COUNT DISTINCT).
    tx.execute(
        "CREATE TEMP TABLE f13_ev_port ON COMMIT DROP AS
         SELECT filer_cik, period,
                coalesce(sum(value_usd) FILTER (WHERE NOT shares_suspect), 0.0)::float8 AS portfolio_usd,
                count(*) FILTER (WHERE issuer_cik IS NOT NULL AND NOT shares_suspect)::int AS linked_positions
         FROM f13_position
         WHERE put_call IS NULL AND share_type = 'SH'
           AND period = ANY($1::text[]::date[])
         GROUP BY 1, 2",
        &[&scan_periods],
    )?;
    tx.batch_execute("ALTER TABLE f13_ev_port ADD PRIMARY KEY (filer_cik, period);")?;
    eprintln!(
        "13F scan [1/4]: manager portfolio totals ready ({:.0} s)",
        t0.elapsed().as_secs_f64()
    );

    // Pass 2: every (filer_cik, issuer_cik) that ever reached >= min_val / 4
    // in any active quarter, so even a 99% cut down to $100 keeps both quarters
    // in f13_ev_pos (never turning a cut into a fake exit).
    let pair_floor = (min_val / 4.0).max(0.0);
    tx.execute(
        "CREATE TEMP TABLE f13_ev_big_pair ON COMMIT DROP AS
         SELECT filer_cik, issuer_cik
         FROM f13_position
         WHERE put_call IS NULL AND share_type = 'SH'
           AND issuer_cik IS NOT NULL
           AND period = ANY($1::text[]::date[])
           AND value_usd >= $2
         GROUP BY 1, 2",
        &[&scan_periods, &pair_floor],
    )?;
    tx.batch_execute("ANALYZE f13_ev_big_pair;")?;

    // Pass 3: ONE linear scan of f13_position hash-joined to f13_ev_big_pair,
    // aggregating (filer_cik, period, issuer_cik) across share classes.
    tx.execute(
        "CREATE TEMP TABLE f13_ev_pos ON COMMIT DROP AS
         SELECT p.filer_cik, p.period, p.issuer_cik,
                min(p.issuer_name) AS issuer_name,
                sum(p.shares)::float8 AS shares,
                sum(p.value_usd)::float8 AS value_usd,
                bool_or(p.shares_suspect) AS any_suspect,
                max(p.filed_on)::text AS pos_filed_on
         FROM f13_position p
         JOIN f13_ev_big_pair b ON b.filer_cik = p.filer_cik AND b.issuer_cik = p.issuer_cik
         WHERE p.put_call IS NULL AND p.share_type = 'SH'
           AND p.issuer_cik IS NOT NULL
           AND p.period = ANY($1::text[]::date[])
         GROUP BY 1, 2, 3",
        &[&scan_periods],
    )?;
    tx.batch_execute(
        "CREATE INDEX ON f13_ev_pos (period, filer_cik, issuer_cik);
         ANALYZE f13_ev_pos;
         CREATE TEMP TABLE f13_ev_active (
             filer_cik BIGINT NOT NULL,
             prev_period DATE NOT NULL,
             period DATE NOT NULL,
             PRIMARY KEY (period, filer_cik)
         ) ON COMMIT DROP;",
    )?;

    // Populate active (filer_cik, prev_period, period) triples in chunks.
    let mut all_active: Vec<(i64, String, String)> = Vec::new();
    for (&cik, pairs) in active_by_filer {
        for (prev_p, curr_p) in pairs {
            all_active.push((cik, prev_p.clone(), curr_p.clone()));
        }
    }
    for chunk in all_active.chunks(20_000) {
        let f_col: Vec<i64> = chunk.iter().map(|x| x.0).collect();
        let p_col: Vec<String> = chunk.iter().map(|x| x.1.clone()).collect();
        let c_col: Vec<String> = chunk.iter().map(|x| x.2.clone()).collect();
        tx.execute(
            "INSERT INTO f13_ev_active (filer_cik, prev_period, period)
             SELECT * FROM unnest($1::bigint[], $2::text[]::date[], $3::text[]::date[])",
            &[&f_col, &p_col, &c_col],
        )?;
    }
    tx.batch_execute("ANALYZE f13_ev_active;")?;

    // Extract candidates one quarter pair at a time from compact f13_ev_pos.
    let cut_pre_floor = min_val / 2.0;
    let mut raw_candidates: Vec<RawCandidate> = Vec::new();
    for (prev_p, curr_p) in quarter_pairs {
        let rows = tx.query(
            "WITH act AS (
                 SELECT filer_cik FROM f13_ev_active WHERE period = $2::text::date
             ),
             c AS (
                 SELECT p.filer_cik, p.issuer_cik, p.issuer_name, p.shares, p.value_usd, p.any_suspect, p.pos_filed_on
                 FROM f13_ev_pos p JOIN act USING (filer_cik)
                 WHERE p.period = $2::text::date
             ),
             pr AS (
                 SELECT p.filer_cik, p.issuer_cik, p.issuer_name, p.shares, p.value_usd, p.any_suspect, p.pos_filed_on
                 FROM f13_ev_pos p JOIN act USING (filer_cik)
                 WHERE p.period = $1::text::date
             ),
             joined AS (
                 SELECT coalesce(c.filer_cik, pr.filer_cik) AS filer_cik,
                        $1::text::date AS prev_period,
                        $2::text::date AS period,
                        coalesce(c.issuer_cik, pr.issuer_cik) AS issuer_cik,
                        coalesce(c.issuer_name, pr.issuer_name) AS issuer_name,
                        coalesce(pr.shares, 0.0)::float8 AS shares_before,
                        coalesce(c.shares, 0.0)::float8 AS shares_after,
                        coalesce(pr.value_usd, 0.0)::float8 AS value_before,
                        coalesce(c.value_usd, 0.0)::float8 AS value_after,
                        coalesce(pr.any_suspect, false) OR coalesce(c.any_suspect, false) AS any_suspect,
                        pr.pos_filed_on AS prev_pos_filed_on,
                        c.pos_filed_on AS curr_pos_filed_on
                 FROM c
                 FULL OUTER JOIN pr ON pr.filer_cik = c.filer_cik AND pr.issuer_cik = c.issuer_cik
             )
             SELECT j.filer_cik, j.prev_period::text, j.period::text, j.issuer_cik, j.issuer_name,
                    j.shares_before, j.shares_after, j.value_before, j.value_after,
                    coalesce(pp_port.portfolio_usd, 0.0)::float8,
                    coalesce(pc.portfolio_usd, 0.0)::float8,
                    coalesce(pp_port.linked_positions, 0)::int,
                    coalesce(pc.linked_positions, 0)::int,
                    j.prev_pos_filed_on, j.curr_pos_filed_on
             FROM joined j
             LEFT JOIN f13_ev_port pp_port ON pp_port.filer_cik = j.filer_cik AND pp_port.period = j.prev_period
             LEFT JOIN f13_ev_port pc ON pc.filer_cik = j.filer_cik AND pc.period = j.period
             WHERE NOT j.any_suspect
               AND (
                   (j.shares_before = 0 AND j.shares_after > 0 AND j.value_after >= $3)
                OR (j.shares_after = 0 AND j.shares_before > 0 AND j.value_before >= $3)
                OR (j.shares_before > 0 AND j.shares_after > 0
                    AND greatest(
                        j.value_before,
                        j.value_after,
                        j.shares_before * (j.value_after / NULLIF(j.shares_after, 0))
                    ) >= $4
                    AND (j.shares_after >= j.shares_before * 1.35
                      OR j.shares_after <= j.shares_before * 0.70
                      OR j.value_after >= j.value_before * 1.35
                      OR j.value_after <= j.value_before * 0.70))
               )",
            &[prev_p, curr_p, &min_val, &cut_pre_floor],
        )?;
        raw_candidates.extend(rows.iter().map(candidate_from_row));
    }

    eprintln!(
        "13F scan [2/4]: {} candidate change(s) extracted across {} quarter pair(s) ({:.0} s)",
        raw_candidates.len(),
        quarter_pairs.len(),
        t0.elapsed().as_secs_f64()
    );

    if raw_candidates.is_empty() {
        tx.commit()?;
        return Ok((raw_candidates, HashMap::new()));
    }

    // Pass 4a: multi-class flag per (issuer_cik, period) directly via a
    // Parallel Seq Scan (no temp-table join, ~120k output rows).
    tx.execute(
        "CREATE TEMP TABLE f13_ev_mc ON COMMIT DROP AS
         WITH ks AS (
             SELECT issuer_cik, period, security_key,
                    sum(shares) FILTER (WHERE NOT shares_suspect) AS s,
                    sum(sum(shares) FILTER (WHERE NOT shares_suspect)) OVER (PARTITION BY issuer_cik, period) AS tot
             FROM f13_position
             WHERE put_call IS NULL AND share_type = 'SH'
               AND issuer_cik IS NOT NULL
               AND period = ANY($1::text[]::date[])
             GROUP BY 1, 2, 3
         )
         SELECT issuer_cik, period,
                (count(*) FILTER (WHERE tot > 0 AND s >= tot * 0.05) > 1) AS multi_keys
         FROM ks GROUP BY 1, 2",
        &[&scan_periods],
    )?;
    tx.batch_execute("ALTER TABLE f13_ev_mc ADD PRIMARY KEY (issuer_cik, period);")?;

    // Pass 4b: ONE linear Hash Join of f13_position against f13_ev_target_ip
    // (enable_nestloop=off prevents Nested Loop random index scans) aggregating
    // straight into compact (period, issuer_cik, filer_cik) rows; count(*) is
    // exact for distinct security_key because f13_position's PK includes security_key.
    let target_pairs: BTreeSet<(i64, String, String)> = raw_candidates
        .iter()
        .map(|c| (c.issuer_cik, c.prev_period.clone(), c.period.clone()))
        .collect();
    let target_ip: Vec<(i64, String)> = target_pairs
        .iter()
        .flat_map(|(ic, prev_p, curr_p)| [(*ic, prev_p.clone()), (*ic, curr_p.clone())])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    tx.batch_execute(
        "CREATE TEMP TABLE f13_ev_target_ip (
             issuer_cik BIGINT NOT NULL,
             period DATE NOT NULL,
             PRIMARY KEY (issuer_cik, period)
         ) ON COMMIT DROP;",
    )?;
    for chunk in target_ip.chunks(20_000) {
        let ic_col: Vec<i64> = chunk.iter().map(|x| x.0).collect();
        let p_col: Vec<String> = chunk.iter().map(|x| x.1.clone()).collect();
        tx.execute(
            "INSERT INTO f13_ev_target_ip (issuer_cik, period)
             SELECT * FROM unnest($1::bigint[], $2::text[]::date[])",
            &[&ic_col, &p_col],
        )?;
    }
    tx.batch_execute("ANALYZE f13_ev_target_ip;")?;

    tx.batch_execute(
        "CREATE TEMP TABLE f13_ev_tpos ON COMMIT DROP AS
         SELECT p.period, p.issuer_cik, p.filer_cik,
                sum(p.shares)::float8 AS shares,
                sum(p.value_usd)::float8 AS value_usd,
                bool_or(p.shares_suspect) AS any_suspect,
                count(*)::int AS classes
         FROM f13_position p
         JOIN f13_ev_target_ip t ON t.issuer_cik = p.issuer_cik AND t.period = p.period
         WHERE p.put_call IS NULL AND p.share_type = 'SH'
         GROUP BY 1, 2, 3;
         CREATE INDEX ON f13_ev_tpos (period);
         ANALYZE f13_ev_tpos;",
    )?;
    eprintln!(
        "13F scan [3/4]: issuer holder table ready ({:.0} s)",
        t0.elapsed().as_secs_f64()
    );

    tx.execute(
        "CREATE TEMP TABLE f13_ev_filed ON COMMIT DROP AS
         SELECT DISTINCT filer_cik, period
         FROM f13_filing
         WHERE period = ANY($1::text[]::date[])
           AND report_type <> '13F NOTICE'",
        &[&scan_periods],
    )?;
    tx.batch_execute("ALTER TABLE f13_ev_filed ADD PRIMARY KEY (period, filer_cik);")?;

    // Pass 4c: compute company_stats one quarter pair at a time from f13_ev_tpos.
    let mut by_qpair: BTreeMap<(String, String), Vec<i64>> = BTreeMap::new();
    for (ic, prev_p, curr_p) in target_pairs {
        by_qpair.entry((prev_p, curr_p)).or_default().push(ic);
    }
    let mut stats_map: HashMap<(i64, String, String), CompanyStats> = HashMap::new();
    for ((prev_p, curr_p), issuers) in by_qpair {
        for r in tx.query(
            "WITH t(issuer_cik) AS (SELECT unnest($1::bigint[])),
             c AS (
                 SELECT p.issuer_cik, p.filer_cik, p.shares, p.value_usd, p.any_suspect, p.classes
                 FROM f13_ev_tpos p JOIN t USING (issuer_cik)
                 WHERE p.period = $3::text::date
             ),
             pr AS (
                 SELECT p.issuer_cik, p.filer_cik, p.shares, p.value_usd, p.any_suspect, p.classes
                 FROM f13_ev_tpos p JOIN t USING (issuer_cik)
                 WHERE p.period = $2::text::date
             ),
             joined AS (
                 SELECT coalesce(c.issuer_cik, pr.issuer_cik) AS issuer_cik,
                        coalesce(c.filer_cik, pr.filer_cik) AS filer_cik,
                        pr.shares AS prev_shares, pr.value_usd AS prev_val,
                        c.shares AS curr_shares, c.value_usd AS curr_val,
                        coalesce(pr.any_suspect, false) AS prev_sus,
                        coalesce(c.any_suspect, false) AS curr_sus,
                        coalesce(pr.classes, 0) AS prev_classes,
                        coalesce(c.classes, 0) AS curr_classes,
                        (fp.filer_cik IS NOT NULL) AS filed_prev,
                        (fc.filer_cik IS NOT NULL) AS filed_curr
                 FROM c
                 FULL OUTER JOIN pr ON pr.issuer_cik = c.issuer_cik AND pr.filer_cik = c.filer_cik
                 LEFT JOIN f13_ev_filed fp ON fp.period = $2::text::date AND fp.filer_cik = coalesce(c.filer_cik, pr.filer_cik)
                 LEFT JOIN f13_ev_filed fc ON fc.period = $3::text::date AND fc.filer_cik = coalesce(c.filer_cik, pr.filer_cik)
             )
             SELECT j.issuer_cik, $2::text, $3::text,
                    count(*) FILTER (WHERE j.prev_shares IS NOT NULL)::int,
                    count(*) FILTER (WHERE j.curr_shares IS NOT NULL)::int,
                    count(*) FILTER (WHERE j.prev_shares IS NOT NULL AND j.filed_prev AND j.filed_curr)::int,
                    count(*) FILTER (WHERE j.curr_shares IS NOT NULL AND j.filed_prev AND j.filed_curr)::int,
                    count(*) FILTER (WHERE j.prev_shares IS NULL AND j.curr_shares IS NOT NULL AND j.filed_prev AND j.filed_curr)::int,
                    count(*) FILTER (WHERE j.curr_shares IS NULL AND j.prev_shares IS NOT NULL AND j.filed_prev AND j.filed_curr)::int,
                    (max(j.prev_classes) > 1 OR max(j.curr_classes) > 1
                     OR coalesce(bool_or(mc1.multi_keys), false) OR coalesce(bool_or(mc2.multi_keys), false)),
                    count(*) FILTER (WHERE j.prev_shares > 0 AND j.curr_shares > 0 AND j.prev_val > 0 AND j.curr_val > 0 AND NOT j.prev_sus AND NOT j.curr_sus)::int,
                    percentile_cont(0.5) WITHIN GROUP (ORDER BY j.curr_shares / j.prev_shares)
                        FILTER (WHERE j.prev_shares > 0 AND j.curr_shares > 0 AND j.prev_val > 0 AND j.curr_val > 0 AND NOT j.prev_sus AND NOT j.curr_sus),
                    percentile_cont(0.5) WITHIN GROUP (ORDER BY (j.curr_val / j.curr_shares) / (j.prev_val / j.prev_shares))
                        FILTER (WHERE j.prev_shares > 0 AND j.curr_shares > 0 AND j.prev_val > 0 AND j.curr_val > 0 AND NOT j.prev_sus AND NOT j.curr_sus)
             FROM joined j
             LEFT JOIN f13_ev_mc mc1 ON mc1.issuer_cik = j.issuer_cik AND mc1.period = $2::text::date
             LEFT JOIN f13_ev_mc mc2 ON mc2.issuer_cik = j.issuer_cik AND mc2.period = $3::text::date
             GROUP BY 1",
            &[&issuers, &prev_p, &curr_p],
        )? {
            let (k, v) = stats_from_row(&r);
            stats_map.insert(k, v);
        }
    }

    tx.commit()?;
    eprintln!(
        "13F scan [4/4]: company stats computed for {} (issuer, quarter) pairs ({:.0} s total)",
        stats_map.len(),
        t0.elapsed().as_secs_f64()
    );
    Ok((raw_candidates, stats_map))
}

/// Loads candidate quarter-to-quarter 13F position changes matching `scope`.
pub fn f13_position_changes(
    client: &mut Client,
    scope: &F13EventScope,
) -> Result<Vec<F13ChangeRow>, StoreError> {
    check_schema(client)?;

    // 1. Consecutive calendar quarters present in f13_period.
    let periods: Vec<String> = client
        .query("SELECT period::text FROM f13_period ORDER BY period", &[])?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let want_periods: Option<HashSet<&str>> = scope
        .periods
        .as_ref()
        .map(|ps| ps.iter().map(String::as_str).collect());
    let mut quarter_pairs: Vec<(String, String)> = Vec::new();
    for w in periods.windows(2) {
        if period_months(&w[1]) - period_months(&w[0]) == 3
            && want_periods
                .as_ref()
                .is_none_or(|set| set.contains(w[1].as_str()))
        {
            quarter_pairs.push((w[0].clone(), w[1].clone()));
        }
    }
    if quarter_pairs.is_empty() {
        return Ok(Vec::new());
    }
    let all_periods: Vec<String> = quarter_pairs
        .iter()
        .flat_map(|(a, b)| [a.clone(), b.clone()])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    // 2. Effective holdings/combination filings from f13_filing (not 13F NOTICE).
    let fq_rows = match &scope.filers {
        Some(filers) if filers.is_empty() => return Ok(Vec::new()),
        Some(filers) => client.query(
            "WITH reports AS (
                 SELECT f.accession, f.filer_cik, f.filer_name, f.period, f.filed_on,
                        f.is_amendment, f.amendment_type,
                        (ds.loaded_at AT TIME ZONE 'America/New_York')::date AS loaded_on
                 FROM f13_filing f
                 JOIN f13_data_set ds ON ds.name = f.data_set
                 WHERE f.period = ANY($1::text[]::date[])
                   AND f.filer_cik = ANY($2)
                   AND f.report_type <> '13F NOTICE'
             ), base AS (
                 SELECT DISTINCT ON (filer_cik, period)
                        filer_cik, period, accession, filed_on, filer_name, loaded_on
                 FROM reports
                 WHERE NOT is_amendment OR coalesce(amendment_type, '') <> 'NEW HOLDINGS'
                 ORDER BY filer_cik, period, filed_on DESC, accession DESC
             ), new_h AS (
                 SELECT r.filer_cik, r.period, max(r.filed_on) AS nh_filed_on, max(r.loaded_on) AS nh_loaded_on
                 FROM reports r
                 JOIN base b USING (filer_cik, period)
                 WHERE r.is_amendment AND r.amendment_type = 'NEW HOLDINGS'
                   AND (r.filed_on, r.accession) > (b.filed_on, b.accession)
                 GROUP BY r.filer_cik, r.period
             )
             SELECT b.filer_cik, b.period::text, b.accession, b.filed_on::text,
                    greatest(b.filed_on, coalesce(n.nh_filed_on, b.filed_on))::text,
                    (n.nh_filed_on IS NOT NULL),
                    greatest(b.loaded_on, coalesce(n.nh_loaded_on, b.loaded_on))::text,
                    b.filer_name
             FROM base b
             LEFT JOIN new_h n USING (filer_cik, period)",
            &[&all_periods, filers],
        )?,
        None => client.query(
            "WITH reports AS (
                 SELECT f.accession, f.filer_cik, f.filer_name, f.period, f.filed_on,
                        f.is_amendment, f.amendment_type,
                        (ds.loaded_at AT TIME ZONE 'America/New_York')::date AS loaded_on
                 FROM f13_filing f
                 JOIN f13_data_set ds ON ds.name = f.data_set
                 WHERE f.period = ANY($1::text[]::date[])
                   AND f.report_type <> '13F NOTICE'
             ), base AS (
                 SELECT DISTINCT ON (filer_cik, period)
                        filer_cik, period, accession, filed_on, filer_name, loaded_on
                 FROM reports
                 WHERE NOT is_amendment OR coalesce(amendment_type, '') <> 'NEW HOLDINGS'
                 ORDER BY filer_cik, period, filed_on DESC, accession DESC
             ), new_h AS (
                 SELECT r.filer_cik, r.period, max(r.filed_on) AS nh_filed_on, max(r.loaded_on) AS nh_loaded_on
                 FROM reports r
                 JOIN base b USING (filer_cik, period)
                 WHERE r.is_amendment AND r.amendment_type = 'NEW HOLDINGS'
                   AND (r.filed_on, r.accession) > (b.filed_on, b.accession)
                 GROUP BY r.filer_cik, r.period
             )
             SELECT b.filer_cik, b.period::text, b.accession, b.filed_on::text,
                    greatest(b.filed_on, coalesce(n.nh_filed_on, b.filed_on))::text,
                    (n.nh_filed_on IS NOT NULL),
                    greatest(b.loaded_on, coalesce(n.nh_loaded_on, b.loaded_on))::text,
                    b.filer_name
             FROM base b
             LEFT JOIN new_h n USING (filer_cik, period)",
            &[&all_periods],
        )?,
    };

    let mut fq_map: HashMap<(i64, String), FilerQuarter> = HashMap::with_capacity(fq_rows.len());
    let mut filers_by_period: HashMap<String, Vec<i64>> = HashMap::new();
    for r in fq_rows {
        let cik: i64 = r.get(0);
        let period: String = r.get(1);
        filers_by_period
            .entry(period.clone())
            .or_default()
            .push(cik);
        fq_map.insert(
            (cik, period),
            FilerQuarter {
                base_accession: r.get(2),
                base_filed_on: r.get(3),
                max_filed_on: r.get(4),
                has_new_holdings: r.get(5),
                loaded_on: r.get(6),
                filer_name: r.get(7),
            },
        );
    }

    // Active (filer_cik, period) where the manager filed BOTH prev_period and period
    // and passes filed_since / loaded_since.
    let mut active_by_filer: BTreeMap<i64, Vec<(String, String)>> = BTreeMap::new();
    let mut active_qpairs: BTreeSet<(String, String)> = BTreeSet::new();
    let mut scan_period_set: BTreeSet<String> = BTreeSet::new();
    for (prev_p, curr_p) in &quarter_pairs {
        let Some(ciks) = filers_by_period.get(curr_p) else {
            continue;
        };
        for &cik in ciks {
            let Some(curr) = fq_map.get(&(cik, curr_p.clone())) else {
                continue;
            };
            let Some(prev) = fq_map.get(&(cik, prev_p.clone())) else {
                continue;
            };
            if let Some(since) = &scope.filed_since {
                let latest_filed = curr.max_filed_on.as_str().max(prev.max_filed_on.as_str());
                if latest_filed < since.as_str() {
                    continue;
                }
            }
            if let Some(ls) = &scope.loaded_since {
                let latest_loaded = curr.loaded_on.as_str().max(prev.loaded_on.as_str());
                if latest_loaded < ls.as_str() {
                    continue;
                }
            }
            active_by_filer
                .entry(cik)
                .or_default()
                .push((prev_p.clone(), curr_p.clone()));
            active_qpairs.insert((prev_p.clone(), curr_p.clone()));
            scan_period_set.insert(prev_p.clone());
            scan_period_set.insert(curr_p.clone());
        }
    }
    if active_by_filer.is_empty() {
        return Ok(Vec::new());
    }

    // 3. Included managers per base accession (for combination-report restructuring guard).
    let base_accs: Vec<String> = active_by_filer
        .iter()
        .flat_map(|(cik, pairs)| {
            pairs.iter().flat_map(|(prev_p, curr_p)| {
                [
                    fq_map[&(*cik, curr_p.clone())].base_accession.clone(),
                    fq_map[&(*cik, prev_p.clone())].base_accession.clone(),
                ]
            })
        })
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut included_by_acc: HashMap<String, BTreeSet<String>> = HashMap::new();
    for chunk in base_accs.chunks(10_000) {
        let slice: Vec<String> = chunk.to_vec();
        for r in client.query(
            "SELECT accession, coalesce('cik:' || other_cik::text, upper(other_name))
             FROM f13_other_manager
             WHERE kind = 'included' AND accession = ANY($1)",
            &[&slice],
        )? {
            included_by_acc
                .entry(r.get(0))
                .or_default()
                .insert(r.get(1));
        }
    }

    // 4 & 5. Extract candidate changes and company-level split/churn stats.
    let scan_periods: Vec<String> = scan_period_set.into_iter().collect();
    let active_qpair_list: Vec<(String, String)> = active_qpairs.into_iter().collect();
    let min_val = scope.min_value_usd.max(0.0);
    let (raw_candidates, stats_map) = if active_by_filer.len() > BULK_FILER_THRESHOLD {
        scan_bulk(
            client,
            &active_by_filer,
            &scan_periods,
            &active_qpair_list,
            min_val,
        )?
    } else {
        scan_targeted(client, &active_by_filer, min_val)?
    };

    if raw_candidates.is_empty() {
        return Ok(Vec::new());
    }

    // 6. NEW HOLDINGS amendment accessions ONLY for candidates whose filer-quarter
    //    actually has a NEW HOLDINGS amendment filed after its base report.
    let mut amend_queries: BTreeMap<(i64, String, i64), (String, String)> = BTreeMap::new();
    for c in &raw_candidates {
        let curr_fq = &fq_map[&(c.filer_cik, c.period.clone())];
        let prev_fq = &fq_map[&(c.filer_cik, c.prev_period.clone())];
        if curr_fq.has_new_holdings && c.shares_after > 0.0 {
            amend_queries.insert(
                (c.filer_cik, c.period.clone(), c.issuer_cik),
                (
                    curr_fq.base_filed_on.clone(),
                    curr_fq.base_accession.clone(),
                ),
            );
        }
        if prev_fq.has_new_holdings && c.shares_before > 0.0 {
            amend_queries.insert(
                (c.filer_cik, c.prev_period.clone(), c.issuer_cik),
                (
                    prev_fq.base_filed_on.clone(),
                    prev_fq.base_accession.clone(),
                ),
            );
        }
    }
    let mut amend_map: BTreeMap<(i64, String, i64), Vec<String>> = BTreeMap::new();
    if !amend_queries.is_empty() {
        let list: Vec<_> = amend_queries.into_iter().collect();
        for chunk in list.chunks(500) {
            let q_filers: Vec<i64> = chunk.iter().map(|(k, _)| k.0).collect();
            let q_periods: Vec<String> = chunk.iter().map(|(k, _)| k.1.clone()).collect();
            let q_issuers: Vec<i64> = chunk.iter().map(|(k, _)| k.2).collect();
            let q_base_dates: Vec<String> = chunk.iter().map(|(_, v)| v.0.clone()).collect();
            let q_base_accs: Vec<String> = chunk.iter().map(|(_, v)| v.1.clone()).collect();
            for r in client.query(
                "WITH q(filer_cik, period, issuer_cik, base_filed_on, base_accession) AS (
                     SELECT * FROM unnest($1::bigint[], $2::text[]::date[], $3::bigint[], $4::text[]::date[], $5::text[])
                 )
                 SELECT DISTINCT q.filer_cik, q.period::text, q.issuer_cik, f.accession
                 FROM q
                 JOIN f13_filing f ON f.filer_cik = q.filer_cik AND f.period = q.period
                 JOIN f13_holding h ON h.accession = f.accession
                 JOIN f13_holding_link l ON l.accession = h.accession AND l.line = h.line
                 WHERE f.is_amendment AND f.amendment_type = 'NEW HOLDINGS'
                   AND (f.filed_on, f.accession) > (q.base_filed_on, q.base_accession)
                   AND h.put_call IS NULL AND h.share_type = 'SH'
                   AND l.issuer_cik = q.issuer_cik
                 ORDER BY 1, 2, 3, 4",
                &[&q_filers, &q_periods, &q_issuers, &q_base_dates, &q_base_accs],
            )? {
                amend_map
                    .entry((r.get(0), r.get(1), r.get(2)))
                    .or_default()
                    .push(r.get(3));
            }
        }
    }

    // 7. Shares outstanding, canonical investor ids, and tickers.
    let cand_issuers: Vec<i64> = raw_candidates
        .iter()
        .map(|c| c.issuer_cik)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut outstanding: HashMap<(i64, String), f64> = HashMap::new();
    for chunk in cand_issuers.chunks(5_000) {
        let slice: Vec<i64> = chunk.to_vec();
        for r in client.query(
            "SELECT issuer_cik, period::text, shares FROM issuer_shares
             WHERE issuer_cik = ANY($1) AND period = ANY($2::text[]::date[])",
            &[&slice, &scan_periods],
        )? {
            outstanding.insert((r.get(0), r.get(1)), r.get(2));
        }
    }
    let filer_keys: Vec<String> = raw_candidates
        .iter()
        .map(|c| format!("cik:{}", c.filer_cik))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let inv_by_key = resolve_identities(client, &filer_keys)?;
    let tickers = latest_tickers(client)?;

    // Assemble final rows with point-in-time known_on.
    let default_stats = CompanyStats::default();
    let mut out = Vec::with_capacity(raw_candidates.len());
    for c in raw_candidates {
        let curr_fq = &fq_map[&(c.filer_cik, c.period.clone())];
        let prev_fq = &fq_map[&(c.filer_cik, c.prev_period.clone())];
        let mut known_on = curr_fq.base_filed_on.as_str();
        if let Some(d) = c.curr_pos_filed_on.as_deref() {
            if d > known_on {
                known_on = d;
            }
        }
        if let Some(d) = c.prev_pos_filed_on.as_deref() {
            if d > known_on {
                known_on = d;
            }
        }
        let loaded_on = curr_fq
            .loaded_on
            .as_str()
            .max(prev_fq.loaded_on.as_str())
            .to_string();
        let included_managers_changed = included_by_acc.get(&curr_fq.base_accession)
            != included_by_acc.get(&prev_fq.base_accession);
        let st = stats_map
            .get(&(c.issuer_cik, c.prev_period.clone(), c.period.clone()))
            .unwrap_or(&default_stats);
        let amendment_accessions = amend_map
            .get(&(c.filer_cik, c.period.clone(), c.issuer_cik))
            .cloned()
            .unwrap_or_default();
        let prev_amendment_accessions = amend_map
            .get(&(c.filer_cik, c.prev_period.clone(), c.issuer_cik))
            .cloned()
            .unwrap_or_default();
        let investor_id = inv_by_key.get(&format!("cik:{}", c.filer_cik)).cloned();
        let ticker = tickers.get(&(c.issuer_cik as u64)).cloned();
        out.push(F13ChangeRow {
            filer_cik: c.filer_cik,
            filer_name: curr_fq.filer_name.clone(),
            investor_id,
            issuer_cik: c.issuer_cik,
            issuer_name: c.issuer_name,
            ticker,
            period: c.period.clone(),
            prev_period: c.prev_period.clone(),
            known_on: known_on.to_string(),
            loaded_on,
            accession: curr_fq.base_accession.clone(),
            amendment_accessions,
            prev_accession: Some(prev_fq.base_accession.clone()),
            prev_amendment_accessions,
            shares_before: c.shares_before,
            shares_after: c.shares_after,
            value_before: c.value_before,
            value_after: c.value_after,
            portfolio_before: c.portfolio_before,
            portfolio_after: c.portfolio_after,
            positions_before: c.positions_before,
            positions_after: c.positions_after,
            included_managers_changed,
            shares_outstanding_before: outstanding.get(&(c.issuer_cik, c.prev_period)).copied(),
            shares_outstanding_after: outstanding.get(&(c.issuer_cik, c.period)).copied(),
            multi_class: st.multi_class,
            company_holders_before: st.holders_before,
            company_holders_after: st.holders_after,
            company_both_holders_before: st.both_holders_before,
            company_both_holders_after: st.both_holders_after,
            company_new_holders: st.new_holders,
            company_exited_holders: st.exited_holders,
            split_factor: st.split_factor,
            market_price_ratio: st.market_price_ratio,
        });
    }
    Ok(out)
}

/// One side of a change: `(manager, company, quarter)`.
pub type F13Holding = (i64, i64, String);

/// One stock line of a holding, as `f13_position` has it.
struct HoldingLine {
    key: String,
    shares: f64,
    value: f64,
    /// Its value was multiplied or divided by 1,000 when the table was built.
    repaired: bool,
}

/// A holding's company median price (none with fewer than 5 managers) and lines.
type HoldingLines = (Option<f64>, Vec<HoldingLine>);

/// Median value per share of the managers holding a security (`f13_position`,
/// at least 5), by `(company, quarter, security_key)`.
type ClassMedians = HashMap<(i64, String, String), f64>;

/// Part of a position from which a note, a warrant or a repaired line makes the
/// share count unusable (G7, G8).
const MATERIAL_PART: f64 = 0.10;

/// Whether a `security_key`'s class title is a note, warrant or right, which
/// some filers enter as shares.
pub(crate) fn not_shares(security_key: &str) -> bool {
    let class = security_key.split('|').nth(1).unwrap_or("");
    let first = class.split(' ').next().unwrap_or("");
    let debt = |w: &str| {
        ["NOTE", "NT", "DEB", "BOND", "BD"]
            .iter()
            .any(|d| w.starts_with(d))
    };
    class.starts_with("W EXP")
        || class.contains("WARRANT")
        || matches!(first, "RT" | "RTS" | "WT" | "WTS" | "DBCV")
        || ["RIGHT", "NOTE", "DEB"]
            .iter()
            .any(|p| first.starts_with(p))
        || (class.split(' ').any(|w| w == "CONV")
            && !class.contains("ETF")
            && class.split(' ').any(debt))
}

/// Securities named as funds in one position from which it is a family of funds.
const FUND_FAMILY: usize = 3;

/// Whether a `security_key`'s class title names a fund.
fn is_fund_class(security_key: &str) -> bool {
    let class = security_key.split('|').nth(1).unwrap_or("");
    class
        .split(' ')
        .any(|w| matches!(w, "FD" | "FUND" | "FDS" | "FUNDS" | "ETF"))
}

/// Which of `holdings` have figures an event must not be built on:
/// * a value per share that `agrees` rejects against the managers holding the
///   same company that quarter (`f13_implied_price`), and still rejects, or
///   cannot check, class by class (G1; a company with fewer than 5 managers has
///   no median: its holdings are not judged);
/// * notes, warrants or rights counted as shares (G7);
/// * a value filed without shares (G9);
/// * three or more funds: a sponsor's funds linked to the sponsor (G10);
/// * a value put right by a factor of 1,000 in a report where most were not (G8).
pub fn f13_unusable(
    client: &mut Client,
    holdings: &[F13Holding],
    agrees: impl Fn(f64, f64) -> bool,
) -> Result<HashSet<F13Holding>, StoreError> {
    let mut bad: HashSet<F13Holding> = HashSet::new();
    let mut off: Vec<(F13Holding, Vec<(String, f64)>)> = Vec::new();
    let mut repaired: Vec<F13Holding> = Vec::new();
    // By quarter and manager, so that a manager's lines are read together.
    let mut sorted: Vec<&F13Holding> = holdings.iter().collect();
    sorted.sort_unstable_by_key(|h| (&h.2, h.0, h.1));
    sorted.dedup();
    for chunk in sorted.chunks(5_000) {
        let filers: Vec<i64> = chunk.iter().map(|h| h.0).collect();
        let issuers: Vec<i64> = chunk.iter().map(|h| h.1).collect();
        let periods: Vec<String> = chunk.iter().map(|h| h.2.clone()).collect();
        let mut lines: BTreeMap<F13Holding, HoldingLines> = BTreeMap::new();
        for r in client.query(
            "WITH q AS MATERIALIZED (
                 SELECT * FROM unnest($1::bigint[], $2::bigint[], $3::text[]::date[])
                          AS q(filer_cik, issuer_cik, period)
             )
             SELECT q.filer_cik, q.issuer_cik, q.period::text, x.median_price,
                    p.security_key, p.shares, p.value_usd, p.value_scaled <> 0
             FROM q
             JOIN f13_position p ON p.filer_cik = q.filer_cik AND p.period = q.period
                                AND p.issuer_cik = q.issuer_cik
             LEFT JOIN f13_implied_price x ON x.issuer_cik = q.issuer_cik AND x.period = q.period
             WHERE p.put_call IS NULL AND p.share_type = 'SH'",
            &[&filers, &issuers, &periods],
        )? {
            lines
                .entry((r.get(0), r.get(1), r.get(2)))
                .or_insert((r.get(3), Vec::new()))
                .1
                .push(HoldingLine {
                    key: r.get(4),
                    shares: r.get(5),
                    value: r.get(6),
                    repaired: r.get(7),
                });
        }
        for (h, (median, mut lines)) in lines {
            let all: f64 = lines.iter().map(|l| l.value).sum();
            let empty: f64 = lines
                .iter()
                .filter(|l| l.shares <= 0.0)
                .map(|l| l.value)
                .sum();
            let funds = lines.iter().filter(|l| is_fund_class(&l.key)).count();
            if funds >= FUND_FAMILY || (empty > 0.0 && empty >= MATERIAL_PART * all) {
                bad.insert(h);
                continue;
            }
            lines.retain(|l| l.shares > 0.0);
            if lines.is_empty() {
                continue;
            }
            let shares: f64 = lines.iter().map(|l| l.shares).sum();
            let value: f64 = lines.iter().map(|l| l.value).sum();
            let other: f64 = lines
                .iter()
                .filter(|l| not_shares(&l.key))
                .map(|l| l.shares)
                .sum();
            if other >= MATERIAL_PART * shares {
                bad.insert(h);
                continue;
            }
            let put_right: f64 = lines.iter().filter(|l| l.repaired).map(|l| l.value).sum();
            if put_right > 0.0 && put_right >= MATERIAL_PART * value {
                repaired.push(h.clone());
            }
            if median.is_some_and(|m| !agrees(value / shares, m)) {
                off.push((
                    h,
                    lines
                        .into_iter()
                        .map(|l| (l.key, l.value / l.shares))
                        .collect(),
                ));
            }
        }
    }
    // A repaired line is trusted when most of its report was repaired too.
    let reports: BTreeSet<(i64, String)> = repaired.iter().map(|h| (h.0, h.2.clone())).collect();
    let reports: Vec<(i64, String)> = reports.into_iter().collect();
    let mut alone: HashSet<(i64, String)> = HashSet::new();
    for chunk in reports.chunks(500) {
        let filers: Vec<i64> = chunk.iter().map(|w| w.0).collect();
        let periods: Vec<String> = chunk.iter().map(|w| w.1.clone()).collect();
        for r in client.query(
            "SELECT p.filer_cik, p.period::text
             FROM unnest($1::bigint[], $2::text[]::date[]) AS q(filer_cik, period)
             JOIN f13_position p ON p.filer_cik = q.filer_cik AND p.period = q.period
             WHERE p.put_call IS NULL AND p.share_type = 'SH'
             GROUP BY 1, 2
             HAVING count(*) FILTER (WHERE p.value_scaled <> 0) * 2 < count(*)",
            &[&filers, &periods],
        )? {
            alone.insert((r.get(0), r.get(1)));
        }
    }
    bad.extend(
        repaired
            .into_iter()
            .filter(|h| alone.contains(&(h.0, h.2.clone()))),
    );
    // Several classes, or a wrong figure: compare each line with its own class.
    let wanted: BTreeSet<(i64, String)> = off.iter().map(|(h, _)| (h.1, h.2.clone())).collect();
    let wanted: Vec<(i64, String)> = wanted.into_iter().collect();
    let mut medians: ClassMedians = HashMap::new();
    for chunk in wanted.chunks(500) {
        let issuers: Vec<i64> = chunk.iter().map(|w| w.0).collect();
        let periods: Vec<String> = chunk.iter().map(|w| w.1.clone()).collect();
        for r in client.query(
            "WITH q(issuer_cik, period) AS (
                 SELECT * FROM unnest($1::bigint[], $2::text[]::date[])
             )
             SELECT p.issuer_cik, p.period::text, p.security_key,
                    percentile_cont(0.5) WITHIN GROUP (ORDER BY p.value_usd / p.shares)
             FROM q JOIN f13_position p ON p.issuer_cik = q.issuer_cik AND p.period = q.period
             WHERE p.put_call IS NULL AND p.share_type = 'SH' AND NOT p.shares_suspect
               AND p.shares > 0 AND p.value_usd > 0
             GROUP BY 1, 2, 3 HAVING count(*) >= 5",
            &[&issuers, &periods],
        )? {
            medians.insert((r.get(0), r.get(1), r.get(2)), r.get(3));
        }
    }
    bad.extend(
        off.into_iter()
            .filter(|(h, classes)| {
                !classes.iter().all(|(key, price)| {
                    medians
                        .get(&(h.1, h.2.clone(), key.clone()))
                        .is_some_and(|m| agrees(*price, *m))
                })
            })
            .map(|(h, _)| h),
    );
    Ok(bad)
}

/// Every company's name in the company directory, by CIK.
pub fn directory_names(client: &mut Client) -> Result<HashMap<u64, String>, StoreError> {
    Ok(client
        .query(
            "SELECT cik, name FROM issuer_directory WHERE name IS NOT NULL",
            &[],
        )?
        .iter()
        .map(|r| (r.get::<_, i64>(0) as u64, r.get(1)))
        .collect())
}

/// Also exposed for tests to exercise the bulk temp-table scan path directly
/// on small synthetic test databases.
#[doc(hidden)]
pub fn f13_position_changes_bulk_for_test(
    client: &mut Client,
    scope: &F13EventScope,
) -> Result<Vec<F13ChangeRow>, StoreError> {
    check_schema(client)?;
    let periods: Vec<String> = client
        .query("SELECT period::text FROM f13_period ORDER BY period", &[])?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let want_periods: Option<HashSet<&str>> = scope
        .periods
        .as_ref()
        .map(|ps| ps.iter().map(String::as_str).collect());
    let mut quarter_pairs: Vec<(String, String)> = Vec::new();
    for w in periods.windows(2) {
        if period_months(&w[1]) - period_months(&w[0]) == 3
            && want_periods
                .as_ref()
                .is_none_or(|set| set.contains(w[1].as_str()))
        {
            quarter_pairs.push((w[0].clone(), w[1].clone()));
        }
    }
    let scan_periods: Vec<String> = quarter_pairs
        .iter()
        .flat_map(|(a, b)| [a.clone(), b.clone()])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut active_by_filer: BTreeMap<i64, Vec<(String, String)>> = BTreeMap::new();
    for (prev_p, curr_p) in &quarter_pairs {
        for r in client.query(
            "SELECT DISTINCT a.filer_cik
             FROM f13_filing a
             JOIN f13_filing b ON b.filer_cik = a.filer_cik
             WHERE a.period = $1::text::date AND a.report_type <> '13F NOTICE'
               AND b.period = $2::text::date AND b.report_type <> '13F NOTICE'",
            &[prev_p, curr_p],
        )? {
            active_by_filer
                .entry(r.get(0))
                .or_default()
                .push((prev_p.clone(), curr_p.clone()));
        }
    }
    let (raw, stats) = scan_bulk(
        client,
        &active_by_filer,
        &scan_periods,
        &quarter_pairs,
        scope.min_value_usd.max(0.0),
    )?;
    // Verify SQL parity by returning lightweight rows with stats attached.
    let mut out = Vec::with_capacity(raw.len());
    let def = CompanyStats::default();
    for c in raw {
        let st = stats
            .get(&(c.issuer_cik, c.prev_period.clone(), c.period.clone()))
            .unwrap_or(&def);
        out.push(F13ChangeRow {
            filer_cik: c.filer_cik,
            filer_name: String::new(),
            investor_id: None,
            issuer_cik: c.issuer_cik,
            issuer_name: c.issuer_name,
            ticker: None,
            period: c.period,
            prev_period: c.prev_period,
            known_on: String::new(),
            loaded_on: String::new(),
            accession: String::new(),
            amendment_accessions: Vec::new(),
            prev_accession: None,
            prev_amendment_accessions: Vec::new(),
            shares_before: c.shares_before,
            shares_after: c.shares_after,
            value_before: c.value_before,
            value_after: c.value_after,
            portfolio_before: c.portfolio_before,
            portfolio_after: c.portfolio_after,
            positions_before: c.positions_before,
            positions_after: c.positions_after,
            included_managers_changed: false,
            shares_outstanding_before: None,
            shares_outstanding_after: None,
            multi_class: st.multi_class,
            company_holders_before: st.holders_before,
            company_holders_after: st.holders_after,
            company_both_holders_before: st.both_holders_before,
            company_both_holders_after: st.both_holders_after,
            company_new_holders: st.new_holders,
            company_exited_holders: st.exited_holders,
            split_factor: st.split_factor,
            market_price_ratio: st.market_price_ratio,
        });
    }
    Ok(out)
}

/// A consecutive quarter pair `(prev_period, period)` and a deterministic
/// fingerprint of all inputs that affect its `fund.*` events (including
/// `cache_version`, which encodes rule version and thresholds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct F13PeriodFingerprint {
    pub prev_period: String,
    pub period: String,
    pub fingerprint: String,
}

/// One cached Form 13F fund-position event stored in `f13_event_cache`.
/// `investor_id` and `ticker` are intentionally omitted so callers always
/// enrich them freshly from the current registry and ticker map.
#[derive(Debug, Clone, PartialEq)]
pub struct F13CachedEvent {
    pub period: String,
    pub prev_period: String,
    pub rule_id: String,
    /// `"new"`, `"exit"`, `"added"`, or `"cut"`.
    pub action: String,
    pub filer_cik: i64,
    pub filer_name: String,
    pub issuer_cik: i64,
    pub issuer_name: String,
    pub known_on: String,
    pub loaded_on: Option<String>,
    pub accession: String,
    pub extra_receipt_accessions: Vec<String>,
    pub extra_receipt_labels: Vec<String>,
    pub shares_before: f64,
    pub shares_after: f64,
    pub value_before: f64,
    pub value_after: f64,
    pub amount_usd: f64,
    pub portfolio_pct: Option<f64>,
    pub pct_of_company: Option<f64>,
    pub share_change_pct: Option<f64>,
    pub split_adjusted: bool,
}

/// Computes fingerprints for every consecutive quarter pair currently in
/// `f13_period` using only small summary/metadata tables (never scanning
/// `f13_position`). Explicit invalidation in `rebuild_positions` /
/// `rebuild_positions_for` is the primary guard for position rebuilds and
/// relinks; this fingerprint is the backstop catching `issuer_shares`,
/// `f13_other_manager`, new filings/amendments, or rule-threshold changes.
pub fn f13_period_fingerprints(
    client: &mut Client,
    cache_version: &str,
) -> Result<Vec<F13PeriodFingerprint>, StoreError> {
    check_schema(client)?;
    f13_period_fingerprints_on(client, cache_version)
}

fn f13_period_fingerprints_on(
    conn: &mut impl GenericClient,
    cache_version: &str,
) -> Result<Vec<F13PeriodFingerprint>, StoreError> {
    let mut period_list: Vec<String> = Vec::new();
    let mut period_stats: HashMap<String, String> = HashMap::new();
    for r in conn.query(
        "SELECT period::text, managers, positions, value_usd FROM f13_period ORDER BY period",
        &[],
    )? {
        let p: String = r.get(0);
        let managers: i32 = r.get(1);
        let positions: i32 = r.get(2);
        let value_usd: f64 = r.get(3);
        period_stats.insert(
            p.clone(),
            format!("{managers}:{positions}:{:.2}", value_usd),
        );
        period_list.push(p);
    }
    if period_list.len() < 2 {
        return Ok(Vec::new());
    }
    let mut filing_stats: HashMap<String, String> = HashMap::new();
    for r in conn.query(
        "SELECT f.period::text,
                count(*),
                count(*) FILTER (WHERE f.is_amendment),
                coalesce(max(f.filed_on)::text, ''),
                coalesce(max(d.loaded_at)::text, ''),
                coalesce(max(f.accession), '')
         FROM f13_filing f
         JOIN f13_data_set d ON d.name = f.data_set
         GROUP BY f.period",
        &[],
    )? {
        let p: String = r.get(0);
        let total: i64 = r.get(1);
        let amends: i64 = r.get(2);
        let max_filed: String = r.get(3);
        let max_loaded: String = r.get(4);
        let max_acc: String = r.get(5);
        filing_stats.insert(
            p,
            format!("{total}:{amends}:{max_filed}:{max_loaded}:{max_acc}"),
        );
    }
    let mut om_stats: HashMap<String, i64> = HashMap::new();
    for r in conn.query(
        "SELECT f.period::text, count(*)
         FROM f13_other_manager om
         JOIN f13_filing f USING (accession)
         WHERE om.kind = 'included'
         GROUP BY f.period",
        &[],
    )? {
        om_stats.insert(r.get(0), r.get(1));
    }
    let mut shares_stats: HashMap<String, String> = HashMap::new();
    for r in conn.query(
        "SELECT period::text, count(*), coalesce(sum(shares::numeric), 0)::text
         FROM issuer_shares
         GROUP BY period",
        &[],
    )? {
        let p: String = r.get(0);
        let n: i64 = r.get(1);
        let sum_s: String = r.get(2);
        shares_stats.insert(p, format!("{n}:{sum_s}"));
    }

    let empty = "";
    let mut out = Vec::new();
    for w in period_list.windows(2) {
        if period_months(&w[1]) - period_months(&w[0]) != 3 {
            continue;
        }
        let prev = &w[0];
        let curr = &w[1];
        let raw = format!(
            "v={cache_version}|prev={prev}|curr={curr}|pp={}|cp={}|pf={}|cf={}|pom={}|com={}|ps={}|cs={}",
            period_stats.get(prev).map_or(empty, String::as_str),
            period_stats.get(curr).map_or(empty, String::as_str),
            filing_stats.get(prev).map_or(empty, String::as_str),
            filing_stats.get(curr).map_or(empty, String::as_str),
            om_stats.get(prev).copied().unwrap_or(0),
            om_stats.get(curr).copied().unwrap_or(0),
            shares_stats.get(prev).map_or(empty, String::as_str),
            shares_stats.get(curr).map_or(empty, String::as_str),
        );
        out.push(F13PeriodFingerprint {
            prev_period: prev.clone(),
            period: curr.clone(),
            fingerprint: sha256_hex(raw.as_bytes()),
        });
    }
    Ok(out)
}

/// Returns `(cache_version, fingerprint)` for every period currently cached in
/// `f13_event_period`.
pub fn f13_cached_periods(
    client: &mut Client,
) -> Result<HashMap<String, (String, String)>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT period::text, cache_version, fingerprint FROM f13_event_period",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), (r.get(1), r.get(2))))
        .collect())
}

/// Loads cached Form 13F fund-position events from `f13_event_cache`.
/// Pass `Some(periods)` to read only specific quarters, or `None` for all.
pub fn f13_load_cached_events(
    client: &mut Client,
    periods: Option<&[String]>,
) -> Result<Vec<F13CachedEvent>, StoreError> {
    check_schema(client)?;
    let rows = match periods {
        Some([]) => return Ok(Vec::new()),
        Some(ps) => client.query(
            "SELECT period::text, prev_period::text, rule_id, action,
                    filer_cik, filer_name, issuer_cik, issuer_name,
                    known_on::text, loaded_on::text, accession,
                    extra_receipt_accessions, extra_receipt_labels,
                    shares_before, shares_after, value_before, value_after,
                    amount_usd, portfolio_pct, pct_of_company, share_change_pct,
                    split_adjusted
             FROM f13_event_cache
             WHERE period = ANY($1::text[]::date[])
             ORDER BY period, rule_id, filer_cik, issuer_cik",
            &[&ps],
        )?,
        None => client.query(
            "SELECT period::text, prev_period::text, rule_id, action,
                    filer_cik, filer_name, issuer_cik, issuer_name,
                    known_on::text, loaded_on::text, accession,
                    extra_receipt_accessions, extra_receipt_labels,
                    shares_before, shares_after, value_before, value_after,
                    amount_usd, portfolio_pct, pct_of_company, share_change_pct,
                    split_adjusted
             FROM f13_event_cache
             ORDER BY period, rule_id, filer_cik, issuer_cik",
            &[],
        )?,
    };
    Ok(rows
        .iter()
        .map(|r| F13CachedEvent {
            period: r.get(0),
            prev_period: r.get(1),
            rule_id: r.get(2),
            action: r.get(3),
            filer_cik: r.get(4),
            filer_name: r.get(5),
            issuer_cik: r.get(6),
            issuer_name: r.get(7),
            known_on: r.get(8),
            loaded_on: r.get(9),
            accession: r.get(10),
            extra_receipt_accessions: r.get(11),
            extra_receipt_labels: r.get(12),
            shares_before: r.get(13),
            shares_after: r.get(14),
            value_before: r.get(15),
            value_after: r.get(16),
            amount_usd: r.get(17),
            portfolio_pct: r.get(18),
            pct_of_company: r.get(19),
            share_change_pct: r.get(20),
            split_adjusted: r.get(21),
        })
        .collect())
}

fn copy_opt_str(v: Option<&str>) -> String {
    v.map_or_else(|| "\\N".to_string(), copy_field)
}

fn copy_opt_f64(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => x.to_string(),
        _ => "\\N".to_string(),
    }
}

/// Atomically updates `f13_event_period` and `f13_event_cache` for `periods`
/// whose fingerprints still match live metadata, and prunes any cached period
/// not in `valid_periods`. Returns the number of quarters written.
pub fn f13_store_cached_events(
    client: &mut Client,
    cache_version: &str,
    periods: &[F13PeriodFingerprint],
    events: &[F13CachedEvent],
    valid_periods: &[String],
) -> Result<usize, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    // Serialize cache writes against concurrent `rebuild_positions` /
    // `rebuild_positions_for` DELETE/TRUNCATE on `f13_event_period`, then
    // re-check fingerprints inside the locked transaction so stale rows can
    // never be committed after a concurrent rebuild.
    tx.batch_execute("LOCK TABLE f13_event_period IN SHARE ROW EXCLUSIVE MODE")?;
    let live: HashMap<String, String> = f13_period_fingerprints_on(&mut tx, cache_version)?
        .into_iter()
        .map(|p| (p.period, p.fingerprint))
        .collect();
    let writable: Vec<&F13PeriodFingerprint> = periods
        .iter()
        .filter(|p| live.get(&p.period).is_some_and(|fp| fp == &p.fingerprint))
        .collect();
    let writable_set: HashSet<&str> = writable.iter().map(|p| p.period.as_str()).collect();
    if valid_periods.is_empty() {
        tx.batch_execute("DELETE FROM f13_event_period")?;
    } else {
        tx.execute(
            "DELETE FROM f13_event_period WHERE NOT (period = ANY($1::text[]::date[]))",
            &[&valid_periods],
        )?;
    }
    for p in &writable {
        tx.execute(
            "DELETE FROM f13_event_period WHERE period = $1::text::date",
            &[&p.period],
        )?;
        tx.execute(
            "INSERT INTO f13_event_period (period, prev_period, cache_version, fingerprint)
             VALUES ($1::text::date, $2::text::date, $3, $4)",
            &[&p.period, &p.prev_period, &cache_version, &p.fingerprint],
        )?;
    }
    if !writable_set.is_empty() {
        let mut seen: HashSet<(&str, &str, i64, i64)> = HashSet::new();
        let mut w = tx.copy_in(
            "COPY f13_event_cache (
                period, rule_id, action, filer_cik, filer_name, issuer_cik, issuer_name,
                prev_period, known_on, loaded_on, accession,
                extra_receipt_accessions, extra_receipt_labels,
                shares_before, shares_after, value_before, value_after,
                amount_usd, portfolio_pct, pct_of_company, share_change_pct, split_adjusted
             ) FROM STDIN",
        )?;
        for e in events {
            if !writable_set.contains(e.period.as_str()) {
                continue;
            }
            let unique = seen.insert((
                e.period.as_str(),
                e.rule_id.as_str(),
                e.filer_cik,
                e.issuer_cik,
            ));
            debug_assert!(
                unique,
                "duplicate 13F event key in cache write: ({}, {}, {}, {})",
                e.period, e.rule_id, e.filer_cik, e.issuer_cik
            );
            if !unique {
                continue;
            }
            w.write_all(
                format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    copy_field(&e.period),
                    copy_field(&e.rule_id),
                    copy_field(&e.action),
                    e.filer_cik,
                    copy_field(&e.filer_name),
                    e.issuer_cik,
                    copy_field(&e.issuer_name),
                    copy_field(&e.prev_period),
                    copy_field(&e.known_on),
                    copy_opt_str(e.loaded_on.as_deref()),
                    copy_field(&e.accession),
                    pg_text_array(&e.extra_receipt_accessions),
                    pg_text_array(&e.extra_receipt_labels),
                    e.shares_before,
                    e.shares_after,
                    e.value_before,
                    e.value_after,
                    e.amount_usd,
                    copy_opt_f64(e.portfolio_pct),
                    copy_opt_f64(e.pct_of_company),
                    copy_opt_f64(e.share_change_pct),
                    if e.split_adjusted { "t" } else { "f" },
                )
                .as_bytes(),
            )?;
        }
        w.finish()?;
    }
    tx.commit()?;
    if !writable.is_empty() {
        client.batch_execute("ANALYZE f13_event_period, f13_event_cache")?;
    }
    Ok(writable.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_warrants_and_rights_are_not_shares() {
        let no = |class: &str| not_shares(&format!("c1|{class}||SH"));
        for class in [
            "NOTE 3875 11 3",
            "W EXP 08 20 202",
            "WARRANT",
            "RIGHT 07 15 2026",
            "RT",
            "CONV NOTE",
            "CONV BOND",
            "DEBT 1 2",
        ] {
            assert!(no(class), "{class}");
        }
        for class in [
            "COM",
            "CL A",
            "EQUITY",
            "CONV PFD A",
            "CORE BOND ETF",
            "ST STR CONV ETF",
            "SHORT TRM BOND",
            "FLTG RATE NT ETF",
            "TR UNIT",
            "",
        ] {
            assert!(!no(class), "{class}");
        }
    }

    #[test]
    fn split_inference_requires_inverse_price_move() {
        let (split, mpr) = infer_split_and_mpr(10, Some(1.3), Some(1.0));
        assert_eq!(split, None);
        assert_eq!(mpr, Some(1.0));

        let (split, mpr) = infer_split_and_mpr(10, Some(2.0), Some(0.60));
        assert_eq!(split, Some(2.0));
        assert!((mpr.unwrap() - 1.20).abs() < 1e-9);

        let (split, mpr) = infer_split_and_mpr(10, Some(10.0), Some(0.105));
        assert_eq!(split, Some(10.0));
        assert!((mpr.unwrap() - 1.05).abs() < 1e-9);

        let (split, mpr) = infer_split_and_mpr(10, Some(0.10), Some(8.0));
        assert_eq!(split, Some(0.10));
        assert!((mpr.unwrap() - 0.80).abs() < 1e-9);

        assert_eq!(infer_split_and_mpr(4, Some(2.0), Some(0.5)), (None, None));
    }
}
