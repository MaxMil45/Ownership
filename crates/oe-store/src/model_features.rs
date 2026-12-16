//! Round 2 (`research.feature_headroom@1`, spec `research/specs/feature_headroom.v1.md`):
//! 100% pure-SEC, point-in-time cross-filing feature extraction across `next_buyer`,
//! `sale_follows_notice`, and pooled `company.distress@1`.
//!
//! Hard invariants:
//! - Never reads `price_daily`, `issuer_price_series`, `price_adjustment`, `issuer_shares`,
//!   `f13_position`, `nport_current`, `investor_relationship`, or House PTR tables.
//! - Every cross-filing input is read from append-only / earliest-filed SEC tables and
//!   filtered per case strictly by `< known_on` (for event-triggered targets) or `<= t`
//!   (for quarter-end `distress`).
//! - Verified under `up_to = None` in `crates/oe-store/tests/postgres.rs` against future
//!   mutations across every table read here.

use crate::db::{check_schema, StoreError};
use crate::model_distress::{day_num, quarter_ends, Concept, Fact, BALANCE_SHEET_DAYS, HORIZON};
use crate::model_notice::extract_notice_dataset;
use crate::models::{build_track1_samples, RawInsiderEvent, TimedInvestorLink};
use postgres::Client;
use std::collections::{HashMap, HashSet};

/// Which Round 2 research target to extract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Round2Target {
    NextBuyer,
    SaleFollowsNotice,
    Distress,
}

impl Round2Target {
    pub const ALL: [Self; 3] = [Self::NextBuyer, Self::SaleFollowsNotice, Self::Distress];

    pub fn name(self) -> &'static str {
        match self {
            Self::NextBuyer => "next_buyer",
            Self::SaleFollowsNotice => "sale_follows_notice",
            Self::Distress => "distress",
        }
    }

    pub fn model_id(self) -> &'static str {
        match self {
            Self::NextBuyer => "insider.next_buyer@1",
            Self::SaleFollowsNotice => "insider.sale_follows_notice@2",
            Self::Distress => "company.distress@1",
        }
    }

    pub fn lockbox_start(self) -> &'static str {
        match self {
            Self::NextBuyer => "2025-01-01",
            Self::SaleFollowsNotice => "2026-01-01",
            Self::Distress => "2024-01-01",
        }
    }

    pub fn horizon_days(self) -> i32 {
        match self {
            Self::NextBuyer | Self::SaleFollowsNotice => 30,
            Self::Distress => 365,
        }
    }

    pub fn embargo_days(self) -> i32 {
        30
    }

    pub fn walkforward_years(self) -> &'static [i32] {
        match self {
            Self::NextBuyer => &[2019, 2020, 2021, 2022, 2023, 2024],
            Self::SaleFollowsNotice => &[2024, 2025],
            Self::Distress => &[2019, 2020, 2021, 2022, 2023],
        }
    }

    pub fn min_positive_folds(self) -> usize {
        match self {
            Self::NextBuyer => 5,
            Self::SaleFollowsNotice => 2,
            Self::Distress => 4,
        }
    }
}

/// One exported case row for `research.feature_headroom@1`.
#[derive(Debug, Clone)]
pub struct Round2Row {
    pub case_ref: String,
    pub issuer_cik: i64,
    pub known_on: String,
    pub month: String,
    pub y: bool,
    pub features: Vec<f64>,
}

/// Complete Round 2 dataset with feature-group layout (`base`, `r1_full`, `r2_*`, `r2_all`).
#[derive(Debug, Clone)]
pub struct Round2Dataset {
    pub target: Round2Target,
    pub ledger_date: String,
    pub base_names: Vec<&'static str>,
    pub r1_names: Vec<&'static str>,
    pub r2_groups: Vec<(&'static str, Vec<&'static str>)>,
    pub all_names: Vec<&'static str>,
    pub rows: Vec<Round2Row>,
}

pub const FIN_NAMES: &[&str] = &[
    "log_assets",
    "leverage",
    "roa",
    "cash_to_assets",
    "negative_equity",
    "net_loss",
    "has_financials",
];

pub const F13_NAMES: &[&str] = &[
    "f13_holders_log",
    "f13_holders_change",
    "f13_value_log",
    "f13_net_share_change",
    "has_f13",
];

pub const NB_FILINGS_NAMES: &[&str] = &[
    "eight_k_90d_log",
    "item_202_earnings_30d",
    "item_502_leadership_180d",
    "item_101_203_302_180d_log",
    "late_notices_365d_log",
    "proxy_contest_365d",
    "issuer_unique_insiders_365d_log",
    "issuer_sells_90d_log",
    "buyer_prior_buys_365d_log",
    "buyer_prior_sells_365d_log",
];

pub const SFN_FILINGS_NAMES: &[&str] = &[
    "eight_k_90d_log",
    "item_202_earnings_30d",
    "item_502_leadership_180d",
    "item_101_203_302_180d_log",
    "late_notices_365d_log",
    "proxy_contest_365d",
    "issuer_form144_90d_log",
    "item408_adopted_365d",
    "item408_terminated_365d",
];

pub const DISTRESS_R2_FILINGS_NAMES: &[&str] = &[
    "eight_k_90d_log",
    "item_502_leadership_180d",
    "item_203_302_180d_log",
    "insider_buy_val_180d_log",
    "insider_sell_val_180d_log",
    "ceo_cfo_sells_180d",
];

/// Point-in-time raw original 13F daily bucket `(period_day, filed_day, holders, shares, value_usd)`.
#[derive(Debug, Clone, Copy)]
struct F13Bucket {
    period: i32,
    filed: i32,
    holders: u32,
    shares: f64,
    value_usd: f64,
}

/// Indexed pure-SEC cross-filing tables for fast point-in-time lookups.
#[derive(Default)]
struct CrossContext {
    facts: HashMap<i64, Vec<Fact>>,
    /// Distinct 8-K filing days per issuer (one entry per 8-K accession).
    eight_k_days: HashMap<i64, Vec<i32>>,
    item_202: HashMap<i64, Vec<i32>>,
    item_502: HashMap<i64, Vec<i32>>,
    item_101_203_302: HashMap<i64, Vec<i32>>,
    item_203_302: HashMap<i64, Vec<i32>>,
    late_notices: HashMap<i64, Vec<i32>>,
    proxy_contests: HashMap<i64, Vec<i32>>,
    f13: HashMap<i64, Vec<F13Bucket>>,
}

fn count_in(days: &[i32], from_excl: i32, to_incl: i32) -> usize {
    if to_incl <= from_excl {
        return 0;
    }
    days.partition_point(|&d| d <= to_incl) - days.partition_point(|&d| d <= from_excl)
}

fn count_map(map: &HashMap<i64, Vec<i32>>, cik: i64, from_excl: i32, to_incl: i32) -> usize {
    map.get(&cik).map_or(0, |v| count_in(v, from_excl, to_incl))
}

fn instant_fact(facts: &[Fact], c: Concept, end: i32, as_of: i32) -> Option<f64> {
    facts
        .iter()
        .find(|f| f.concept == c && !f.annual && f.end == end && f.filed <= as_of)
        .map(|f| f.value)
}

fn annual_fact(facts: &[Fact], c: Concept, as_of: i32) -> Option<f64> {
    facts
        .iter()
        .filter(|f| {
            f.concept == c
                && f.annual
                && f.filed <= as_of
                && f.end <= as_of
                && f.end >= as_of - BALANCE_SHEET_DAYS
        })
        .max_by_key(|f| (f.end, -f.filed))
        .map(|f| f.value)
}

