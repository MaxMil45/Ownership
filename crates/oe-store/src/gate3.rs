//! Roadmap Gate 3 helpers: measure the coverage claims and draw the
//! companies to check by hand against the filings.

use postgres::Client;

use crate::db::{check_schema, StoreError};
use crate::f13::{company_holders, latest_complete_period};

/// What the Gate 3 sentence says, measured on the loaded data.
#[derive(Debug, Clone, PartialEq)]
pub struct Gate3Coverage {
    /// Newest quarter most managers have reported.
    pub period: String,
    /// Companies with at least one 13F holder (shares, no options, count not suspect) that quarter.
    pub companies: i64,
    /// Of those, with a shares-outstanding count for that quarter.
    pub with_outstanding: i64,
    /// Share of the held value (all holders' shares) in companies with a count.
    pub value_with_outstanding_pct: f64,
    /// Of those, with a name in the company directory.
    pub with_name: i64,
    /// Holder lines in that quarter whose report is not in `f13_filing` (no receipt).
    pub lines_without_receipt: i64,
    /// Quarters since 2020-03-31 up to `period` with no company holders at all.
    pub missing_quarters: Vec<String>,
    /// (quarter, companies with holders) since 2020-03-31, oldest first.
    pub per_quarter: Vec<(String, i64)>,
    /// Companies with holders in `period` and also in the quarter before it.
    pub changes_possible: i64,
}

pub fn gate3_coverage(client: &mut Client) -> Result<Option<Gate3Coverage>, StoreError> {
    check_schema(client)?;
    let Some(period) = latest_complete_period(client)? else {
        return Ok(None);
    };
    let c = client.query_one(
        "WITH held AS (
             SELECT issuer_cik, sum(value_usd) AS val FROM f13_position
             WHERE period = $1::text::date AND issuer_cik IS NOT NULL
               AND put_call IS NULL AND share_type = 'SH' AND NOT shares_suspect
             GROUP BY issuer_cik
         ), has AS (
             SELECT h.*, EXISTS (SELECT 1 FROM issuer_shares s
                                 WHERE s.issuer_cik = h.issuer_cik AND s.period = $1::text::date) AS counted
             FROM held h
         )
         SELECT count(*),
                count(*) FILTER (WHERE counted),
                count(*) FILTER (WHERE EXISTS (SELECT 1 FROM issuer_directory d WHERE d.cik = h.issuer_cik)),
                coalesce(sum(val) FILTER (WHERE counted) * 100.0 / nullif(sum(val), 0), 0)::float8
         FROM has h",
        &[&period],
    )?;
    let lines: i64 = client
        .query_one(
            "SELECT count(*) FROM f13_position p
             WHERE p.period = $1::text::date AND p.issuer_cik IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM f13_filing f WHERE f.accession = p.accession)",
            &[&period],
        )?
        .get(0);
    let per_quarter: Vec<(String, i64)> = client
        .query(
            "SELECT period::text, count(DISTINCT issuer_cik) FROM f13_position
             WHERE period >= '2020-03-31' AND period <= $1::text::date AND issuer_cik IS NOT NULL
               AND put_call IS NULL AND share_type = 'SH' AND NOT shares_suspect
             GROUP BY period ORDER BY period",
            &[&period],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let have: std::collections::HashSet<&str> = per_quarter.iter().map(|p| p.0.as_str()).collect();
    let missing_quarters: Vec<String> = client
        .query(
            "SELECT (d + interval '1 month' - interval '1 day')::date::text
             FROM generate_series('2020-03-01'::date, date_trunc('month', $1::text::date), interval '3 months') d",
            &[&period],
        )?
        .iter()
        .map(|r| r.get::<_, String>(0))
        .filter(|q| !have.contains(q.as_str()))
        .collect();
    let changes_possible: i64 = client
        .query_one(
            "SELECT count(*) FROM (
                 SELECT issuer_cik FROM f13_position
                 WHERE period = $1::text::date AND issuer_cik IS NOT NULL
                   AND put_call IS NULL AND share_type = 'SH' AND NOT shares_suspect
                 INTERSECT
                 SELECT issuer_cik FROM f13_position
                 WHERE period = (date_trunc('month', $1::text::date) - interval '2 months' - interval '1 day')::date
                   AND issuer_cik IS NOT NULL AND put_call IS NULL AND share_type = 'SH' AND NOT shares_suspect
             ) x",
            &[&period],
        )?
        .get(0);
    Ok(Some(Gate3Coverage {
        period,
        companies: c.get(0),
        with_outstanding: c.get(1),
        value_with_outstanding_pct: c.get(3),
        with_name: c.get(2),
        lines_without_receipt: lines,
        missing_quarters,
        per_quarter,
        changes_possible,
    }))
}

