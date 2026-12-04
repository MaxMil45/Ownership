//! Form N-PORT in the store (ADR 0014): each mutual fund's and ETF's stock
//! holdings, linked to companies the way 13F holdings are (CUSIP issuer
//! votes over company names, in memory), with the ticker as a second key.
//! Everything here is derived from the kept data-set zips.

use crate::db::{check_schema, StoreError};
use crate::f13::{link_holdings_checked, IssuerIndex};
use crate::rows::copy_field;
use oe_bulk::f13::Holding;
use oe_bulk::nport::{FundHolding, NportFiling, ReadNport};
use postgres::Client;
use std::collections::{HashMap, HashSet};
use std::io::Write;

/// How a fund's holding was tied to a company.
pub const LINK_BY_NAME: &str = "cusip_name";
pub const LINK_BY_TICKER: &str = "ticker";

/// The data sets loaded.
pub fn nport_sets(client: &mut Client) -> Result<HashSet<String>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query("SELECT name FROM nport_data_set", &[])?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

/// Tickers that name exactly one company, upper case: the SEC's current
/// ticker list first (a ticker it gives to one company is that company's,
/// even when an older CIK of a reorganised company filed under it), then the
/// tickers in the companies' own Forms 3/4/5 for the rest.
pub fn ticker_index(client: &mut Client) -> Result<HashMap<String, i64>, StoreError> {
    check_schema(client)?;
    fn unique(rows: Vec<postgres::Row>) -> HashMap<String, i64> {
        let mut seen: HashMap<String, Option<i64>> = HashMap::new();
        for r in rows {
            let t: String = r.get(0);
            let c: i64 = r.get(1);
            seen.entry(t)
                .and_modify(|v| {
                    if *v != Some(c) {
                        *v = None
                    }
                })
                .or_insert(Some(c));
        }
        seen.into_iter()
            .filter_map(|(t, c)| c.map(|c| (t, c)))
            .collect()
    }
    let listed = client.query("SELECT upper(ticker), cik FROM sec_company", &[])?;
    let listed_tickers: HashSet<String> = listed.iter().map(|r| r.get::<_, String>(0)).collect();
    let mut out = unique(listed);
    let filed = client.query(
        "SELECT upper(ticker), cik FROM issuer_directory WHERE ticker IS NOT NULL AND ticker <> ''",
        &[],
    )?;
    for (t, c) in unique(filed) {
        if !listed_tickers.contains(&t) {
            out.insert(t, c);
        }
    }
    Ok(out)
}

/// Links each holding to a company:
/// 1. as 13F holdings are: the CUSIP's issuer part votes over the company
///    names the holdings give, refusing a company far smaller than the
///    shares held (names written with dots, `Amazon.com`, read as words);
/// 2. a CUSIP issuer still unlinked takes the company its holdings' tickers
///    name, when at least [`MIN_TICKER_VOTES`] holdings give a ticker of one
///    company and that company has over half of the ticker votes;
/// 3. a holding without a usable CUSIP takes the company its own ticker names.
///
/// Returns (company, how) per holding.
pub fn link_fund_holdings(
    holdings: &[FundHolding],
    index: &IssuerIndex,
    tickers: &HashMap<String, i64>,
) -> Vec<(Option<i64>, Option<&'static str>)> {
    let as13f: Vec<Holding> = holdings
        .iter()
        .map(|h| Holding {
            accession: h.accession.clone(),
            cusip: h.cusip.clone(),
            issuer_name: h.issuer_name.replace('.', " "),
            class_title: h.title.clone(),
            figi: None,
            put_call: None,
            // A short position is no holding: kept out of the size check.
            share_type: if h.short { "SHORT".into() } else { "SH".into() },
            shares: h.shares,
            value: h.value_usd,
            voting_sole: 0.0,
            voting_shared: 0.0,
            voting_none: 0.0,
            rows: h.rows,
        })
        .collect();
    let by_name = link_holdings_checked(&as13f, &index.names, &index.outstanding);
    // Ticker votes per CUSIP issuer.
    let mut votes: HashMap<&str, HashMap<i64, usize>> = HashMap::new();
    for h in holdings {
        if let (Some(i), Some(c)) = (
            h.cusip.get(..6),
            h.ticker.as_ref().and_then(|t| tickers.get(t)),
        ) {
            *votes.entry(i).or_default().entry(*c).or_default() += 1;
        }
    }
    let by_ticker_vote: HashMap<&str, i64> = votes
        .into_iter()
        .filter_map(|(i, v)| {
            let total: usize = v.values().sum();
            let (c, n) = v
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?;
            (n >= MIN_TICKER_VOTES && n * 2 > total).then_some((i, c))
        })
        .collect();
    holdings
        .iter()
        .zip(by_name)
        .map(|(h, l)| {
            if let Some(c) = l {
                return (Some(c), Some(LINK_BY_NAME));
            }
            let voted = h.cusip.get(..6).and_then(|i| by_ticker_vote.get(i));
            let own = h.ticker.as_ref().and_then(|t| tickers.get(t));
            match (voted, own) {
                (Some(&c), _) => (Some(c), Some(LINK_BY_TICKER)),
                (None, Some(&c)) if h.cusip.is_empty() => (Some(c), Some(LINK_BY_TICKER)),
                _ => (None, None),
            }
        })
        .collect()
}