impl CrossContext {
    /// Compute the 7 pure-SEC XBRL financial features strictly from `filed <= as_of`.
    fn fin_features(&self, cik: i64, as_of: i32) -> [f64; 7] {
        let Some(facts) = self.facts.get(&cik) else {
            return [0.0; 7];
        };
        let Some(bs) = facts
            .iter()
            .filter(|f| {
                f.concept == Concept::Assets
                    && !f.annual
                    && f.filed <= as_of
                    && f.end <= as_of
                    && f.end >= as_of - BALANCE_SHEET_DAYS
                    && f.value > 0.0
            })
            .map(|f| f.end)
            .max()
        else {
            return [0.0; 7];
        };
        let assets = instant_fact(facts, Concept::Assets, bs, as_of).unwrap_or(0.0);
        if assets <= 0.0 {
            return [0.0; 7];
        }
        let equity = instant_fact(facts, Concept::Equity, bs, as_of)
            .or_else(|| instant_fact(facts, Concept::EquityWithNci, bs, as_of));
        let liabilities = instant_fact(facts, Concept::Liabilities, bs, as_of).or_else(|| {
            let le = instant_fact(facts, Concept::LiabilitiesAndEquity, bs, as_of)?;
            Some(le - equity?)
        });
        let income = annual_fact(facts, Concept::NetIncome, as_of)
            .or_else(|| annual_fact(facts, Concept::ProfitLoss, as_of));
        let cash = instant_fact(facts, Concept::Cash, bs, as_of)
            .or_else(|| instant_fact(facts, Concept::CashWithRestricted, bs, as_of));
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        [
            (assets / 1e6).ln_1p(),
            liabilities.map_or(0.0, |l| (l / assets).clamp(0.0, 3.0)),
            income.map_or(0.0, |i| (i / assets).clamp(-2.0, 1.0)),
            cash.map_or(0.0, |c| (c / assets).clamp(0.0, 1.0)),
            flag(equity.is_some_and(|q| q < 0.0)),
            flag(income.is_some_and(|i| i < 0.0)),
            1.0,
        ]
    }

    /// Compute the 5 raw append-only original 13F features strictly from `filed_on <= as_of`.
    /// Uses the latest quarter `period` in `[as_of - 200, as_of - 45]` with at least one original
    /// filing known by `as_of`, compared against the immediately preceding quarter (`60..120` days
    /// earlier). Never reads `f13_position`.
    fn f13_features(&self, cik: i64, as_of: i32) -> [f64; 5] {
        let Some(rows) = self.f13.get(&cik) else {
            return [0.0; 5];
        };
        let min_p = as_of - 200;
        let max_p = as_of - 45;
        let mut cur_period = i32::MIN;
        for r in rows {
            if r.filed <= as_of && r.period >= min_p && r.period <= max_p && r.period > cur_period {
                cur_period = r.period;
            }
        }
        if cur_period == i32::MIN {
            return [0.0; 5];
        }
        let mut prev_period = i32::MIN;
        for r in rows {
            if r.filed <= as_of
                && r.period < cur_period
                && cur_period - r.period >= 60
                && cur_period - r.period <= 120
                && r.period > prev_period
            {
                prev_period = r.period;
            }
        }
        let (mut h_cur, mut sh_cur, mut val_cur) = (0u64, 0.0_f64, 0.0_f64);
        let (mut h_prev, mut sh_prev) = (0u64, 0.0_f64);
        for r in rows {
            if r.filed > as_of {
                continue;
            }
            if r.period == cur_period {
                h_cur += u64::from(r.holders);
                sh_cur += r.shares;
                val_cur += r.value_usd;
            } else if prev_period != i32::MIN && r.period == prev_period {
                h_prev += u64::from(r.holders);
                sh_prev += r.shares;
            }
        }
        if h_cur == 0 {
            return [0.0; 5];
        }
        let holders_change = if h_prev > 0 {
            ((h_cur as f64 - h_prev as f64) / (h_prev as f64 + 5.0)).clamp(-2.0, 2.0)
        } else {
            0.0
        };
        let net_share_change = if sh_prev > 0.0 && sh_cur > 0.0 {
            ((sh_cur / sh_prev) - 1.0).clamp(-1.0, 2.0)
        } else {
            0.0
        };
        [
            (h_cur as f64).ln_1p(),
            holders_change,
            (val_cur.max(0.0) / 1e6).ln_1p(),
            net_share_change,
            1.0,
        ]
    }
}

fn load_cross_context(
    client: &mut Client,
    ledger_end: &str,
    need_fin: bool,
    need_f13: bool,
) -> Result<CrossContext, StoreError> {
    let mut ctx = CrossContext::default();

    if need_fin {
        for r in client.query(
            "SELECT x.cik, x.concept, x.period_start <> '', x.period_end - DATE '1970-01-01',
                    x.filed - DATE '1970-01-01', x.value
             FROM financial_fact x
             WHERE x.filed <= $1::text::date",
            &[&ledger_end],
        )? {
            let tag: String = r.get(1);
            let Some(concept) = Concept::from_tag(&tag) else {
                continue;
            };
            let cik: i64 = r.get(0);
            ctx.facts.entry(cik).or_default().push(Fact {
                cik,
                concept,
                annual: r.get(2),
                end: r.get(3),
                filed: r.get(4),
                value: r.get(5),
            });
        }
    }

    // Distinct 8-K filing days per (issuer, accession).
    for r in client.query(
        "SELECT DISTINCT issuer_cik, accession, known_on - DATE '1970-01-01'
         FROM issuer_filing_item
         WHERE form IN ('8-K', '8-K/A') AND known_on <= $1::text::date",
        &[&ledger_end],
    )? {
        ctx.eight_k_days
            .entry(r.get(0))
            .or_default()
            .push(r.get::<_, i32>(2));
    }

    // Specific 8-K items + NT late-filing notices.
    for r in client.query(
        "SELECT issuer_cik, known_on - DATE '1970-01-01', form, item
         FROM issuer_filing_item
         WHERE known_on <= $1::text::date
           AND (item IN ('2.02', '5.02', '1.01', '2.03', '3.02') OR form LIKE 'NT %')",
        &[&ledger_end],
    )? {
        let cik: i64 = r.get(0);
        let day: i32 = r.get(1);
        let form: String = r.get(2);
        let item: String = r.get(3);
        match item.as_str() {
            "2.02" => ctx.item_202.entry(cik).or_default().push(day),
            "5.02" => ctx.item_502.entry(cik).or_default().push(day),
            "1.01" => ctx.item_101_203_302.entry(cik).or_default().push(day),
            "2.03" | "3.02" => {
                ctx.item_101_203_302.entry(cik).or_default().push(day);
                ctx.item_203_302.entry(cik).or_default().push(day);
            }
            _ if form.starts_with("NT ") => ctx.late_notices.entry(cik).or_default().push(day),
            _ => {}
        }
    }

    for r in client.query(
        "SELECT c.subject_cik, ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01')
         FROM contest_filing c JOIN filing f ON f.accession = c.accession
         WHERE c.subject_cik IS NOT NULL
           AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date",
        &[&ledger_end],
    )? {
        ctx.proxy_contests
            .entry(r.get(0))
            .or_default()
            .push(r.get(1));
    }

    // Raw append-only original 13F filings only (NEVER `f13_position`).
    if need_f13 {
        for r in client.query(
            "WITH orig AS (
                 SELECT h.issuer_cik, f.period, f.filed_on, f.filer_cik,
                        sum(h.shares)::float8 AS sh, sum(h.value_usd)::float8 AS val
                 FROM f13_filing f
                 JOIN f13_holding h ON h.accession = f.accession
                 WHERE NOT f.is_amendment
                   AND h.issuer_cik IS NOT NULL
                   AND h.share_type = 'SH'
                   AND h.put_call IS NULL
                   AND f.filed_on <= $1::text::date
                 GROUP BY 1, 2, 3, 4
             )
             SELECT issuer_cik, period - DATE '1970-01-01', filed_on - DATE '1970-01-01',
                    count(*)::int, sum(sh)::float8, sum(val)::float8
             FROM orig
             GROUP BY 1, 2, 3",
            &[&ledger_end],
        )? {
            let cik: i64 = r.get(0);
            let h: i32 = r.get(3);
            ctx.f13.entry(cik).or_default().push(F13Bucket {
                period: r.get(1),
                filed: r.get(2),
                holders: u32::try_from(h).unwrap_or(0),
                shares: r.get(4),
                value_usd: r.get(5),
            });
        }
    }

    for map in [
        &mut ctx.eight_k_days,
        &mut ctx.item_202,
        &mut ctx.item_502,
        &mut ctx.item_101_203_302,
        &mut ctx.item_203_302,
        &mut ctx.late_notices,
        &mut ctx.proxy_contests,
    ] {
        for v in map.values_mut() {
            v.sort_unstable();
        }
    }

    Ok(ctx)
}

