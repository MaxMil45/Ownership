//! Track 1b: what follows a Form 144 notice of sale (`insider.sale_follows_notice@1`,
//! spec `models/specs/insider.sale_follows_notice.v1.md`, ADR 0016).
//!
//! Filings only, no prices. The pure builder reads rows and returns samples, so its
//! point-in-time behaviour is unit-tested without a database.

use crate::db::{check_schema, StoreError};
use crate::models::{days_between_ymd, month_sin_cos};
use oe_model::{add_days_ymd, Sample, SignConstraint};
use postgres::Client;
use std::collections::{BTreeMap, HashMap};

pub const NOTICE_BASE_NAMES: &[&str] = &[
    "seller_prior_logit",
    "seller_prior_notices_log",
    "seller_form4_rows_365d_log",
    "month_sin",
    "month_cos",
];

pub const NOTICE_BASE_CONSTRAINTS: &[SignConstraint] = &[SignConstraint::Any; 5];

pub const NOTICE_FULL_NAMES: &[&str] = &[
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
];

pub const NOTICE_FULL_CONSTRAINTS: &[SignConstraint] = &[SignConstraint::Any; 13];

/// First day with a structured Form 144 in the ledger; earlier days have no cases.
pub const NOTICE_START: &str = "2023-01-01";

/// One original Form 144 as first reported, with the seller's first matching sale.
#[derive(Debug, Clone)]
pub struct RawNotice {
    pub accession: String,
    pub issuer_cik: i64,
    pub seller_cik: i64,
    /// US Eastern acceptance date of the notice.
    pub known_on: String,
    pub value_usd: f64,
    pub units: f64,
    pub units_outstanding: f64,
    pub is_officer: bool,
    pub is_director: bool,
    pub is_ten_pct: bool,
    /// Latest Rule 10b5-1 plan adoption date the notice names.
    pub latest_plan_adoption: Option<String>,
    /// Earliest approximate sale date over the notice's securities.
    pub earliest_sale_date: Option<String>,
    /// First-reported acceptance day of the earliest open-market sale by the seller at the
    /// issuer that was made on or after `known_on` and reported on or after it. Only ever
    /// compared with a window end, never used as a feature.
    pub first_sale_day: Option<String>,
}

/// The seller's Form 4 rows at an issuer, counted by the day they were first reported.
#[derive(Debug, Clone)]
pub struct SellerRows {
    pub issuer_cik: i64,
    pub owner_cik: i64,
    pub day: String,
    pub rows: u32,
}

#[derive(Debug, Clone)]
pub struct NoticeDataset {
    pub samples: Vec<Sample>,
    /// Cases whose issuer filed Form 15/25 in `(known_on, known_on + 30]` (kept as `y = 0`).
    pub deregistered_30d: usize,
    /// Descriptive secondary label (90 days): cases whose window ended before the ledger end.
    pub secondary_90d_cases: usize,
    pub secondary_90d_positives: usize,
    pub ledger_end: String,
}

fn sold_within(n: &RawNotice, days: i32) -> bool {
    n.first_sale_day
        .as_deref()
        .is_some_and(|d| d <= add_days_ymd(&n.known_on, days).as_str())
}

