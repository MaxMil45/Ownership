//! What an investor filed beyond Forms 3/4/5: Form 144 notices of planned
//! sales and the trading plans their 10-Q/10-K reports name (Item 408),
//! found through the registry's `f144:` and `i408:` identities (ADR 0013
//! addendum 3). Facts as filed, with the filing as proof; never why.

use crate::db::{check_schema, StoreError};
use crate::registry::name_key;
use postgres::Client;
use std::collections::{BTreeSet, HashMap};

/// Rows shown per kind.
pub const NOTICE_LIMIT: usize = 50;

/// One class of securities named in a Form 144 notice (a notice can name
/// several: common and preferred, or two series).
#[derive(Debug, Clone, PartialEq)]
pub struct Form144Class {
    pub class_title: String,
    pub units: Option<f64>,
    pub market_value: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Form144Item {
    pub accession: String,
    pub url: String,
    pub company_cik: i64,
    pub company_name: String,
    pub ticker: Option<String>,
    pub notice_date: Option<String>,
    pub filed_on: Option<String>,
    /// The first class named, with its units and value (kept for
    /// compatibility); every class, in the notice's order, is in `classes`.
    pub class_title: Option<String>,
    pub units: Option<f64>,
    pub market_value: Option<f64>,
    pub classes: Vec<Form144Class>,
    pub plan_adoption_dates: Vec<String>,
    /// As ticked: Officer, Director, 10% Stockholder, ...
    pub relationships: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanItem {
    pub accession: String,
    pub url: String,
    pub company_cik: i64,
    pub company_name: String,
    pub ticker: Option<String>,
    pub report_type: Option<String>,
    pub period_end: Option<String>,
    pub filed_on: Option<String>,
    pub title: Option<String>,
    /// `adopted` or `terminated` (a plan under Rule 10b5-1 or another
    /// arrangement); both flags can be set in one row.
    pub adopted: bool,
    pub terminated: bool,
    pub rule_10b5_1: bool,
    pub adoption_date: Option<String>,
    pub termination_date: Option<String>,
    pub securities_amount: Option<f64>,
    pub duration_days: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct InvestorNotices {
    pub form144: Vec<Form144Item>,
    pub form144_total: usize,
    pub plans: Vec<PlanItem>,
    pub plans_total: usize,
}

/// The notices and plans of the investor an identity key (`cik:123`) or id
/// (`inv:cik:123`) belongs to; newest first, at most [`NOTICE_LIMIT`] of each.
pub fn investor_notices(client: &mut Client, key: &str) -> Result<InvestorNotices, StoreError> {
    check_schema(client)?;
    let mut out = InvestorNotices::default();
    // An id that was merged into another still resolves.
    let key: String = match client.query_opt(
        "SELECT investor_id FROM investor_redirect WHERE old_id = $1",
        &[&key],
    )? {
        Some(r) => r.get(0),
        None => key.to_string(),
    };
    let Some(row) = client.query_opt(
        "SELECT investor_id FROM identity WHERE identity_key = $1 OR investor_id = $1 LIMIT 1",
        &[&key],
    )?
    else {
        return Ok(out);
    };
    let id: String = row.get(0);
    // identity keys: <source>:<company>:<name key>
    let mut f144: HashMap<i64, BTreeSet<String>> = HashMap::new();
    let mut i408: HashMap<i64, BTreeSet<String>> = HashMap::new();
    for r in client.query(
        "SELECT identity_key FROM identity
         WHERE investor_id = $1 AND (identity_key LIKE 'f144:%' OR identity_key LIKE 'i408:%')",
        &[&id],
    )? {
        let k: String = r.get(0);
        let mut p = k.splitn(3, ':');
        let (Some(src), Some(company), Some(name)) = (p.next(), p.next(), p.next()) else {
            continue;
        };
        let Ok(company) = company.parse::<i64>() else {
            continue;
        };
        let map = if src == "f144" { &mut f144 } else { &mut i408 };
        map.entry(company).or_default().insert(name.to_string());
    }

    if !f144.is_empty() {
        let companies: Vec<i64> = f144.keys().copied().collect();
        let mut items: Vec<Form144Item> = Vec::new();
        for r in client.query(
            "SELECT n.accession, n.issuer_cik, n.issuer_name, n.seller_name, n.notice_date::text,
                    (f.accepted_at AT TIME ZONE 'America/New_York')::date::text, f.filer_cik,
                    n.plan_adoption_dates::text[], n.relationships,
                    s.class_title, s.units::float8, s.aggregate_market_value::float8
             FROM form144_notice n
             JOIN filing f USING (accession)
             LEFT JOIN LATERAL (SELECT class_title, units, aggregate_market_value FROM form144_security x
                                WHERE x.accession = n.accession ORDER BY x.position LIMIT 1) s ON true
             WHERE n.issuer_cik = ANY($1)",
            &[&companies],
        )? {
            let company: i64 = r.get(1);
            let seller: String = r.get(3);
            if !f144
                .get(&company)
                .is_some_and(|names| names.contains(&name_key(&seller)))
            {
                continue;
            }
            let accession: String = r.get(0);
            let filer: Option<i64> = r.get(6);
            items.push(Form144Item {
                url: oe_edgar::filing_folder_url(
                    filer.unwrap_or(company) as u64,
                    &accession.replace('-', ""),
                ),
                accession,
                company_cik: company,
                company_name: r.get(2),
                ticker: None,
                notice_date: r.get(4),
                filed_on: r.get(5),
                class_title: r.get(9),
                units: r.get(10),
                market_value: r.get(11),
                classes: Vec::new(),
                plan_adoption_dates: r.get(7),
                relationships: r.get(8),
            });
        }
        items.sort_by(|a, b| (&b.filed_on, &b.accession).cmp(&(&a.filed_on, &a.accession)));
        out.form144_total = items.len();
        items.truncate(NOTICE_LIMIT);
        let accessions: Vec<String> = items.iter().map(|i| i.accession.clone()).collect();
        let mut classes: HashMap<String, Vec<Form144Class>> = HashMap::new();
        for r in client.query(
            "SELECT accession, class_title, units::float8, aggregate_market_value::float8
             FROM form144_security WHERE accession = ANY($1) ORDER BY accession, position",
            &[&accessions],
        )? {
            classes.entry(r.get(0)).or_default().push(Form144Class {
                class_title: r.get(1),
                units: r.get(2),
                market_value: r.get(3),
            });
        }
        for i in &mut items {
            i.classes = classes.remove(&i.accession).unwrap_or_default();
        }
        out.form144 = items;
    }

    if !i408.is_empty() {
        let companies: Vec<i64> = i408.keys().copied().collect();
        let mut items: Vec<PlanItem> = Vec::new();
        for r in client.query(
            "SELECT a.accession, a.registrant_cik, a.person, a.report_type, a.period_end::text,
                    (f.accepted_at AT TIME ZONE 'America/New_York')::date::text, a.title,
                    (a.rule_10b5_1_adopted OR a.non_rule_adopted),
                    (a.rule_10b5_1_terminated OR a.non_rule_terminated),
                    (a.rule_10b5_1_adopted OR a.rule_10b5_1_terminated),
                    a.adoption_date::text, a.termination_date::text,
                    a.securities_amount::float8, a.duration_days
             FROM trading_arrangement a JOIN filing f USING (accession)
             WHERE a.registrant_cik = ANY($1) AND a.person IS NOT NULL",
            &[&companies],
        )? {
            let company: i64 = r.get(1);
            let person: String = r.get(2);
            if !i408
                .get(&company)
                .is_some_and(|names| names.contains(&name_key(&person)))
            {
                continue;
            }
            let accession: String = r.get(0);
            items.push(PlanItem {
                url: oe_edgar::filing_folder_url(company as u64, &accession.replace('-', "")),
                accession,
                company_cik: company,
                company_name: String::new(),
                ticker: None,
                report_type: r.get(3),
                period_end: r.get(4),
                filed_on: r.get(5),
                title: r.get(6),
                adopted: r.get(7),
                terminated: r.get(8),
                rule_10b5_1: r.get(9),
                adoption_date: r.get(10),
                termination_date: r.get(11),
                securities_amount: r.get(12),
                duration_days: r.get(13),
            });
        }
        items.sort_by(|a, b| (&b.filed_on, &b.accession).cmp(&(&a.filed_on, &a.accession)));
        out.plans_total = items.len();
        items.truncate(NOTICE_LIMIT);
        out.plans = items;
    }

    // Company names and tickers as the insider filings gave them.
    let mut wanted: BTreeSet<i64> = out.plans.iter().map(|p| p.company_cik).collect();
    wanted.extend(out.form144.iter().map(|n| n.company_cik));
    if !wanted.is_empty() {
        let list: Vec<i64> = wanted.into_iter().collect();
        let mut names: HashMap<i64, (String, Option<String>)> = HashMap::new();
        for r in client.query(
            "SELECT DISTINCT ON (issuer_cik) issuer_cik, issuer_name, ticker
             FROM ownership_issuer WHERE issuer_cik = ANY($1)
             ORDER BY issuer_cik, accession DESC",
            &[&list],
        )? {
            names.insert(r.get(0), (r.get(1), r.get(2)));
        }
        for p in &mut out.plans {
            if let Some((n, t)) = names.get(&p.company_cik) {
                p.company_name = n.clone();
                p.ticker = t.clone();
            } else {
                p.company_name = format!("CIK {}", p.company_cik);
            }
        }
        for n in &mut out.form144 {
            if let Some((_, t)) = names.get(&n.company_cik) {
                n.ticker = t.clone();
            }
        }
    }
    Ok(out)
}