/// Extract a pure-SEC `next_buyer` Round 2 dataset (never touches `price_daily` / `issuer_price_series`).
fn extract_next_buyer_r2(
    client: &mut Client,
    ledger_end: &str,
    include_unlabelled: bool,
    need_fin_and_f13: bool,
) -> Result<Round2Dataset, StoreError> {
    // Load as-first-reported Form 4 open-market buys & sales strictly from SEC tables (no price join).
    let sql = "WITH raw_tx AS (
        SELECT t.issuer_cik, t.owner_cik, t.transaction_date, t.code,
               t.accession, f.accepted_at,
               (f.accepted_at AT TIME ZONE 'America/New_York')::date AS acc_day,
               min((f.accepted_at AT TIME ZONE 'America/New_York')::date)
                 OVER (PARTITION BY t.issuer_cik, t.owner_cik, t.transaction_date, t.code) AS first_day,
               t.shares, t.price_per_share, t.shares_after, t.plan_10b5_1
        FROM insider_transaction t
        JOIN filing f ON f.accession = t.accession
        WHERE NOT t.is_derivative
          AND t.code IN ('P', 'S')
          AND ((t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D')
            OR (t.code = 'S' AND t.acquired_disposed = 'D'))
          AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
          AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
          AND (f.accepted_at AT TIME ZONE 'America/New_York')::date >= DATE '2012-01-01'
          AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date
    ),
    agg AS (
        SELECT issuer_cik, owner_cik, transaction_date, code,
               first_day AS known_on,
               (array_agg(accession ORDER BY accepted_at, accession))[1] AS first_acc,
               COALESCE(sum(shares * price_per_share) FILTER (
                   WHERE acc_day = first_day AND price_per_share > 0
                     AND price_per_share <= 2000000 AND shares * price_per_share <= 2000000000
               ), 0)::float8 AS value_usd,
               COALESCE(sum(shares) FILTER (WHERE acc_day = first_day AND shares > 0), 0)::float8 AS shares,
               COALESCE(max(shares_after) FILTER (WHERE acc_day = first_day AND shares_after > 0), 0)::float8 AS shares_after,
               bool_or(COALESCE(plan_10b5_1, false)) FILTER (WHERE acc_day = first_day) AS is_10b5_1
        FROM raw_tx
        GROUP BY issuer_cik, owner_cik, transaction_date, code, first_day
    )
    SELECT a.issuer_cik, a.owner_cik, a.transaction_date::text, a.known_on::text,
           a.code = 'P' AS is_buy,
           a.value_usd, a.shares, a.shares_after,
           COALESCE(r.officer_title ~* '(CHIEF EXECUTIVE|(^|[^A-Z])CEO([^A-Z]|$)|CHIEF FINANCIAL|(^|[^A-Z])CFO([^A-Z]|$))', false) AS is_ceo_cfo,
           COALESCE(r.is_director, false) AS is_dir,
           COALESCE(r.is_ten_percent_owner, false) AS is_10pct,
           COALESCE(a.is_10b5_1, false) AS is_10b5_1
    FROM agg a
    LEFT JOIN LATERAL (
        SELECT officer_title, is_director, is_ten_percent_owner
        FROM filing_owner_role r
        WHERE r.accession = a.first_acc AND r.owner_cik = a.owner_cik
        ORDER BY r.position LIMIT 1
    ) r ON true";

    let mut events = Vec::new();
    let mut issuer_insiders: HashMap<i64, Vec<(i32, i64, bool)>> = HashMap::new();
    let mut owner_buys: HashMap<i64, Vec<i32>> = HashMap::new();
    let mut owner_sells: HashMap<i64, Vec<i32>> = HashMap::new();

    for row in client.query(sql, &[&ledger_end])? {
        let issuer_cik: i64 = row.get(0);
        let owner_cik: i64 = row.get(1);
        let tx_date: String = row.get(2);
        let known_on: String = row.get(3);
        let is_buy: bool = row.get(4);
        if let Some(d) = day_num(&known_on) {
            issuer_insiders
                .entry(issuer_cik)
                .or_default()
                .push((d, owner_cik, is_buy));
            if is_buy {
                owner_buys.entry(owner_cik).or_default().push(d);
            } else {
                owner_sells.entry(owner_cik).or_default().push(d);
            }
        }
        events.push(RawInsiderEvent {
            issuer_cik,
            owner_cik,
            transaction_date: tx_date,
            known_on,
            is_buy,
            value_usd: row.get(5),
            shares: row.get(6),
            shares_after: row.get(7),
            is_ceo_or_cfo: row.get(8),
            is_director: row.get(9),
            is_ten_pct: row.get(10),
            is_10b5_1: row.get(11),
            size_band_ord: 0.0, // Not used; stripped below.
        });
    }
    for v in issuer_insiders.values_mut() {
        v.sort_unstable();
    }
    for v in owner_buys.values_mut() {
        v.sort_unstable();
    }
    for v in owner_sells.values_mut() {
        v.sort_unstable();
    }

    let mut links = Vec::new();
    for row in client.query(
        "SELECT substring(identity_key FROM 5)::bigint, investor_id,
                COALESCE(known_on::text, '1900-01-01')
         FROM investor_link
         WHERE identity_key LIKE 'cik:%'
           AND ((tier = 'A' AND known_on IS NULL)
             OR (known_on IS NOT NULL AND known_on <= $1::text::date))",
        &[&ledger_end],
    )? {
        links.push(TimedInvestorLink {
            owner_cik: row.get(0),
            investor_id: row.get(1),
            known_on: row.get(2),
        });
    }
    let deregs = HashMap::new();
    let base_ds = build_track1_samples(
        &events,
        &links,
        &deregs,
        "2016-01-01",
        ledger_end,
        include_unlabelled,
    );

    let ctx = load_cross_context(client, ledger_end, need_fin_and_f13, need_fin_and_f13)?;

    let base_names = vec![
        "prior_90d_other_buyers",
        "same_day_other_buyers",
        "prior_365d_other_buyers",
        "month_sin",
        "month_cos",
    ];
    let r1_names = vec![
        "prior_90d_other_buyers",
        "same_day_other_buyers",
        "prior_365d_other_buyers",
        "month_sin",
        "month_cos",
        "is_ceo_or_cfo",
        "is_director",
        "is_ten_pct",
        "log1p_dollar_value",
        "bounded_stake_change",
        "filing_delay_days",
        "routine_opportunistic",
        "routine_regular",
        "is_10b5_1",
        "net_insider_flow_180d",
    ];
    let mut all_names = r1_names.clone();
    all_names.extend_from_slice(FIN_NAMES);
    all_names.extend_from_slice(NB_FILINGS_NAMES);
    all_names.extend_from_slice(F13_NAMES);

    let mut rows = Vec::with_capacity(base_ds.samples.len());
    for s in base_ds.samples {
        let Some(t) = day_num(&s.known_on) else {
            continue;
        };
        // Event-triggered target: strictly `< t` (`t - 1` inclusive) for all cross-filing
        // lookups so same-day later filings never leak intra-day.
        let as_of = t - 1;
        let owner_cik: i64 = s
            .case_ref
            .split('|')
            .nth(1)
            .and_then(|x| x.parse().ok())
            .unwrap_or(0);

        // Pure-SEC R1 features: drop index 3 (`size_band_ord`).
        let mut feat = Vec::with_capacity(all_names.len());
        for (idx, &v) in s.full_features.iter().enumerate() {
            if idx != 3 {
                feat.push(v);
            }
        }
        // Group 1: XBRL financials (7).
        feat.extend_from_slice(&ctx.fin_features(s.issuer_cik, as_of));

        // Group 2: 8-K / NT / Proxy + richer Form 4 history (10).
        let (uniq_ins, sells_90) = if let Some(list) = issuer_insiders.get(&s.issuer_cik) {
            let lo365 = list.partition_point(|r| r.0 < t - 365);
            let hi = list.partition_point(|r| r.0 < t);
            let mut ins_set: HashSet<i64> = HashSet::new();
            let mut sell_set: HashSet<i64> = HashSet::new();
            for &(d, oc, is_buy) in &list[lo365..hi] {
                ins_set.insert(oc);
                if !is_buy && d >= t - 90 {
                    sell_set.insert(oc);
                }
            }
            (ins_set.len(), sell_set.len())
        } else {
            (0, 0)
        };
        let buyer_buys = owner_buys
            .get(&owner_cik)
            .map_or(0, |v| count_in(v, t - 366, as_of));
        let buyer_sells = owner_sells
            .get(&owner_cik)
            .map_or(0, |v| count_in(v, t - 366, as_of));

        feat.extend([
            (count_map(&ctx.eight_k_days, s.issuer_cik, t - 91, as_of) as f64).ln_1p(),
            if count_map(&ctx.item_202, s.issuer_cik, t - 31, as_of) > 0 {
                1.0
            } else {
                0.0
            },
            (count_map(&ctx.item_502, s.issuer_cik, t - 181, as_of) as f64).ln_1p(),
            (count_map(&ctx.item_101_203_302, s.issuer_cik, t - 181, as_of) as f64).ln_1p(),
            (count_map(&ctx.late_notices, s.issuer_cik, t - 366, as_of) as f64).ln_1p(),
            if count_map(&ctx.proxy_contests, s.issuer_cik, t - 366, as_of) > 0 {
                1.0
            } else {
                0.0
            },
            (uniq_ins as f64).ln_1p(),
            (sells_90 as f64).ln_1p(),
            (buyer_buys as f64).ln_1p(),
            (buyer_sells as f64).ln_1p(),
        ]);

        // Group 3: Raw original 13F (5).
        feat.extend_from_slice(&ctx.f13_features(s.issuer_cik, as_of));

        rows.push(Round2Row {
            case_ref: s.case_ref,
            issuer_cik: s.issuer_cik,
            known_on: s.known_on,
            month: s.month,
            y: s.y,
            features: feat,
        });
    }

    rows.sort_by(|a, b| (&a.known_on, &a.case_ref).cmp(&(&b.known_on, &b.case_ref)));
    Ok(Round2Dataset {
        target: Round2Target::NextBuyer,
        ledger_date: ledger_end.to_string(),
        base_names,
        r1_names,
        r2_groups: vec![
            ("r2_fin", FIN_NAMES.to_vec()),
            ("r2_filings", NB_FILINGS_NAMES.to_vec()),
            ("r2_f13", F13_NAMES.to_vec()),
        ],
        all_names,
        rows,
    })
}