/// Pure point-in-time feature and label builder for `insider.sale_follows_notice@1`.
///
/// A seller's earlier notices count only once their 30-day label window has closed
/// (`prior.known_on + 30 < known_on`), so no feature reads anything reported on or after
/// the case's own day.
pub fn build_notice_samples(
    notices: &[RawNotice],
    rows: &[SellerRows],
    deregistrations: &HashMap<i64, Vec<String>>,
    start_date: &str,
    ledger_end: &str,
    include_unlabelled: bool,
) -> NoticeDataset {
    let mut groups: BTreeMap<(i64, i64), Vec<&RawNotice>> = BTreeMap::new();
    for n in notices {
        groups
            .entry((n.seller_cik, n.issuer_cik))
            .or_default()
            .push(n);
    }
    let mut rows_by_pair: HashMap<(i64, i64), Vec<(&str, u32)>> = HashMap::new();
    for r in rows {
        rows_by_pair
            .entry((r.owner_cik, r.issuer_cik))
            .or_default()
            .push((r.day.as_str(), r.rows));
    }
    for v in rows_by_pair.values_mut() {
        v.sort();
    }

    let mut samples = Vec::new();
    let mut deregistered_30d = 0usize;
    let mut sec_cases = 0usize;
    let mut sec_pos = 0usize;

    for (pair, list) in &mut groups {
        list.sort_by(|a, b| (&a.known_on, &a.accession).cmp(&(&b.known_on, &b.accession)));
        let rows_here = rows_by_pair.get(pair);
        for (i, n) in list.iter().enumerate() {
            let t = n.known_on.as_str();
            if t < start_date || t > ledger_end {
                continue;
            }
            let win30 = add_days_ymd(t, 30);
            if !include_unlabelled && win30.as_str() > ledger_end {
                continue;
            }

            // Earlier notices of this seller at this issuer whose window has closed.
            let (mut prior_n, mut prior_hits) = (0u32, 0u32);
            for p in &list[..i] {
                if add_days_ymd(&p.known_on, 30).as_str() < t {
                    prior_n += 1;
                    if sold_within(p, 30) {
                        prior_hits += 1;
                    }
                }
            }
            let q = (f64::from(prior_hits) + 2.0) / (f64::from(prior_n) + 4.0);
            let seller_prior_logit = (q / (1.0 - q)).ln();

            let from = add_days_ymd(t, -365);
            let rows_365: u32 = rows_here.map_or(0, |v| {
                v.iter()
                    .filter(|(d, _)| *d >= from.as_str() && *d < t)
                    .map(|(_, c)| *c)
                    .sum()
            });

            if deregistrations.get(&n.issuer_cik).is_some_and(|ds| {
                ds.iter()
                    .any(|d| d.as_str() > t && d.as_str() <= win30.as_str())
            }) {
                deregistered_30d += 1;
            }

            let y = sold_within(n, 30);
            if add_days_ymd(t, 90).as_str() <= ledger_end {
                sec_cases += 1;
                if sold_within(n, 90) {
                    sec_pos += 1;
                }
            }

            let (msin, mcos) = month_sin_cos(t);
            let pct = if n.units_outstanding > 0.0 {
                (n.units / n.units_outstanding).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let plan_age = n
                .latest_plan_adoption
                .as_deref()
                .map_or(0.0, |d| f64::from(days_between_ymd(t, d).clamp(0, 3650)));
            let lag = n
                .earliest_sale_date
                .as_deref()
                .map_or(0.0, |d| f64::from(days_between_ymd(d, t).clamp(0, 30)));
            let flag = |b: bool| if b { 1.0 } else { 0.0 };

            let base_features = vec![
                seller_prior_logit,
                f64::from(prior_n).ln_1p(),
                f64::from(rows_365).ln_1p(),
                msin,
                mcos,
            ];
            let mut full_features = base_features.clone();
            full_features.extend([
                n.value_usd.clamp(0.0, 1e11).ln_1p(),
                (1000.0 * pct).ln_1p(),
                flag(n.is_officer),
                flag(n.is_director),
                flag(n.is_ten_pct),
                flag(n.latest_plan_adoption.is_some()),
                plan_age.ln_1p(),
                lag,
            ]);

            samples.push(Sample {
                case_ref: n.accession.clone(),
                issuer_cik: n.issuer_cik,
                known_on: n.known_on.clone(),
                month: t.get(0..7).unwrap_or("1970-01").to_string(),
                y,
                base_features,
                full_features,
            });
        }
    }

    samples.sort_by(|a, b| (&a.known_on, &a.case_ref).cmp(&(&b.known_on, &b.case_ref)));
    NoticeDataset {
        samples,
        deregistered_30d,
        secondary_90d_cases: sec_cases,
        secondary_90d_positives: sec_pos,
        ledger_end: ledger_end.to_string(),
    }
}

const NOTICE_SQL: &str = "WITH n AS (
    SELECT f.accession, d.issuer_cik, f.filer_cik AS seller,
           (f.accepted_at AT TIME ZONE 'America/New_York')::date AS known_on,
           d.relationships, d.plan_adoption_dates,
           COALESCE(s.val, 0)::float8 AS val, COALESCE(s.units, 0)::float8 AS units,
           COALESCE(s.outst, 0)::float8 AS outst, s.sale_date
    FROM form144_notice d
    JOIN filing f ON f.accession = d.accession
    LEFT JOIN LATERAL (
        SELECT sum(aggregate_market_value) AS val, sum(units) AS units,
               max(units_outstanding) AS outst, min(approx_sale_date) AS sale_date
        FROM form144_security x WHERE x.accession = d.accession
    ) s ON true
    WHERE f.form_type = '144'
      AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date
),
pairs AS (SELECT DISTINCT issuer_cik, seller FROM n),
sale AS (
    SELECT t.issuer_cik, t.owner_cik, t.transaction_date,
           min((g.accepted_at AT TIME ZONE 'America/New_York')::date) AS first_day
    FROM pairs p
    JOIN insider_transaction t ON t.issuer_cik = p.issuer_cik AND t.owner_cik = p.seller
    JOIN filing g ON g.accession = t.accession
    WHERE t.code = 'S' AND t.acquired_disposed = 'D' AND NOT t.is_derivative
      AND t.transaction_date >= DATE '2023-01-01'
      AND t.transaction_date <= (g.accepted_at AT TIME ZONE 'America/New_York')::date
      AND (g.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date
    GROUP BY 1, 2, 3
)
SELECT n.accession, n.issuer_cik, n.seller, n.known_on::text, n.relationships,
       n.val, n.units, n.outst,
       (SELECT max(x) FROM unnest(n.plan_adoption_dates) x)::text,
       n.sale_date::text,
       min(s.first_day)::text
FROM n
LEFT JOIN sale s ON s.issuer_cik = n.issuer_cik AND s.owner_cik = n.seller
                AND s.transaction_date >= n.known_on AND s.first_day >= n.known_on
GROUP BY n.accession, n.issuer_cik, n.seller, n.known_on, n.relationships, n.plan_adoption_dates,
         n.val, n.units, n.outst, n.sale_date
ORDER BY n.known_on, n.accession";

const SELLER_ROWS_SQL: &str = "WITH pairs AS (
    SELECT DISTINCT d.issuer_cik, f.filer_cik AS seller
    FROM form144_notice d JOIN filing f ON f.accession = d.accession
    WHERE f.form_type = '144'
)
SELECT t.issuer_cik, t.owner_cik,
       ((g.accepted_at AT TIME ZONE 'America/New_York')::date)::text, count(*)