/// Holdings with a ticker of one company that a CUSIP issuer needs before
/// the ticker decides for all its holdings.
pub const MIN_TICKER_VOTES: usize = 3;

fn series_key(f: &NportFiling) -> String {
    match &f.series_id {
        Some(id) => id.clone(),
        None => format!(
            "r{}:{}",
            f.registrant_cik,
            f.series_name.trim().to_ascii_uppercase()
        ),
    }
}

fn opt_f(v: Option<f64>) -> String {
    v.filter(|x| x.is_finite())
        .map_or_else(|| "\\N".to_string(), |x| x.to_string())
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NportLoadReport {
    pub already_loaded: bool,
    pub filings: u64,
    pub holdings: u64,
    pub linked: u64,
    pub by_ticker: u64,
}

/// Loads one data set; with `replace`, a data set already loaded is emptied
/// and loaded again (new links), otherwise it is skipped. Run
/// [`rebuild_nport_current`] after.
pub fn load_nport_set(
    client: &mut Client,
    name: &str,
    url: &str,
    read: &ReadNport,
    links: &[(Option<i64>, Option<&'static str>)],
    replace: bool,
) -> Result<NportLoadReport, StoreError> {
    check_schema(client)?;
    let mut report = NportLoadReport::default();
    let have: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM nport_data_set WHERE name = $1)",
            &[&name],
        )?
        .get(0);
    if have && !replace {
        report.already_loaded = true;
        return Ok(report);
    }
    // A report in an earlier data set is not loaded twice (late copies).
    let elsewhere: HashSet<String> = client
        .query(
            "SELECT accession FROM nport_filing WHERE data_set <> $1",
            &[&name],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let mut tx = client.transaction()?;
    tx.execute(
        "DELETE FROM nport_holding h USING nport_filing f
         WHERE f.accession = h.accession AND f.data_set = $1",
        &[&name],
    )?;
    tx.execute("DELETE FROM nport_filing WHERE data_set = $1", &[&name])?;
    tx.execute("DELETE FROM nport_data_set WHERE name = $1", &[&name])?;
    let new: Vec<&NportFiling> = read
        .filings
        .iter()
        .filter(|f| !elsewhere.contains(&f.accession))
        .collect();
    let new_set: HashSet<&str> = new.iter().map(|f| f.accession.as_str()).collect();
    let linked = read
        .holdings
        .iter()
        .zip(links)
        .filter(|(h, l)| new_set.contains(h.accession.as_str()) && l.0.is_some())
        .count() as i32;
    let kept = read
        .holdings
        .iter()
        .filter(|h| new_set.contains(h.accession.as_str()))
        .count() as i32;
    tx.execute(
        "INSERT INTO nport_data_set (name, url, filings, holdings, linked) VALUES ($1, $2, $3, $4, $5)",
        &[&name, &url, &(new.len() as i32), &kept, &linked],
    )?;
    {
        let mut w = tx.copy_in(
            "COPY nport_filing (accession, data_set, registrant_cik, registrant_name, series_key, series_id,
                 series_name, report_date, filed_on, sub_type, net_assets) FROM STDIN",
        )?;
        for f in &new {
            let line = [
                copy_field(&f.accession),
                copy_field(name),
                f.registrant_cik.to_string(),
                copy_field(&f.registrant_name),
                copy_field(&series_key(f)),
                f.series_id
                    .as_deref()
                    .map_or_else(|| "\\N".to_string(), copy_field),
                copy_field(&f.series_name),
                f.report_date.to_string(),
                f.filed_on.to_string(),
                copy_field(&f.sub_type),
                opt_f(f.net_assets),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
            report.filings += 1;
        }
        w.finish()?;
    }
    {
        let mut w = tx.copy_in(
            "COPY nport_holding (accession, line, issuer_cik, issuer_name, title, asset_cat, short, shares,
                 value_usd, pct_of_fund, country, linked_by) FROM STDIN",
        )?;
        let mut line_of: HashMap<&str, i32> = HashMap::new();
        for (h, (cik, by)) in read.holdings.iter().zip(links) {
            if !new_set.contains(h.accession.as_str()) {
                continue;
            }
            let n = line_of.entry(h.accession.as_str()).or_insert(0);
            *n += 1;
            let line = [
                copy_field(&h.accession),
                n.to_string(),
                cik.map_or_else(|| "\\N".to_string(), |c| c.to_string()),
                copy_field(&h.issuer_name),
                copy_field(&h.title),
                copy_field(&h.asset_cat),
                h.short.to_string(),
                h.shares.to_string(),
                h.value_usd.to_string(),
                opt_f(h.pct_of_fund),
                h.country
                    .as_deref()
                    .map_or_else(|| "\\N".to_string(), copy_field),
                by.map_or_else(|| "\\N".to_string(), copy_field),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
            report.holdings += 1;
            if cik.is_some() {
                report.linked += 1;
            }
            if *by == Some(LINK_BY_TICKER) {
                report.by_ticker += 1;
            }
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(report)
}

/// Rebuilds which report counts for each fund and date (the latest filed).
pub fn rebuild_nport_current(client: &mut Client) -> Result<u64, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE nport_current")?;
    let n = tx.execute(
        "INSERT INTO nport_current (series_key, report_date, accession)
         SELECT DISTINCT ON (series_key, report_date) series_key, report_date, accession
         FROM nport_filing
         ORDER BY series_key, report_date, filed_on DESC, accession DESC",
        &[],
    )?;
    tx.commit()?;
    client.batch_execute("ANALYZE nport_current; ANALYZE nport_holding; ANALYZE nport_filing")?;
    Ok(n)
}

/// A fund's reports are counted on a company page only if this recent,
/// against the newest report loaded: a fund that stopped reporting drops out.
pub const RECENT_MONTHS: i32 = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct FundRow {
    pub series_key: String,
    pub series_name: String,
    pub registrant_cik: i64,
    pub registrant_name: String,
    pub report_date: String,
    pub filed_on: String,
    pub accession: String,
    pub shares: f64,
    pub value_usd: f64,
    /// Percent of the fund's net assets, as filed.
    pub pct_of_fund: Option<f64>,
    pub net_assets: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyFunds {
    pub issuer_cik: i64,
    /// The newest report date loaded, and the oldest still counted.
    pub latest_report: String,
    pub counted_from: String,
    pub funds: i64,
    pub shares: f64,
    pub value_usd: f64,
    /// Funds reporting a short position, and its shares.
    pub short_funds: i64,
    pub short_shares: f64,
    /// The company's latest shares outstanding, when known: (shares, as of).
    pub outstanding: Option<(f64, String)>,
    /// Largest first (shares), at most `limit`.
    pub rows: Vec<FundRow>,
}

/// The funds and ETFs whose latest report (within [`RECENT_MONTHS`] of the
/// newest loaded) holds the company's stock. `None` when none does.
pub fn company_funds(
    client: &mut Client,
    issuer_cik: i64,
    limit: i64,
) -> Result<Option<CompanyFunds>, StoreError> {
    check_schema(client)?;
    let span: Option<(String, String)> = client
        .query_one(
            "SELECT max(report_date)::text,
                    (max(report_date) - make_interval(months => $1))::date::text
             FROM nport_current",
            &[&RECENT_MONTHS],
        )
        .map(|r| {
            let a: Option<String> = r.get(0);
            let b: Option<String> = r.get(1);
            a.zip(b)
        })?;
    let Some((latest, from)) = span else {
        return Ok(None);
    };
    const CUR: &str = "WITH cur AS (
             SELECT DISTINCT ON (c.series_key) c.series_key, c.report_date, c.accession
             FROM nport_current c
             WHERE c.report_date > $2::text::date
             ORDER BY c.series_key, c.report_date DESC
         )";
    let rows: Vec<FundRow> = client
        .query(
            &format!(
                "{CUR}
                 SELECT f.series_key, f.series_name, f.registrant_cik, f.registrant_name,
                        c.report_date::text, f.filed_on::text, f.accession,
                        sum(h.shares), sum(h.value_usd), sum(h.pct_of_fund), f.net_assets
                 FROM nport_holding h
                 JOIN cur c ON c.accession = h.accession
                 JOIN nport_filing f ON f.accession = h.accession
                 WHERE h.issuer_cik = $1 AND NOT h.short
                 GROUP BY f.series_key, f.series_name, f.registrant_cik, f.registrant_name,
                          c.report_date, f.filed_on, f.accession, f.net_assets
                 ORDER BY sum(h.shares) DESC, f.series_key
                 LIMIT $3"
            ),
            &[&issuer_cik, &from, &limit],
        )?
        .iter()
        .map(|r| FundRow {
            series_key: r.get(0),
            series_name: r.get(1),
            registrant_cik: r.get(2),
            registrant_name: r.get(3),
            report_date: r.get(4),
            filed_on: r.get(5),
            accession: r.get(6),
            shares: r.get(7),
            value_usd: r.get(8),
            pct_of_fund: r.get(9),
            net_assets: r.get(10),
        })
        .collect();
    let t = client.query_one(
        &format!(
            "{CUR}
             SELECT count(DISTINCT c.series_key) FILTER (WHERE NOT h.short),
                    coalesce(sum(h.shares) FILTER (WHERE NOT h.short), 0)::float8,
                    coalesce(sum(h.value_usd) FILTER (WHERE NOT h.short), 0)::float8,
                    count(DISTINCT c.series_key) FILTER (WHERE h.short),
                    coalesce(sum(h.shares) FILTER (WHERE h.short), 0)::float8
             FROM nport_holding h JOIN cur c ON c.accession = h.accession
             WHERE h.issuer_cik = $1"
        ),
        &[&issuer_cik, &from],
    )?;
    let funds: i64 = t.get(0);
    let short_funds: i64 = t.get(3);
    if funds == 0 && short_funds == 0 {
        return Ok(None);
    }
    let outstanding = client
        .query_opt(
            "SELECT shares, as_of::text FROM issuer_shares WHERE issuer_cik = $1
             ORDER BY period DESC LIMIT 1",
            &[&issuer_cik],
        )?
        .map(|r| (r.get(0), r.get(1)));
    Ok(Some(CompanyFunds {
        issuer_cik,
        latest_report: latest,
        counted_from: from,
        funds,
        shares: t.get(1),
        value_usd: t.get(2),
        short_funds,
        short_shares: t.get(4),
        outstanding,
        rows,
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeriesHolding {
    pub issuer_cik: Option<i64>,
    pub issuer_name: String,
    pub title: String,
    pub short: bool,
    pub shares: f64,
    pub value_usd: f64,
    pub pct_of_fund: Option<f64>,
    pub country: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FundSeries {
    pub series_key: String,
    pub series_id: Option<String>,
    pub series_name: String,
    pub registrant_cik: i64,
    pub registrant_name: String,
    pub report_date: String,
    pub filed_on: String,
    pub accession: String,
    pub net_assets: Option<f64>,
    /// Stock holdings in this report (all, not only those shown).
    pub holdings: i64,
    pub stock_value_usd: f64,
    /// Every report loaded: (report date, net assets, stock holdings).
    pub reports: Vec<(String, Option<f64>, i64)>,
    /// Largest first (value), at most `limit`.
    pub rows: Vec<SeriesHolding>,
}

/// One fund's latest report: its stock holdings, largest first.
pub fn fund_series(
    client: &mut Client,
    series_key: &str,
    limit: i64,
) -> Result<Option<FundSeries>, StoreError> {
    check_schema(client)?;
    let Some(head) = client.query_opt(
        "SELECT f.series_key, f.series_id, f.series_name, f.registrant_cik, f.registrant_name,
                c.report_date::text, f.filed_on::text, f.accession, f.net_assets
         FROM nport_current c JOIN nport_filing f ON f.accession = c.accession
         WHERE c.series_key = $1 ORDER BY c.report_date DESC LIMIT 1",
        &[&series_key],
    )?
    else {
        return Ok(None);
    };
    let accession: String = head.get(7);
    let totals = client.query_one(
        "SELECT count(*), coalesce(sum(value_usd) FILTER (WHERE NOT short), 0)::float8
         FROM nport_holding WHERE accession = $1",
        &[&accession],
    )?;
    let reports = client
        .query(
            "SELECT c.report_date::text, f.net_assets,
                    (SELECT count(*) FROM nport_holding h WHERE h.accession = c.accession)
             FROM nport_current c JOIN nport_filing f ON f.accession = c.accession
             WHERE c.series_key = $1 ORDER BY c.report_date",
            &[&series_key],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let rows = client
        .query(
            "SELECT issuer_cik, issuer_name, title, short, shares, value_usd, pct_of_fund, country
             FROM nport_holding WHERE accession = $1
             ORDER BY value_usd DESC, line LIMIT $2",
            &[&accession, &limit],
        )?
        .iter()
        .map(|r| SeriesHolding {
            issuer_cik: r.get(0),
            issuer_name: r.get(1),
            title: r.get(2),
            short: r.get(3),
            shares: r.get(4),
            value_usd: r.get(5),
            pct_of_fund: r.get(6),
            country: r.get(7),
        })
        .collect();
    Ok(Some(FundSeries {
        series_key: head.get(0),
        series_id: head.get(1),
        series_name: head.get(2),
        registrant_cik: head.get(3),
        registrant_name: head.get(4),
        report_date: head.get(5),
        filed_on: head.get(6),
        accession,
        net_assets: head.get(8),
        holdings: totals.get(0),
        stock_value_usd: totals.get(1),
        reports,
        rows,
    }))
}

/// Funds whose name contains `text` (from 3 letters), latest report first:
/// (series key, series name, registrant name, latest report date).
pub fn find_funds(
    client: &mut Client,
    text: &str,
    limit: i64,
) -> Result<Vec<(String, String, String, String)>, StoreError> {
    check_schema(client)?;
    let t = text.trim();
    if t.chars().count() < 3 {
        return Ok(Vec::new());
    }
    let pattern = format!(
        "%{}%",
        t.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    Ok(client
        .query(
            "SELECT * FROM (
                 SELECT DISTINCT ON (f.series_key) f.series_key, f.series_name, f.registrant_name,
                        c.report_date::text AS report_date
                 FROM nport_current c JOIN nport_filing f ON f.accession = c.accession
                 WHERE f.series_name ILIKE $1
                 ORDER BY f.series_key, c.report_date DESC
             ) x ORDER BY report_date DESC, series_name LIMIT $2",
            &[&pattern, &limit.max(0)],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect())
}