/// Extract pure-SEC `sale_follows_notice` Round 2 dataset.
fn extract_notice_r2(
    client: &mut Client,
    ledger_end: &str,
    include_unlabelled: bool,
    need_fin_and_f13: bool,
) -> Result<Round2Dataset, StoreError> {
    let base_ds = extract_notice_dataset(client, Some(ledger_end), include_unlabelled)?;
    let ctx = load_cross_context(client, ledger_end, need_fin_and_f13, need_fin_and_f13)?;

    // Notice-ecosystem tables: original Form 144 notices by issuer + Item 408 arrangements.
    let mut notice_by_issuer: HashMap<i64, Vec<(i32, i64)>> = HashMap::new();
    let mut seller_by_acc: HashMap<String, i64> = HashMap::new();
    for r in client.query(
        "SELECT d.accession, d.issuer_cik, f.filer_cik,
                ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01')
         FROM form144_notice d JOIN filing f ON f.accession = d.accession
         WHERE f.form_type = '144'
           AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date",
        &[&ledger_end],
    )? {
        let acc: String = r.get(0);
        let cik: i64 = r.get(1);
        let seller: i64 = r.get(2);
        let day: i32 = r.get(3);
        seller_by_acc.insert(acc, seller);
        notice_by_issuer.entry(cik).or_default().push((day, seller));
    }
    for v in notice_by_issuer.values_mut() {
        v.sort_unstable();
    }

    let mut i408_adopt: HashMap<i64, Vec<i32>> = HashMap::new();
    let mut i408_term: HashMap<i64, Vec<i32>> = HashMap::new();
    for r in client.query(
        "SELECT t.registrant_cik,
                ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01'),
                t.rule_10b5_1_adopted, t.rule_10b5_1_terminated
         FROM trading_arrangement t JOIN filing f ON f.accession = t.accession
         WHERE (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date",
        &[&ledger_end],
    )? {
        let cik: i64 = r.get(0);
        let day: i32 = r.get(1);
        let adopted: bool = r.get(2);
        let terminated: bool = r.get(3);
        if adopted {
            i408_adopt.entry(cik).or_default().push(day);
        }
        if terminated {
            i408_term.entry(cik).or_default().push(day);
        }
    }
    for v in i408_adopt.values_mut() {
        v.sort_unstable();
    }
    for v in i408_term.values_mut() {
        v.sort_unstable();
    }

    let base_names = crate::model_notice::NOTICE_BASE_NAMES.to_vec();
    let r1_names = crate::model_notice::NOTICE_FULL_NAMES.to_vec();
    let mut all_names = r1_names.clone();
    all_names.extend_from_slice(FIN_NAMES);
    all_names.extend_from_slice(SFN_FILINGS_NAMES);
    all_names.extend_from_slice(F13_NAMES);

    let mut rows = Vec::with_capacity(base_ds.samples.len());
    for s in base_ds.samples {
        let Some(t) = day_num(&s.known_on) else {
            continue;
        };
        let as_of = t - 1;
        let self_seller = seller_by_acc.get(&s.case_ref).copied().unwrap_or(0);
        let other_f144 = notice_by_issuer.get(&s.issuer_cik).map_or(0, |v| {
            let lo = v.partition_point(|r| r.0 < t - 90);
            let hi = v.partition_point(|r| r.0 < t);
            v[lo..hi].iter().filter(|r| r.1 != self_seller).count()
        });

        let mut feat = Vec::with_capacity(all_names.len());
        feat.extend_from_slice(&s.full_features);
        feat.extend_from_slice(&ctx.fin_features(s.issuer_cik, as_of));
        feat.extend([
            (count_map(&ctx.eight_k_days, s.issuer_cik, t - 91, as_of) as f64).ln_1p(),
            if count_map(&ctx.item_202, s.issuer_cik, t - 31, as_of) > 0 {
                1.0
            } else {
                0.0
            },
            (count_map(&ctx.item_502, s.issuer_cik, t - 181, as_of) as f64).ln_1p(),
            (count_map(&ctx.item_101_203_302, s.issuer_cik, t - 181, as_of) as f64).ln_1p(),
            (count_map(&ctx.late_notices, s.issuer_cik, t - 366, as_of) as f64).ln_1p(),
            if count_map(&ctx.proxy_contests, s.issuer_cik, t - 366, as_of) > 0 {
                1.0
            } else {
                0.0
            },
            (other_f144 as f64).ln_1p(),
            (count_map(&i408_adopt, s.issuer_cik, t - 366, as_of) as f64).ln_1p(),
            (count_map(&i408_term, s.issuer_cik, t - 366, as_of) as f64).ln_1p(),
        ]);
        feat.extend_from_slice(&ctx.f13_features(s.issuer_cik, as_of));

        rows.push(Round2Row {
            case_ref: s.case_ref,
            issuer_cik: s.issuer_cik,
            known_on: s.known_on,
            month: s.month,
            y: s.y,
            features: feat,
        });
    }

    rows.sort_by(|a, b| (&a.known_on, &a.case_ref).cmp(&(&b.known_on, &b.case_ref)));
    Ok(Round2Dataset {
        target: Round2Target::SaleFollowsNotice,
        ledger_date: ledger_end.to_string(),
        base_names,
        r1_names,
        r2_groups: vec![
            ("r2_fin", FIN_NAMES.to_vec()),
            ("r2_filings", SFN_FILINGS_NAMES.to_vec()),
            ("r2_f13", F13_NAMES.to_vec()),
        ],
        all_names,
        rows,
    })
}

/// Extract pure-SEC pooled `company.distress@1` Round 2 dataset (Item 1.03 OR Item 3.01 within 365d).
fn extract_distress_r2(
    client: &mut Client,
    ledger_end: &str,
    include_unlabelled: bool,
) -> Result<Round2Dataset, StoreError> {
    let ctx = load_cross_context(client, ledger_end, true, true)?;

    #[derive(Default)]
    struct Iss {
        filings: Vec<(i32, u8, u32)>,
        sells: Vec<(i32, i64)>,
        buys: Vec<(i32, i64)>,
        /// `(day, is_buy, value_usd, is_ceo_cfo)`
        val_trades: Vec<(i32, bool, f64, bool)>,
        item_103: Vec<i32>,
        item_301: Vec<i32>,
        form15: Vec<i32>,
    }
    let mut by: HashMap<i64, Iss> = HashMap::new();

    for r in client.query(
        "SELECT oi.issuer_cik,
                ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01'),
                f.form_type, count(*)
         FROM filing f JOIN ownership_issuer oi ON oi.accession = f.accession
         WHERE f.form_type IN ('3', '4', '5')
           AND f.accepted_at >= TIMESTAMPTZ '2015-01-01 00:00 America/New_York'
           AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date
         GROUP BY 1, 2, 3",
        &[&ledger_end],
    )? {
        let form: String = r.get(2);
        let n: i64 = r.get(3);
        by.entry(r.get(0)).or_default().filings.push((
            r.get(1),
            form.as_bytes().first().map_or(0, |b| b - b'0'),
            u32::try_from(n).unwrap_or(u32::MAX),
        ));
    }

    // Open-market buys & sales with plausible dollar values and CEO/CFO role on the filing.
    for r in client.query(
        "SELECT t.issuer_cik, t.owner_cik, t.code,
                ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01') AS day,
                COALESCE(sum(t.shares * t.price_per_share) FILTER (
                    WHERE t.price_per_share > 0 AND t.price_per_share <= 2000000
                      AND t.shares * t.price_per_share <= 2000000000
                ), 0)::float8 AS val_usd,
                bool_or(COALESCE(r.officer_title ~* '(CHIEF EXECUTIVE|(^|[^A-Z])CEO([^A-Z]|$)|CHIEF FINANCIAL|(^|[^A-Z])CFO([^A-Z]|$))', false)) AS ceo_cfo
         FROM insider_transaction t
         JOIN filing f ON f.accession = t.accession
         LEFT JOIN LATERAL (
             SELECT officer_title FROM filing_owner_role r
             WHERE r.accession = t.accession AND r.owner_cik = t.owner_cik
             ORDER BY r.position LIMIT 1
         ) r ON true
         WHERE t.code IN ('S', 'P') AND NOT t.is_derivative
           AND f.accepted_at >= TIMESTAMPTZ '2015-01-01 00:00 America/New_York'
           AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date
         GROUP BY 1, 2, 3, 4",
        &[&ledger_end],
    )? {
        let cik: i64 = r.get(0);
        let owner: i64 = r.get(1);
        let code: String = r.get(2);
        let day: i32 = r.get(3);
        let val: f64 = r.get(4);
        let ceo_cfo: bool = r.get(5);
        let e = by.entry(cik).or_default();
        let is_buy = code == "P";
        if is_buy {
            e.buys.push((day, owner));
        } else {
            e.sells.push((day, owner));
        }
        e.val_trades.push((day, is_buy, val, ceo_cfo));
    }

    for r in client.query(
        "SELECT issuer_cik, known_on - DATE '1970-01-01', item
         FROM issuer_filing_item
         WHERE item IN ('1.03', '3.01') AND known_on <= $1::text::date",
        &[&ledger_end],
    )? {
        let cik: i64 = r.get(0);
        let day: i32 = r.get(1);
        let item: String = r.get(2);
        let e = by.entry(cik).or_default();
        if item == "1.03" {
            e.item_103.push(day);
        } else {
            e.item_301.push(day);
        }
    }

    for r in client.query(
        "SELECT issuer_cik, known_on - DATE '1970-01-01'
         FROM delisting
         WHERE item = '' AND form LIKE '15%' AND known_on <= $1::text::date",
        &[&ledger_end],
    )? {
        by.entry(r.get(0)).or_default().form15.push(r.get(1));
    }

    for e in by.values_mut() {
        e.filings.sort_unstable();
        e.sells.sort_unstable();
        e.buys.sort_unstable();
        e.val_trades.sort_by_key(|x| x.0);
        e.item_103.sort_unstable();
        e.item_301.sort_unstable();
        e.form15.sort_unstable();
    }

    let end = day_num(ledger_end).unwrap_or(i32::MAX);
    let mut ciks: Vec<i64> = by.keys().copied().collect();
    ciks.sort_unstable();
    let grid = quarter_ends("2016-03-31", "2023-12-31");

    let base_names = vec![
        "log_assets",
        "leverage",
        "roa",
        "cash_to_assets",
        "negative_equity",
        "net_loss",
        "staleness",
        "late_filing_notices",
        "prior_listing_notice_3y",
        "missing_financials",
    ];
    let r1_names = vec![
        "log_assets",
        "leverage",
        "roa",
        "cash_to_assets",
        "negative_equity",
        "net_loss",
        "staleness",
        "late_filing_notices",
        "prior_listing_notice_3y",
        "missing_financials",
        "insider_sellers_180d",
        "insider_buyers_180d",
        "insider_filings_365d",
        "insider_activity_change",
        "new_insiders_180d",
        "proxy_contest_365d",
    ];
    let mut all_names = r1_names.clone();
    all_names.extend_from_slice(DISTRESS_R2_FILINGS_NAMES);
    all_names.extend_from_slice(F13_NAMES);

    let mut rows = Vec::new();
    for t_str in &grid {
        let Some(t) = day_num(t_str) else { continue };
        if !include_unlabelled && t + HORIZON > end {
            continue;
        }
        if t > end {
            continue;
        }
        for &cik in &ciks {
            let e = &by[&cik];
            let filings_in = |from: i32, to: i32, form: Option<u8>| -> u32 {
                let lo = e.filings.partition_point(|r| r.0 <= from);
                let hi = e.filings.partition_point(|r| r.0 <= to);
                e.filings[lo..hi]
                    .iter()
                    .filter(|r| form.is_none_or(|f| r.1 == f))
                    .map(|r| r.2)
                    .sum()
            };
            if filings_in(t - 365, t, None) == 0 {
                continue;
            }
            // Fresh distress onset: exclude companies already in Item 1.03 (3y), Item 3.01 (1y), or Form 15 (1y).
            if count_in(&e.item_103, t - 1096, t) > 0
                || count_in(&e.item_301, t - 365, t) > 0
                || count_in(&e.form15, t - 365, t) > 0
            {
                continue;
            }
            let Some(facts) = ctx.facts.get(&cik) else {
                continue;
            };
            let Some(bs) = facts
                .iter()
                .filter(|f| {
                    f.concept == Concept::Assets
                        && !f.annual
                        && f.filed <= t
                        && f.end <= t
                        && f.end >= t - BALANCE_SHEET_DAYS
                        && f.value > 0.0
                })
                .map(|f| f.end)
                .max()
            else {
                continue;
            };
            let assets = instant_fact(facts, Concept::Assets, bs, t).unwrap_or(0.0);
            if assets <= 0.0 {
                continue;
            }
            let equity = instant_fact(facts, Concept::Equity, bs, t)
                .or_else(|| instant_fact(facts, Concept::EquityWithNci, bs, t));
            let liabilities = instant_fact(facts, Concept::Liabilities, bs, t).or_else(|| {
                let le = instant_fact(facts, Concept::LiabilitiesAndEquity, bs, t)?;
                Some(le - equity?)
            });
            let income = annual_fact(facts, Concept::NetIncome, t)
                .or_else(|| annual_fact(facts, Concept::ProfitLoss, t));
            let cash = instant_fact(facts, Concept::Cash, bs, t)
                .or_else(|| instant_fact(facts, Concept::CashWithRestricted, bs, t));

            let mut missing = 0.0;
            let leverage = liabilities.map_or_else(
                || {
                    missing += 1.0;
                    0.0
                },
                |l| (l / assets).clamp(0.0, 3.0),
            );
            let roa = income.map_or_else(
                || {
                    missing += 1.0;
                    0.0
                },
                |i| (i / assets).clamp(-2.0, 1.0),
            );
            let cash_ratio = cash.map_or_else(
                || {
                    missing += 1.0;
                    0.0
                },
                |c| (c / assets).clamp(0.0, 1.0),
            );
            let flag = |b: bool| if b { 1.0 } else { 0.0 };

            let distinct_owners = |list: &[(i32, i64)], from: i32, to: i32| -> usize {
                let lo = list.partition_point(|r| r.0 <= from);
                let hi = list.partition_point(|r| r.0 <= to);
                let mut o: Vec<i64> = list[lo..hi].iter().map(|r| r.1).collect();
                o.sort_unstable();
                o.dedup();
                o.len()
            };

            let recent = f64::from(filings_in(t - 180, t, None));
            let earlier = f64::from(filings_in(t - 365, t - 180, None));

            let lo_vt = e.val_trades.partition_point(|r| r.0 <= t - 180);
            let hi_vt = e.val_trades.partition_point(|r| r.0 <= t);
            let (mut buy_val, mut sell_val, mut ceo_sells) = (0.0_f64, 0.0_f64, 0usize);
            for &(_, is_buy, val, ceo_cfo) in &e.val_trades[lo_vt..hi_vt] {
                if is_buy {
                    buy_val += val;
                } else {
                    sell_val += val;
                    if ceo_cfo {
                        ceo_sells += 1;
                    }
                }
            }

            let mut feat = Vec::with_capacity(all_names.len());
            // Base (10)
            feat.extend([
                (assets / 1e6).ln_1p(),
                leverage,
                roa,
                cash_ratio,
                flag(equity.is_some_and(|q| q < 0.0)),
                flag(income.is_some_and(|i| i < 0.0)),
                (f64::from(t - bs) / 365.0).clamp(0.0, 1.5),
                (count_map(&ctx.late_notices, cik, t - 365, t) as f64).ln_1p(),
                flag(count_in(&e.item_301, t - 1096, t - 365) > 0),
                missing,
            ]);
            // R1 ownership (6)
            feat.extend([
                (distinct_owners(&e.sells, t - 180, t) as f64).ln_1p(),
                (distinct_owners(&e.buys, t - 180, t) as f64).ln_1p(),
                f64::from(filings_in(t - 365, t, None)).ln_1p(),
                recent.ln_1p() - earlier.ln_1p(),
                f64::from(filings_in(t - 180, t, Some(3))).ln_1p(),
                flag(count_map(&ctx.proxy_contests, cik, t - 365, t) > 0),
            ]);
            // R2 filings & dollar/role flow (6)
            feat.extend([
                (count_map(&ctx.eight_k_days, cik, t - 90, t) as f64).ln_1p(),
                (count_map(&ctx.item_502, cik, t - 180, t) as f64).ln_1p(),
                (count_map(&ctx.item_203_302, cik, t - 180, t) as f64).ln_1p(),
                buy_val.max(0.0).ln_1p(),
                sell_val.max(0.0).ln_1p(),
                (ceo_sells as f64).ln_1p(),
            ]);
            // R2 raw 13F (5)
            feat.extend_from_slice(&ctx.f13_features(cik, t));

            let y = count_in(&e.item_103, t, t + HORIZON) > 0
                || count_in(&e.item_301, t, t + HORIZON) > 0;
            rows.push(Round2Row {
                case_ref: format!("{cik}:{t_str}"),
                issuer_cik: cik,
                known_on: t_str.clone(),
                month: t_str.get(..7).unwrap_or("1970-01").to_string(),
                y,
                features: feat,
            });
        }
    }

    rows.sort_by(|a, b| (&a.known_on, &a.case_ref).cmp(&(&b.known_on, &b.case_ref)));
    Ok(Round2Dataset {
        target: Round2Target::Distress,
        ledger_date: ledger_end.to_string(),
        base_names,
        r1_names,
        r2_groups: vec![
            ("r2_filings", DISTRESS_R2_FILINGS_NAMES.to_vec()),
            ("r2_f13", F13_NAMES.to_vec()),
        ],
        all_names,
        rows,
    })
}

/// Extract a Round 2 pure-SEC dataset from PostgreSQL.
/// Passing `up_to = Some(day)` cuts all reads at `day`; `up_to = None` reads the full ledger
/// (the real production/export path — verified invariant to future mutations in Postgres tests).
pub fn extract_round2_dataset(
    client: &mut Client,
    target: Round2Target,
    up_to: Option<&str>,
    include_unlabelled: bool,
) -> Result<Round2Dataset, StoreError> {
    check_schema(client)?;
    let ledger_end: String = match up_to {
        Some(d) => d.to_string(),
        None => client
            .query_one(
                "SELECT COALESCE(max((accepted_at AT TIME ZONE 'America/New_York')::date)::text, '2026-01-01') FROM filing",
                &[],
            )?
            .get(0),
    };
    let mut ds = match target {
        Round2Target::NextBuyer => {
            extract_next_buyer_r2(client, &ledger_end, include_unlabelled, true)?
        }
        Round2Target::SaleFollowsNotice => {
            extract_notice_r2(client, &ledger_end, include_unlabelled, true)?
        }
        Round2Target::Distress => extract_distress_r2(client, &ledger_end, include_unlabelled)?,
    };
    // Hard lockbox barrier: Round 2 extraction never emits cases on or after lockbox_start.
    let lb = target.lockbox_start();
    ds.rows.retain(|r| r.known_on.as_str() < lb);
    // Keep a BTreeMap sanity check on feature length.
    let expected = ds.all_names.len();
    debug_assert!(ds.rows.iter().all(|r| r.features.len() == expected));
    Ok(ds)
}

// ------------------------------------------------------------------ Frozen `model_method@3` specs

const NEXT_BUYER_V2_SPEC: &str = include_str!("../../../models/specs/insider.next_buyer.v2.md");
const SALE_FOLLOWS_NOTICE_V3_SPEC: &str =
    include_str!("../../../models/specs/insider.sale_follows_notice.v3.md");
const NEXT_BUYER_V3_SPEC: &str = include_str!("../../../models/specs/insider.next_buyer.v3.md");
const SALE_FOLLOWS_NOTICE_V4_SPEC: &str =
    include_str!("../../../models/specs/insider.sale_follows_notice.v4.md");
const NEXT_BUYER_V3_FREEZE: &str =
    include_str!("../../../models/frozen/insider.next_buyer.v3.freeze");
const SALE_FOLLOWS_NOTICE_V4_FREEZE: &str =
    include_str!("../../../models/frozen/insider.sale_follows_notice.v4.freeze");

/// Why `@2`/`@3` were retired without a look (`models/method.v4.md`, "Why").
const RETIRED_FORWARD_CHECK: &str = "retired without a lockbox look: window started before the freeze, predictions not logged, no completeness lag (models/method.v4.md)";

pub const NB_V2_BASE_NAMES: &[&str] = &[
    "prior_90d_other_buyers",
    "same_day_other_buyers",
    "prior_365d_other_buyers",
    "month_sin",
    "month_cos",
];

pub const NB_V2_FULL_NAMES: &[&str] = &[
    "prior_90d_other_buyers",
    "same_day_other_buyers",
    "prior_365d_other_buyers",
    "month_sin",
    "month_cos",
    "is_ceo_or_cfo",
    "is_director",
    "is_ten_pct",
    "log1p_dollar_value",
    "bounded_stake_change",
    "filing_delay_days",
    "routine_opportunistic",
    "routine_regular",
    "is_10b5_1",
    "net_insider_flow_180d",
    "eight_k_90d_log",
    "item_202_earnings_30d",
    "item_502_leadership_180d",
    "item_101_203_302_180d_log",
    "late_notices_365d_log",
    "proxy_contest_365d",
    "issuer_unique_insiders_365d_log",
    "issuer_sells_90d_log",
    "buyer_prior_buys_365d_log",
    "buyer_prior_sells_365d_log",
];

pub const SFN_V3_BASE_NAMES: &[&str] = &[
    "seller_prior_logit",
    "seller_prior_notices_log",
    "seller_form4_rows_365d_log",
    "month_sin",
    "month_cos",
];

pub const SFN_V3_FULL_NAMES: &[&str] = &[
    "seller_prior_logit",
    "seller_prior_notices_log",
    "seller_form4_rows_365d_log",
    "month_sin",
    "month_cos",
    "log_notice_value",
    "log_pct_outstanding",
    "is_officer",
    "is_director",
    "is_ten_pct",
    "has_plan",
    "plan_age_log",
    "sale_lag_days",
    "eight_k_90d_log",
    "item_202_earnings_30d",
    "item_502_leadership_180d",
    "item_101_203_302_180d_log",
    "late_notices_365d_log",
    "proxy_contest_365d",
    "issuer_form144_90d_log",
    "item408_adopted_365d",
    "item408_terminated_365d",
];

/// Pre-registered `model_method@3` pure-SEC frozen tree model definition.
#[derive(Debug, Clone, Copy)]
pub struct FrozenModelDef {
    pub name: &'static str,
    pub version: i32,
    pub target: Round2Target,
    pub arm: &'static str,
    pub method: &'static str,
    pub spec: &'static str,
    pub horizon_days: i32,
    pub embargo_days: i32,
    pub lockbox_start: &'static str,
    pub lockbox_end: &'static str,
    pub pass_min_skill: f64,
    pub kill_below_skill: f64,
    pub max_ece: f64,
    pub max_abs_cox_intercept: f64,
    pub default_artifact_path: &'static str,
    pub base_names: &'static [&'static str],
    pub full_names: &'static [&'static str],
    /// `Some(reason)`: kept for its record only; never logged or opened.
    pub retired: Option<&'static str>,
    /// `model_method@4` committed freeze registration (`None` before `@4`).
    pub registration: Option<&'static str>,
    /// Days after `known_on` by which a prediction must be logged (§3.2).
    pub log_deadline_days: i32,
    /// Completeness lag `L` added to the horizon before a label counts (§3.3).
    pub completeness_lag_days: i32,
    /// Form types that must appear on every business day of the window (§3.3).
    pub coverage_forms: &'static [&'static [&'static str]],
}