FROM pairs p
JOIN insider_transaction t ON t.issuer_cik = p.issuer_cik AND t.owner_cik = p.seller
JOIN filing g ON g.accession = t.accession
WHERE (g.accepted_at AT TIME ZONE 'America/New_York')::date >= DATE '2022-01-01'
  AND (g.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date
GROUP BY 1, 2, 3";

/// Extract the dataset from PostgreSQL. `up_to` restricts every read to filings accepted
/// on or before that Eastern day (used by the invariance checks).
pub fn extract_notice_dataset(
    client: &mut Client,
    up_to: Option<&str>,
    include_unlabelled: bool,
) -> Result<NoticeDataset, StoreError> {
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

    let mut notices = Vec::new();
    for r in client.query(NOTICE_SQL, &[&ledger_end])? {
        let rel: Vec<String> = r.get(4);
        let has = |s: &str| rel.iter().any(|x| x == s);
        notices.push(RawNotice {
            accession: r.get(0),
            issuer_cik: r.get(1),
            seller_cik: r.get(2),
            known_on: r.get(3),
            is_officer: has("Officer") || has("Former Officer"),
            is_director: has("Director") || has("Former Director"),
            is_ten_pct: has("10% Stockholder"),
            value_usd: r.get(5),
            units: r.get(6),
            units_outstanding: r.get(7),
            latest_plan_adoption: r.get(8),
            earliest_sale_date: r.get(9),
            first_sale_day: r.get(10),
        });
    }

    let mut rows = Vec::new();
    for r in client.query(SELLER_ROWS_SQL, &[&ledger_end])? {
        let n: i64 = r.get(3);
        rows.push(SellerRows {
            issuer_cik: r.get(0),
            owner_cik: r.get(1),
            day: r.get(2),
            rows: u32::try_from(n).unwrap_or(u32::MAX),
        });
    }

    let mut deregs: HashMap<i64, Vec<String>> = HashMap::new();
    for r in client.query(
        "SELECT issuer_cik, known_on::text FROM delisting
         WHERE form IN ('25', '25-NSE', '15', '15-12G', '15-12B', '15-15D')
           AND known_on <= $1::text::date",
        &[&ledger_end],
    )? {
        deregs
            .entry(r.get::<_, i64>(0))
            .or_default()
            .push(r.get::<_, String>(1));
    }

    Ok(build_notice_samples(
        &notices,
        &rows,
        &deregs,
        NOTICE_START,
        &ledger_end,
        include_unlabelled,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(acc: &str, known_on: &str, sale: Option<&str>) -> RawNotice {
        RawNotice {
            accession: acc.into(),
            issuer_cik: 100,
            seller_cik: 7,
            known_on: known_on.into(),
            value_usd: 1_000_000.0,
            units: 10_000.0,
            units_outstanding: 10_000_000.0,
            is_officer: true,
            is_director: false,
            is_ten_pct: false,
            latest_plan_adoption: Some("2024-01-01".into()),
            earliest_sale_date: Some(known_on.into()),
            first_sale_day: sale.map(str::to_string),
        }
    }

    fn data() -> Vec<RawNotice> {
        vec![
            notice("a", "2024-03-01", Some("2024-03-05")), // sold in 4 days
            notice("b", "2024-03-20", None),               // window open when "c" arrives
            notice("c", "2024-05-01", Some("2024-06-15")), // sold after 30 days: y = false
            notice("d", "2024-09-01", Some("2024-09-02")),
        ]
    }

    #[test]
    fn labels_use_the_thirty_day_window_and_unlabelled_cases_are_left_out() {
        let ds = build_notice_samples(
            &data(),
            &[],
            &HashMap::new(),
            "2023-01-01",
            "2024-09-10",
            false,
        );
        let by = |r: &str| ds.samples.iter().find(|s| s.case_ref == r).unwrap();
        assert!(by("a").y);
        assert!(!by("b").y);
        assert!(!by("c").y, "a sale 45 days later is not inside 30 days");
        // d: 2024-09-01 + 30 > ledger end 2024-09-10, so it is left out
        assert!(ds.samples.iter().all(|s| s.case_ref != "d"));
        // c's 90-day window ends 2024-07-30: it counts as sold within 90
        assert_eq!(ds.secondary_90d_cases, 3);
        assert_eq!(ds.secondary_90d_positives, 2);
    }

    #[test]
    fn a_sellers_history_counts_only_notices_whose_window_has_closed() {
        let ds = build_notice_samples(
            &data(),
            &[],
            &HashMap::new(),
            "2023-01-01",
            "2025-01-01",
            true,
        );
        let by = |r: &str| ds.samples.iter().find(|s| s.case_ref == r).unwrap();
        // first notice: no history, q = 2/4 = 0.5, logit 0
        assert_eq!(by("a").base_features[0], 0.0);
        assert_eq!(by("a").base_features[1], 0.0);
        // b (03-20) comes 19 days after a: a's window is still open, so no history
        assert_eq!(by("b").base_features[1], 0.0);
        // c (05-01): a (hit) and b (no hit) are closed: n = 2, hits = 1, q = 3/6
        assert!((by("c").base_features[0]).abs() < 1e-12);
        assert!((by("c").base_features[1] - 3.0_f64.ln()).abs() < 1e-12);
        // d (09-01): a, b closed; c's window closed too (05-31): n = 3, hits = 1, q = 3/7
        let q: f64 = 3.0 / 7.0;
        assert!((by("d").base_features[0] - (q / (1.0 - q)).ln()).abs() < 1e-12);
    }

    #[test]
    fn nothing_reported_later_changes_an_earlier_case() {
        let all = data();
        let rows = vec![
            SellerRows {
                issuer_cik: 100,
                owner_cik: 7,
                day: "2024-02-01".into(),
                rows: 3,
            },
            SellerRows {
                issuer_cik: 100,
                owner_cik: 7,
                day: "2024-06-01".into(),
                rows: 9,
            },
        ];
        let full = build_notice_samples(
            &all,
            &rows,
            &HashMap::new(),
            "2023-01-01",
            "2025-01-01",
            false,
        );
        // The same ledger cut on 2024-05-31: later notices, sales and rows are gone.
        let cut: Vec<RawNotice> = all
            .iter()
            .filter(|n| n.known_on.as_str() <= "2024-05-31")
            .cloned()
            .map(|mut n| {
                if n.first_sale_day
                    .as_deref()
                    .is_some_and(|d| d > "2024-05-31")
                {
                    n.first_sale_day = None;
                }
                n
            })
            .collect();
        let cut_rows: Vec<SellerRows> = rows
            .iter()
            .filter(|r| r.day.as_str() <= "2024-05-31")
            .cloned()
            .collect();
        let early = build_notice_samples(
            &cut,
            &cut_rows,
            &HashMap::new(),
            "2023-01-01",
            "2024-05-31",
            true,
        );
        for s in &early.samples {
            let later = full
                .samples
                .iter()
                .find(|x| x.case_ref == s.case_ref)
                .unwrap();
            assert_eq!(s.base_features, later.base_features, "{}", s.case_ref);
            assert_eq!(s.full_features, later.full_features, "{}", s.case_ref);
        }
        // the 9 rows of 2024-06-01 reach only cases after that day (d also sees the 3 of 2024-02-01)
        let d = full.samples.iter().find(|s| s.case_ref == "d").unwrap();
        assert!((d.base_features[2] - 12.0_f64.ln_1p()).abs() < 1e-12);
    }

    #[test]
    fn notice_features_and_deregistration_diagnostic() {
        let mut n = notice("x", "2024-03-01", None);
        n.is_director = true;
        n.is_officer = false;
        n.earliest_sale_date = Some("2024-03-11".into());
        n.latest_plan_adoption = None;
        let mut deregs = HashMap::new();
        deregs.insert(100, vec!["2024-03-15".to_string()]);
        let ds = build_notice_samples(&[n], &[], &deregs, "2023-01-01", "2025-01-01", false);
        assert_eq!(ds.deregistered_30d, 1);
        let s = &ds.samples[0];
        assert!(!s.y, "a deregistered issuer stays y = false");
        assert_eq!(s.full_features.len(), NOTICE_FULL_NAMES.len());
        assert_eq!(s.base_features.len(), NOTICE_BASE_NAMES.len());
        let f = &s.full_features;
        assert_eq!((f[7], f[8], f[9], f[10], f[11]), (0.0, 1.0, 0.0, 0.0, 0.0));
        assert_eq!(f[12], 10.0, "ten days to the planned sale");
        assert!((f[6] - (1.0 + 1000.0 * 0.001_f64).ln()).abs() < 1e-12);
    }
}
