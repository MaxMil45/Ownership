//! Shares outstanding from the SEC's XBRL frames (migration
//! `0014_shares_outstanding`): stored as fetched, then the count used for
//! each company and 13F quarter end is picked into `issuer_shares`.

use crate::db::{check_schema, StoreError};
use crate::rows::copy_field;
use oe_edgar::{CompanySharesFact, FrameFact};
use postgres::Client;
use std::io::Write;

/// The two concepts read, cover page first.
pub const SHARES_CONCEPTS: &[(&str, &str)] = &[
    ("dei", "EntityCommonStockSharesOutstanding"),
    ("us-gaap", "CommonStockSharesOutstanding"),
];

/// Returns the stored row count when this exact frame (`file_sha256`) is
/// already loaded, letting callers skip parsing the JSON file.
pub fn shares_frame_loaded(
    client: &mut Client,
    concept: &str,
    frame: &str,
    sha256: &str,
) -> Result<Option<u64>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query_opt(
            "SELECT rows FROM shares_outstanding_load WHERE concept = $1 AND frame = $2 AND file_sha256 = $3",
            &[&concept, &frame, &sha256],
        )?
        .map(|r| r.get::<_, i32>(0) as u64))
}

/// Replaces one frame's values (`concept` like `dei:EntityCommonStockSharesOutstanding`).
/// Counts of zero or less are left out. Returns the rows stored.
pub fn replace_shares_frame(
    client: &mut Client,
    concept: &str,
    frame: &str,
    frame_end: &str,
    facts: &[FrameFact],
    sha256: &str,
) -> Result<u64, StoreError> {
    check_schema(client)?;
    // The same file again: nothing to replace (and nothing for the steps
    // after this one to rebuild).
    if let Some(row) = client.query_opt(
        "SELECT rows FROM shares_outstanding_load WHERE concept = $1 AND frame = $2 AND file_sha256 = $3",
        &[&concept, &frame, &sha256],
    )? {
        return Ok(row.get::<_, i32>(0) as u64);
    }
    let mut tx = client.transaction()?;
    tx.execute(
        "DELETE FROM shares_outstanding_fact WHERE concept = $1 AND frame = $2",
        &[&concept, &frame],
    )?;
    let mut n = 0u64;
    {
        let mut w = tx.copy_in(
            "COPY shares_outstanding_fact (concept, frame, frame_end, cik, as_of, shares, accession) FROM STDIN",
        )?;
        let mut seen = std::collections::HashSet::new();
        for f in facts {
            if f.value <= 0.0 || !f.value.is_finite() || !seen.insert(f.cik) {
                continue;
            }
            let line = [
                copy_field(concept),
                copy_field(frame),
                frame_end.to_string(),
                f.cik.to_string(),
                copy_field(&f.end),
                f.value.to_string(),
                copy_field(&f.accession),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
            n += 1;
        }
        w.finish()?;
    }
    tx.execute(
        "INSERT INTO shares_outstanding_load (concept, frame, rows, file_sha256) VALUES ($1, $2, $3, $4)
         ON CONFLICT (concept, frame) DO UPDATE SET rows = EXCLUDED.rows, file_sha256 = EXCLUDED.file_sha256, loaded_at = now()",
        &[&concept, &frame, &(n as i32), &sha256],
    )?;
    tx.commit()?;
    Ok(n)
}

/// Rebuilds `issuer_shares` for every 13F quarter: the frame of that
/// quarter if the company is in it, else its latest count from up to 15
/// months before; the cover-page count before the balance-sheet one.
/// Returns (company-quarters, of them from an earlier frame).
pub fn build_issuer_shares(client: &mut Client) -> Result<(u64, u64), StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.batch_execute(
        "TRUNCATE issuer_shares;
         INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession)
         SELECT DISTINCT ON (f.cik, p.period) f.cik, p.period, f.shares, f.as_of, f.concept, f.accession
         FROM f13_period p
         JOIN shares_outstanding_fact f
           ON f.frame_end <= p.period AND f.frame_end > p.period - interval '15 months'
         ORDER BY f.cik, p.period, f.frame_end DESC, (f.concept LIKE 'dei:%') DESC,
                  (f.concept LIKE 'cover:%') DESC;
         ANALYZE issuer_shares;",
    )?;
    let r = tx.query_one(
        "SELECT count(*), count(*) FILTER (WHERE s.as_of < s.period - interval '3 months')
         FROM issuer_shares s",
        &[],
    )?;
    tx.commit()?;
    Ok((r.get::<_, i64>(0) as u64, r.get::<_, i64>(1) as u64))
}

/// The 13F quarter ends worth a shares-outstanding count: those most
/// managers reported (at least `min_managers`), newest first.
pub fn periods_for_shares(
    client: &mut Client,
    min_managers: i32,
) -> Result<Vec<String>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT period::text FROM f13_period WHERE managers >= $1 ORDER BY period DESC",
            &[&min_managers],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