impl FrozenModelDef {
    pub fn id(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }

    pub fn spec_sha256(&self) -> String {
        oe_core::sha256_hex(self.spec.replace('\r', "").as_bytes())
    }
}

pub const FROZEN_MODELS: &[FrozenModelDef] = &[
    FrozenModelDef {
        name: "insider.next_buyer",
        version: 2,
        target: Round2Target::NextBuyer,
        arm: "r2_filings",
        method: crate::models::MODEL_METHOD_V3,
        spec: NEXT_BUYER_V2_SPEC,
        horizon_days: 30,
        embargo_days: 30,
        lockbox_start: "2026-11-01",
        lockbox_end: "2027-10-31",
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        max_ece: 0.02,
        max_abs_cox_intercept: 0.20,
        default_artifact_path: "data/models/frozen/insider.next_buyer.v2.artifact",
        base_names: NB_V2_BASE_NAMES,
        full_names: NB_V2_FULL_NAMES,
        retired: Some(RETIRED_FORWARD_CHECK),
        registration: None,
        log_deadline_days: 0,
        completeness_lag_days: 0,
        coverage_forms: &[],
    },
    FrozenModelDef {
        name: "insider.sale_follows_notice",
        version: 3,
        target: Round2Target::SaleFollowsNotice,
        arm: "r2_filings",
        method: crate::models::MODEL_METHOD_V3,
        spec: SALE_FOLLOWS_NOTICE_V3_SPEC,
        horizon_days: 30,
        embargo_days: 30,
        lockbox_start: "2026-11-01",
        lockbox_end: "2027-10-31",
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        max_ece: 0.02,
        max_abs_cox_intercept: 0.20,
        default_artifact_path: "data/models/frozen/insider.sale_follows_notice.v3.artifact",
        base_names: SFN_V3_BASE_NAMES,
        full_names: SFN_V3_FULL_NAMES,
        retired: Some(RETIRED_FORWARD_CHECK),
        registration: None,
        log_deadline_days: 0,
        completeness_lag_days: 0,
        coverage_forms: &[],
    },
    FrozenModelDef {
        name: "insider.next_buyer",
        version: 3,
        target: Round2Target::NextBuyer,
        arm: "r2_filings",
        method: crate::models::MODEL_METHOD_V4,
        spec: NEXT_BUYER_V3_SPEC,
        horizon_days: 30,
        embargo_days: 30,
        lockbox_start: "2027-01-01",
        lockbox_end: "2027-12-31",
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        max_ece: 0.02,
        max_abs_cox_intercept: 0.20,
        default_artifact_path: "data/models/frozen/insider.next_buyer.v3.artifact",
        base_names: NB_V2_BASE_NAMES,
        full_names: NB_V2_FULL_NAMES,
        retired: None,
        registration: Some(NEXT_BUYER_V3_FREEZE),
        log_deadline_days: 14,
        completeness_lag_days: 14,
        coverage_forms: &[&["4"]],
    },
    FrozenModelDef {
        name: "insider.sale_follows_notice",
        version: 4,
        target: Round2Target::SaleFollowsNotice,
        arm: "r2_filings",
        method: crate::models::MODEL_METHOD_V4,
        spec: SALE_FOLLOWS_NOTICE_V4_SPEC,
        horizon_days: 30,
        embargo_days: 30,
        lockbox_start: "2027-01-01",
        lockbox_end: "2027-12-31",
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        max_ece: 0.02,
        max_abs_cox_intercept: 0.20,
        default_artifact_path: "data/models/frozen/insider.sale_follows_notice.v4.artifact",
        base_names: SFN_V3_BASE_NAMES,
        full_names: SFN_V3_FULL_NAMES,
        retired: None,
        registration: Some(SALE_FOLLOWS_NOTICE_V4_FREEZE),
        log_deadline_days: 14,
        completeness_lag_days: 14,
        coverage_forms: &[&["4"], &["144"]],
    },
];