/// One line to check: a holder of a sampled company.
#[derive(Debug, Clone, PartialEq)]
pub struct Gate3Line {
    pub stratum: &'static str,
    pub cik: i64,
    pub ticker: String,
    pub company: String,
    pub period: String,
    pub holders: i64,
    pub outstanding: Option<f64>,
    pub outstanding_as_of: Option<String>,
    pub outstanding_accession: Option<String>,
    pub manager_cik: i64,
    pub manager: String,
    pub shares: f64,
    pub prev_shares: Option<f64>,
    pub pct_of_company: Option<f64>,
    pub report_accession: String,
}

/// `total` companies (spread over three size bands: most holders, middle,
/// fewest of those with at least `min_holders`), chosen by a seeded hash,
/// each with its `top` largest holders. Only companies with a shares
/// outstanding count are drawn, so the percent can be checked.
pub fn gate3_sample(
    client: &mut Client,
    total: i64,
    top: i64,
    min_holders: i64,
    seed: &str,
) -> Result<Vec<Gate3Line>, StoreError> {
    check_schema(client)?;
    let Some(period) = latest_complete_period(client)? else {
        return Ok(Vec::new());
    };
    let total = total.clamp(3, 300);
    let per_band = total / 3;
    let extra = total - per_band * 3;
    let picks = client.query(
        "WITH held AS (
             SELECT p.issuer_cik, count(DISTINCT p.filer_cik) AS holders
             FROM f13_position p
             WHERE p.period = $1::text::date AND p.issuer_cik IS NOT NULL
               AND p.put_call IS NULL AND p.share_type = 'SH' AND NOT p.shares_suspect
             GROUP BY p.issuer_cik HAVING count(DISTINCT p.filer_cik) >= $3
         ), eligible AS (
             SELECT h.*, ntile(3) OVER (ORDER BY h.holders DESC) AS band
             FROM held h
             WHERE EXISTS (SELECT 1 FROM issuer_shares s WHERE s.issuer_cik = h.issuer_cik AND s.period = $1::text::date)
               AND EXISTS (SELECT 1 FROM issuer_directory d WHERE d.cik = h.issuer_cik)
         ), ranked AS (
             SELECT e.*, row_number() OVER (PARTITION BY band ORDER BY md5($2 || '|' || e.issuer_cik::text)) AS rn
             FROM eligible e
         )
         SELECT issuer_cik, holders, band FROM ranked
         WHERE rn <= $4::bigint + CASE WHEN band <= $5::bigint THEN 1 ELSE 0 END
         ORDER BY band, rn",
        &[&period, &seed, &min_holders, &per_band, &extra],
    )?;
    let mut out = Vec::new();
    for p in &picks {
        let cik: i64 = p.get(0);
        let holders: i64 = p.get(1);
        let band: i32 = p.get(2);
        let stratum = match band {
            1 => "most_holders",
            2 => "middle",
            _ => "fewest_holders",
        };
        let Some(d) = client.query_opt(
            "SELECT coalesce(ticker, ''), name FROM issuer_directory WHERE cik = $1",
            &[&cik],
        )?
        else {
            continue;
        };
        let (ticker, company): (String, String) = (d.get(0), d.get(1));
        let Some(h) = company_holders(client, cik, Some(&period), top)? else {
            continue;
        };
        for r in &h.rows {
            out.push(Gate3Line {
                stratum,
                cik,
                ticker: ticker.clone(),
                company: company.clone(),
                period: period.clone(),
                holders,
                outstanding: h.outstanding.as_ref().map(|o| o.shares),
                outstanding_as_of: h.outstanding.as_ref().map(|o| o.as_of.clone()),
                outstanding_accession: h.outstanding.as_ref().map(|o| o.accession.clone()),
                manager_cik: r.filer_cik,
                manager: r.name.clone(),
                shares: r.shares,
                prev_shares: r.prev_shares,
                pct_of_company: h
                    .outstanding
                    .as_ref()
                    .filter(|o| o.shares > 0.0)
                    .map(|o| r.shares / o.shares * 100.0),
                report_accession: r.accession.clone(),
            });
        }
    }
    Ok(out)
}
