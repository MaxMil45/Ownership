//! `research.sc13d_history@1` (`research/specs/sc13d_history.v1.md`): the
//! pre-XML Schedule 13D originals read by extractor E1, stored append-only in
//! `schedule13_text_filing`, and each load's checks in `schedule13_text_load`.

use crate::db::{check_schema, StoreError};
use postgres::Client;

/// One filing as the history step wrote it (`None` = not stated / not read).
#[derive(Debug, Clone, PartialEq)]
pub struct TextFilingRow {
    pub accession: String,
    pub listed_cik: i64,
    /// `YYYY-MM-DD`.
    pub known_on: String,
    pub accepted_eastern: Option<String>,
    /// `ok`, `unreadable`, `not_13d` or `missing`.
    pub status: String,
    pub subject_cik: Option<i64>,
    /// Filer CIKs from the header, comma-separated.
    pub filer_ciks: String,
    pub event_date: Option<String>,
    pub event_date_suspect: bool,
    pub largest_percent: Option<f64>,
    pub largest_shares: Option<f64>,
    pub persons: Option<i32>,
    pub item4_group: Option<String>,
    pub item4_text: Option<String>,
    pub raw_sha256: Option<String>,
    pub raw_bytes: Option<i64>,
}

/// Inserts the rows not stored yet (one transaction); returns how many were new.
pub fn insert_text_filings(
    client: &mut Client,
    rows: &[TextFilingRow],
    extractor: &str,
) -> Result<usize, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    let stmt = tx.prepare(
        "INSERT INTO schedule13_text_filing (accession, listed_cik, known_on, accepted_eastern,
             status, subject_cik, filer_ciks, event_date, event_date_suspect, largest_percent,
             largest_shares, persons, item4_group, item4_text, raw_sha256, raw_bytes, extractor)
         VALUES ($1, $2, $3::text::date, $4, $5, $6, $7, $8::text::date, $9, $10, $11, $12,
                 $13, $14, $15, $16, $17)
         ON CONFLICT (accession, extractor) DO NOTHING",
    )?;
    let mut inserted = 0;
    for r in rows {
        inserted += tx.execute(
            &stmt,
            &[
                &r.accession,
                &r.listed_cik,
                &r.known_on,
                &r.accepted_eastern,
                &r.status,
                &r.subject_cik,
                &r.filer_ciks,
                &r.event_date,
                &r.event_date_suspect,
                &r.largest_percent,
                &r.largest_shares,
                &r.persons,
                &r.item4_group,
                &r.item4_text,
                &r.raw_sha256,
                &r.raw_bytes,
                &extractor,
            ],
        )? as usize;
    }
    tx.commit()?;
    Ok(inserted)
}

/// Records one load with its checks (free text, one check per line).
pub fn record_text_load(
    client: &mut Client,
    extractor: &str,
    population: usize,
    inserted: usize,
    checks: &str,
    accepted: bool,
) -> Result<(), StoreError> {
    check_schema(client)?;
    client.execute(
        "INSERT INTO schedule13_text_load (extractor, population, inserted, checks, accepted)
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &extractor,
            &(population as i32),
            &(inserted as i32),
            &checks,
            &accepted,
        ],
    )?;
    Ok(())
}

/// Rows stored per status.
pub fn text_filing_counts(client: &mut Client) -> Result<Vec<(String, i64)>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT status, count(*) FROM schedule13_text_filing GROUP BY status ORDER BY status",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}