pub fn find_frozen_model(key: &str) -> Option<&'static FrozenModelDef> {
    FROZEN_MODELS.iter().find(|m| m.id() == key).or_else(|| {
        FROZEN_MODELS
            .iter()
            .filter(|m| m.name == key || m.target.name() == key)
            .max_by_key(|m| m.version)
    })
}

/// One projected case for freezing or forward scorecard evaluation.
#[derive(Debug, Clone)]
pub struct FrozenCase {
    pub case_ref: String,
    pub issuer_cik: i64,
    pub known_on: String,
    pub month: String,
    pub y: bool,
    pub label_resolved: bool,
    pub base_features: Vec<f64>,
    pub full_features: Vec<f64>,
}

/// Projected pure-SEC dataset for a `FrozenModelDef`.
#[derive(Debug, Clone)]
pub struct FrozenDataset {
    pub def: &'static FrozenModelDef,
    pub ledger_date: String,
    pub rows: Vec<FrozenCase>,
}

/// Extract pure-SEC cases for a `FrozenModelDef`.
///
/// - When `include_lockbox_and_later == false` (used for `oe model-export --freeze`),
///   strictly keeps ONLY resolved pre-lockbox cases with
///   `known_on <= lockbox_start - (horizon_days + embargo_days + 1)`.
/// - When `include_lockbox_and_later == true` (used locally by `oe model-scorecard`),
///   includes forward lockbox and post-lockbox cases tagged with `label_resolved`.
pub fn extract_frozen_model_dataset(
    client: &mut Client,
    def: &'static FrozenModelDef,
    up_to: Option<&str>,
    include_lockbox_and_later: bool,
) -> Result<FrozenDataset, StoreError> {
    extract_frozen_model_dataset_since(client, def, up_to, include_lockbox_and_later, None)
}

