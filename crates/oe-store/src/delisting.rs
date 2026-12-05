//! Delisting and bankruptcy filings from EDGAR (Form 25 / 25-NSE / Form 15 and
//! Form 8-K Items 3.01 & 1.03), used for `method@3` survivorship reporting and
//! Track 1 diagnostic counts (migration `0030_efficiency_and_method3`).

use crate::db::{check_schema, StoreError};
use postgres::Client;

/// EDGAR daily-index form types that signal delisting or deregistration.
pub const DELISTING_FORMS: &[&str] = &[
    "25", "25-NSE", "25/A", "25-NSE/A", "15-12G", "15-12B", "15-15D", "15F-12G", "15F-12B",
    "15F-15D", "15",
];

/// Form 8-K items signalling delisting notice (3.01) or bankruptcy (1.03).
pub const DELISTING_8K_ITEMS: &[&str] = &["3.01", "1.03"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelistingRow {
    pub issuer_cik: i64,
    /// US Eastern date the filing became public (`YYYY-MM-DD`).
    pub known_on: String,
    pub form: String,
    pub accession: String,
    /// Empty for Form 25/15; `"3.01"` or `"1.03"` for Form 8-K.
    pub item: String,
}

/// Inserts delisting/bankruptcy filings idempotently. Returns rows added.
pub fn load_delistings(client: &mut Client, rows: &[DelistingRow]) -> Result<u64, StoreError> {
    check_schema(client)?;
    if rows.is_empty() {
        return Ok(0);
    }
    let mut added = 0u64;
    for chunk in rows.chunks(2000) {
        let ciks: Vec<i64> = chunk.iter().map(|r| r.issuer_cik).collect();
        let days: Vec<&str> = chunk.iter().map(|r| r.known_on.as_str()).collect();
        let forms: Vec<&str> = chunk.iter().map(|r| r.form.as_str()).collect();
        let accs: Vec<&str> = chunk.iter().map(|r| r.accession.as_str()).collect();
        let items: Vec<&str> = chunk.iter().map(|r| r.item.as_str()).collect();
        added += client.execute(
            "INSERT INTO delisting (issuer_cik, known_on, form, accession, item)
             SELECT u.c, u.d::text::date, u.f, u.a, u.i
             FROM unnest($1::bigint[], $2::text[], $3::text[], $4::text[], $5::text[])
                  AS u(c, d, f, a, i)
             ON CONFLICT DO NOTHING",
            &[&ciks, &days, &forms, &accs, &items],
        )?;
    }
    Ok(added)
}

/// Total stored delisting/bankruptcy records.
pub fn delisting_count(client: &mut Client) -> Result<i64, StoreError> {
    check_schema(client)?;
    Ok(client
        .query_one("SELECT count(*) FROM delisting", &[])?
        .get(0))
}
