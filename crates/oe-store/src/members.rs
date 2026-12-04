//! Whose accounts a combination report's holdings came from (ADR 0012
//! addendum 6): the family of a manager that reports for several included
//! managers, each member's part and the filer's own, without counting a line
//! twice. Derived from the kept data-set zips by `oe f13-members`.

use crate::db::{check_schema, StoreError};
use crate::rows::copy_field;
use oe_bulk::f13::{DataSet, Read13f};
use postgres::Client;
use std::collections::{HashMap, HashSet};
use std::io::Write;

/// Replaces the member parts of one loaded data set (`read` is the same zip
/// read again; lines are numbered as `f13_holding` was, in reading order per
/// accession) and notes the data set as done. Returns the rows stored.
pub fn load_member_parts(
    client: &mut Client,
    ds: &DataSet,
    read: &Read13f,
) -> Result<u64, StoreError> {
    check_schema(client)?;
    let mine: HashSet<String> = client
        .query(
            "SELECT accession FROM f13_filing WHERE data_set = $1",
            &[&ds.name],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let mut lines: Vec<i32> = Vec::with_capacity(read.holdings.len());
    let mut line_of: HashMap<&str, i32> = HashMap::new();
    for h in &read.holdings {
        let n = line_of.entry(h.accession.as_str()).or_insert(0);
        *n += 1;
        lines.push(*n);
    }
    let mut tx = client.transaction()?;
    tx.execute(
        "DELETE FROM f13_holding_member m USING f13_filing f
         WHERE f.accession = m.accession AND f.data_set = $1",
        &[&ds.name],
    )?;
    let mut rows = 0u64;
    {
        let mut w = tx.copy_in(
            "COPY f13_holding_member (accession, line, managers, shares, value_usd) FROM STDIN",
        )?;
        for m in &read.members {
            let h = &read.holdings[m.holding];
            if !mine.contains(h.accession.as_str()) {
                continue;
            }
            let line = [
                copy_field(&h.accession),
                lines[m.holding].to_string(),
                copy_field(&m.managers),
                m.shares.to_string(),
                m.value.to_string(),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
            rows += 1;
        }
        w.finish()?;
    }
    tx.execute(
        "DELETE FROM f13_member_set WHERE data_set = $1",
        &[&ds.name],
    )?;
    tx.execute(
        "INSERT INTO f13_member_set (data_set, rows) VALUES ($1, $2)",
        &[&ds.name, &(rows as i64)],
    )?;
    tx.commit()?;
    Ok(rows)
}

/// The data sets whose member parts are stored.
pub fn member_sets(client: &mut Client) -> Result<HashSet<String>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query("SELECT data_set FROM f13_member_set", &[])?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

/// A manager a filing names as included, as numbered on its summary page.
#[derive(Debug, Clone, PartialEq)]
pub struct IncludedManager {
    pub sequence: i32,
    pub cik: Option<i64>,
    pub name: String,
}

/// One share of the report: the lines given to one list of included
/// managers (a single manager, or several that share the account).
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyPart {
    /// As filed: `21` or `2,3`.
    pub managers: String,
    /// Who the numbers are, in order; a number the filing does not list is
    /// missing here.
    pub who: Vec<IncludedManager>,
    pub value_usd: f64,
    /// Holdings (companies and classes) with a line in this part.
    pub holdings: i64,
}

/// A combination report split by whose accounts it is.
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyView {
    pub filer_cik: i64,
    pub period: String,
    pub accession: String,
    /// Shares (not options), as the manager's positions count them: all of
    /// the report, or one company's part when asked for one company.
    pub total_value_usd: f64,
    /// Lines naming no manager: the filer's own.
    pub own_value_usd: f64,
    /// The parts that name managers, largest first.
    pub parts: Vec<FamilyPart>,
    /// Every manager the filing lists as included, with or without lines.
    pub listed: Vec<IncludedManager>,
}

/// Splits the manager's report of `period` (the latest quarter it has when
/// `None`) by whose accounts each line is, for all its holdings or one
/// company. `None` when the manager has no positions that quarter or the
/// report names no managers on any line.
pub fn family_view(
    client: &mut Client,
    filer_cik: i64,
    period: Option<&str>,
    issuer_cik: Option<i64>,
) -> Result<Option<FamilyView>, StoreError> {
    check_schema(client)?;
    let period: Option<String> = match period {
        Some(p) => Some(p.to_string()),
        None => client
            .query_one(
                "SELECT max(period)::text FROM f13_position WHERE filer_cik = $1",
                &[&filer_cik],
            )?
            .get(0),
    };
    let Some(period) = period else {
        return Ok(None);
    };
    // What is counted: shares (not options), counts that can be right, and
    // one company when asked.
    const WHERE: &str = "p.filer_cik = $1 AND p.period = $2::text::date AND p.put_call IS NULL
                         AND p.share_type = 'SH' AND NOT p.shares_suspect
                         AND ($3::bigint IS NULL OR p.issuer_cik = $3)";
    let total = client.query_one(
        &format!(
            "SELECT min(p.accession), coalesce(sum(p.value_usd), 0)::float8
             FROM f13_position p WHERE {WHERE}"
        ),
        &[&filer_cik, &period, &issuer_cik],
    )?;
    let accession: Option<String> = total.get(0);
    let Some(accession) = accession else {
        return Ok(None);
    };
    let total_value: f64 = total.get(1);
    // A value filed in the wrong unit was put right on the position
    // (value_scaled 3 = times 1000, -3 = divided); the parts follow it.
    let parts = client.query(
        &format!(
            "SELECT m.managers, sum(m.value_usd * power(10::float8, p.value_scaled))::float8,
                    count(DISTINCT p.security_key)
             FROM f13_holding_member m
             JOIN f13_holding_link l ON l.accession = m.accession AND l.line = m.line
             JOIN f13_position p ON p.accession = m.accession AND p.security_key = l.security_key
             WHERE {WHERE}
             GROUP BY m.managers"
        ),
        &[&filer_cik, &period, &issuer_cik],
    )?;
    if parts.is_empty() {
        return Ok(None);
    }
    let listed: Vec<IncludedManager> = client
        .query(
            "SELECT sequence, other_cik, other_name FROM f13_other_manager
             WHERE accession = $1 AND kind = 'included' ORDER BY sequence",
            &[&accession],
        )?
        .iter()
        .map(|r| IncludedManager {
            sequence: r.get(0),
            cik: r.get(1),
            name: r.get(2),
        })
        .collect();
    let mut out: Vec<FamilyPart> = parts
        .iter()
        .map(|r| {
            let managers: String = r.get(0);
            let who = managers
                .split(',')
                .filter_map(|n| n.parse::<i32>().ok())
                .filter_map(|n| listed.iter().find(|m| m.sequence == n).cloned())
                .collect();
            FamilyPart {
                managers,
                who,
                value_usd: r.get(1),
                holdings: r.get(2),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.value_usd
            .total_cmp(&a.value_usd)
            .then_with(|| a.managers.cmp(&b.managers))
    });
    let attributed: f64 = out.iter().map(|p| p.value_usd).sum();
    // A line is one list's, so the parts cannot add up to more than the
    // report; a rounding difference is not the filer's own.
    let own = (total_value - attributed).max(0.0);
    Ok(Some(FamilyView {
        filer_cik,
        period,
        accession,
        total_value_usd: total_value,
        own_value_usd: own,
        parts: out,
        listed,
    }))
}