/// Like [`extract_frozen_model_dataset`], but when `cases_since` is set and the
/// ledger has not yet reached `cases_since`, returns immediately without
/// scanning historical filings across the database.
pub fn extract_frozen_model_dataset_since(
    client: &mut Client,
    def: &'static FrozenModelDef,
    up_to: Option<&str>,
    include_lockbox_and_later: bool,
    cases_since: Option<&str>,
) -> Result<FrozenDataset, StoreError> {
    check_schema(client)?;
    let ledger_end: String = match up_to {
        Some(d) => d.to_string(),
        None => client
            .query_one(
                "SELECT COALESCE(max((accepted_at AT TIME ZONE 'America/New_York')::date)::text, '2026-01-01') FROM filing",
                &[],
            )?
            .get(0),
    };
    if let Some(since) = cases_since {
        if ledger_end.as_str() < since {
            return Ok(FrozenDataset {
                def,
                ledger_date: ledger_end,
                rows: Vec::new(),
            });
        }
    }
    let raw = match def.target {
        Round2Target::NextBuyer => {
            extract_next_buyer_r2(client, &ledger_end, include_lockbox_and_later, false)?
        }
        Round2Target::SaleFollowsNotice => {
            extract_notice_r2(client, &ledger_end, include_lockbox_and_later, false)?
        }
        Round2Target::Distress => {
            return Err(StoreError::Io(std::io::Error::other(
                "distress is not a frozen model",
            )));
        }
    };
    let idx_of = |names: &[&str]| -> Result<Vec<usize>, StoreError> {
        names
            .iter()
            .map(|&n| {
                raw.all_names.iter().position(|&x| x == n).ok_or_else(|| {
                    StoreError::Io(std::io::Error::other(format!(
                        "missing feature {n:?} in Round 2 extractor"
                    )))
                })
            })
            .collect()
    };
    let base_idx = idx_of(def.base_names)?;
    let full_idx = idx_of(def.full_names)?;
    let train_cutoff = oe_model::add_days_ymd(
        def.lockbox_start,
        -(def.horizon_days + def.embargo_days + 1),
    );

    let mut rows = Vec::with_capacity(raw.rows.len());
    for r in raw.rows {
        // Training needs the label window closed; a forward label also waits
        // the completeness lag (`model_method@4` §3.3; 0 before `@4`).
        let window_closed =
            oe_model::add_days_ymd(&r.known_on, def.horizon_days).as_str() <= ledger_end.as_str();
        let resolved =
            oe_model::add_days_ymd(&r.known_on, def.horizon_days + def.completeness_lag_days)
                .as_str()
                <= ledger_end.as_str();
        if !include_lockbox_and_later
            && (!window_closed || r.known_on.as_str() > train_cutoff.as_str())
        {
            continue;
        }
        let bf: Vec<f64> = base_idx.iter().map(|&i| r.features[i]).collect();
        let ff: Vec<f64> = full_idx.iter().map(|&i| r.features[i]).collect();
        rows.push(FrozenCase {
            case_ref: r.case_ref,
            issuer_cik: r.issuer_cik,
            known_on: r.known_on,
            month: r.month,
            y: r.y,
            label_resolved: resolved,
            base_features: bf,
            full_features: ff,
        });
    }
    Ok(FrozenDataset {
        def,
        ledger_date: ledger_end,
        rows,
    })
}