/// The concept name cover-page counts are stored under.
pub const COVER_CONCEPT: &str = "cover:dei:EntityCommonStockSharesOutstanding";

/// Companies with 13F holders (at least `min_holders` managers, shares, not
/// options) but no shares-outstanding count, per quarter: (cik, period).
pub fn missing_share_counts(
    client: &mut Client,
    min_managers: i32,
    min_holders: i64,
) -> Result<Vec<(i64, String)>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT p.issuer_cik, p.period::text
             FROM f13_position p
             JOIN f13_period fp ON fp.period = p.period AND fp.managers >= $1
             WHERE p.issuer_cik IS NOT NULL AND p.put_call IS NULL AND p.share_type = 'SH'
               AND NOT p.shares_suspect
               AND NOT EXISTS (SELECT 1 FROM issuer_shares s
                               WHERE s.issuer_cik = p.issuer_cik AND s.period = p.period)
             GROUP BY p.issuer_cik, p.period
             HAVING count(DISTINCT p.filer_cik) >= $2
             ORDER BY p.issuer_cik, p.period",
            &[&min_managers, &min_holders],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// One count read from a report's cover page.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverCount {
    pub cik: i64,
    pub accession: String,
    /// The report's period (`YYYY-MM-DD`): stands in for the frame's end.
    pub report_date: String,
    pub as_of: String,
    pub shares: f64,
}

/// Stores counts read from cover pages (replacing the same report's).
pub fn store_cover_counts(client: &mut Client, counts: &[CoverCount]) -> Result<u64, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    let mut n = 0u64;
    for c in counts {
        if c.shares <= 0.0 || !c.shares.is_finite() {
            continue;
        }
        tx.execute(
            "INSERT INTO shares_outstanding_fact (concept, frame, frame_end, cik, as_of, shares, accession)
             VALUES ($1, $2, $3::text::date, $4, $5::text::date, $6, $2)
             ON CONFLICT (concept, frame, cik) DO UPDATE
             SET frame_end = EXCLUDED.frame_end, as_of = EXCLUDED.as_of, shares = EXCLUDED.shares
             WHERE (shares_outstanding_fact.frame_end, shares_outstanding_fact.as_of, shares_outstanding_fact.shares)
                   IS DISTINCT FROM (EXCLUDED.frame_end, EXCLUDED.as_of, EXCLUDED.shares)",
            &[&COVER_CONCEPT, &c.accession, &c.report_date, &c.cik, &c.as_of, &c.shares],
        )?;
        n += 1;
    }
    tx.commit()?;
    Ok(n)
}

/// Stores point-in-time shares-outstanding facts read from SEC `companyfacts`
/// JSON for one issuer, preserving the earliest `filed` date as `known_on`
/// (migration `0030_efficiency_and_method3`, finding #6).
pub fn store_companyfacts_shares(
    client: &mut Client,
    cik: i64,
    facts: &[CompanySharesFact],
) -> Result<u64, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    let mut n = 0u64;
    for f in facts {
        if f.shares <= 0.0 || !f.shares.is_finite() {
            continue;
        }
        let frame = format!("cf:{}", f.end);
        tx.execute(
            "INSERT INTO shares_outstanding_fact (concept, frame, frame_end, cik, as_of, shares, accession, known_on)
             VALUES ($1, $2, $3::text::date, $4, $3::text::date, $5, $6, $7::text::date)
             ON CONFLICT (concept, frame, cik) DO UPDATE
             SET shares = CASE
                     WHEN shares_outstanding_fact.known_on IS NULL
                          OR EXCLUDED.known_on < shares_outstanding_fact.known_on
                     THEN EXCLUDED.shares ELSE shares_outstanding_fact.shares END,
                 accession = CASE
                     WHEN shares_outstanding_fact.known_on IS NULL
                          OR EXCLUDED.known_on < shares_outstanding_fact.known_on
                     THEN EXCLUDED.accession ELSE shares_outstanding_fact.accession END,
                 known_on = LEAST(
                     coalesce(shares_outstanding_fact.known_on, EXCLUDED.known_on),
                     EXCLUDED.known_on
                 )",
            &[&f.concept, &frame, &f.end, &cik, &f.shares, &f.accession, &f.filed],
        )?;
        n += 1;
    }
    tx.execute(
        "INSERT INTO companyfacts_load (cik, facts) VALUES ($1, $2)
         ON CONFLICT (cik) DO UPDATE SET facts = EXCLUDED.facts, loaded_at = now()",
        &[&cik, &(n as i64)],
    )?;
    tx.commit()?;
    Ok(n)
}

/// Which issuer CIKs have already had their `companyfacts` share counts loaded.
pub fn companyfacts_loaded_ciks(
    client: &mut Client,
) -> Result<std::collections::HashSet<i64>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query("SELECT cik FROM companyfacts_load", &[])?
        .iter()
        .map(|r| r.get(0))
        .collect())
}
