//! Inputs of `company.bankruptcy@1` (ADR 0016 addendum 4, migration `0036`):
//! Form 8-K items and late-filing notices from the SEC's bulk `submissions.zip`, and
//! US-GAAP facts as first reported from `companyfacts.zip`.

use crate::db::{check_schema, StoreError};
use crate::delisting::{load_delistings, DelistingRow, DELISTING_8K_ITEMS};
use oe_edgar::{CompanyFinancialFact, FilingRef};
use postgres::Client;

/// Forms kept from the submissions lists: 8-Ks (with their items) and late-filing notices.
pub const ITEM_FORMS: &[&str] = &["8-K", "8-K/A"];
pub const LATE_NOTICE_FORMS: &[&str] = &[
    "NT 10-K",
    "NT 10-K/A",
    "NT 10-Q",
    "NT 10-Q/A",
    "NT 20-F",
    "NT 20-F/A",
];

/// Filings before this day are not kept (the model's earliest look-back is 2013).
pub const FILING_ITEMS_FROM: &str = "2012-01-01";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilingItemRow {
    pub issuer_cik: i64,
    /// US Eastern acceptance date.
    pub known_on: String,
    pub form: String,
    pub accession: String,
    /// One 8-K item (`"1.03"`), or `""` for a late-filing notice.
    pub item: String,
    /// The filing's primary document (file name); empty when unknown.
    pub primary_document: String,
}

/// The rows a company's filing list contributes: one per 8-K item, one per late notice.
pub fn filing_item_rows(cik: i64, filings: &[FilingRef]) -> Vec<FilingItemRow> {
    let mut out = Vec::new();
    for f in filings {
        let is_8k = ITEM_FORMS.contains(&f.form.as_str());
        if !is_8k && !LATE_NOTICE_FORMS.contains(&f.form.as_str()) {
            continue;
        }
        let Some(day) = f.known_on().map(|d| d.to_string()) else {
            continue;
        };
        if day.as_str() < FILING_ITEMS_FROM {
            continue;
        }
        let row = |item: &str| FilingItemRow {
            issuer_cik: cik,
            known_on: day.clone(),
            form: f.form.clone(),
            accession: f.accession.clone(),
            item: item.to_string(),
            primary_document: f.raw_document().to_string(),
        };
        if is_8k {
            let mut items = f.item_list();
            items.sort_unstable();
            items.dedup();
            out.extend(items.into_iter().map(row));
        } else {
            out.push(row(""));
        }
    }
    out
}

/// Stores filing items (idempotent). 8-K Items 1.03 and 3.01 also go to `delisting`,
/// whose `method@3` survivorship counts read them. Returns rows added to `issuer_filing_item`.
pub fn load_filing_items(client: &mut Client, rows: &[FilingItemRow]) -> Result<u64, StoreError> {
    check_schema(client)?;
    let mut added = 0u64;
    for chunk in rows.chunks(5000) {
        let ciks: Vec<i64> = chunk.iter().map(|r| r.issuer_cik).collect();
        let days: Vec<&str> = chunk.iter().map(|r| r.known_on.as_str()).collect();
        let forms: Vec<&str> = chunk.iter().map(|r| r.form.as_str()).collect();
        let accs: Vec<&str> = chunk.iter().map(|r| r.accession.as_str()).collect();
        let items: Vec<&str> = chunk.iter().map(|r| r.item.as_str()).collect();
        added += client.execute(
            "INSERT INTO issuer_filing_item (issuer_cik, known_on, form, accession, item)
             SELECT u.c, u.d::date, u.f, u.a, u.i
             FROM unnest($1::bigint[], $2::text[], $3::text[], $4::text[], $5::text[])
                  AS u(c, d, f, a, i)
             ON CONFLICT DO NOTHING",
            &[&ciks, &days, &forms, &accs, &items],
        )?;
    }
    // Item 5.02 filings: where to read them (company.leadership_change@2).
    let docs: Vec<&FilingItemRow> = rows
        .iter()
        .filter(|r| r.item == "5.02" && r.form == "8-K" && !r.primary_document.is_empty())
        .collect();
    for chunk in docs.chunks(5000) {
        let accs: Vec<&str> = chunk.iter().map(|r| r.accession.as_str()).collect();
        let ciks: Vec<i64> = chunk.iter().map(|r| r.issuer_cik).collect();
        let days: Vec<&str> = chunk.iter().map(|r| r.known_on.as_str()).collect();
        let files: Vec<&str> = chunk.iter().map(|r| r.primary_document.as_str()).collect();
        client.execute(
            "INSERT INTO eight_k_document (accession, issuer_cik, known_on, primary_document)
             SELECT u.a, u.c, u.d::date, u.f
             FROM unnest($1::text[], $2::bigint[], $3::text[], $4::text[]) AS u(a, c, d, f)
             ON CONFLICT (accession, issuer_cik) DO UPDATE SET primary_document = EXCLUDED.primary_document",
            &[&accs, &ciks, &days, &files],
        )?;
    }
    let delist: Vec<DelistingRow> = rows
        .iter()
        .filter(|r| DELISTING_8K_ITEMS.contains(&r.item.as_str()))
        .map(|r| DelistingRow {
            issuer_cik: r.issuer_cik,
            known_on: r.known_on.clone(),
            form: r.form.clone(),
            accession: r.accession.clone(),
            item: r.item.clone(),
        })
        .collect();
    load_delistings(client, &delist)?;
    Ok(added)
}

/// Whether a fact is one the model reads: a balance-sheet instant, or a duration of
/// 340 to 390 days (a fiscal year). Quarterly and year-to-date durations are left out.
pub fn keep_financial_fact(f: &CompanyFinancialFact) -> bool {
    if f.start.is_empty() {
        return true;
    }
    match (
        f.start.parse::<oe_core::Date>(),
        f.end.parse::<oe_core::Date>(),
    ) {
        (Ok(s), Ok(e)) => (340..=390).contains(&s.days_until(e)),
        _ => false,
    }
}

/// Stores facts of many companies (idempotent; a repeat keeps the earliest `filed`).
/// Returns rows inserted or moved to an earlier filing.
pub fn load_financial_facts(
    client: &mut Client,
    facts: &[(i64, CompanyFinancialFact)],
) -> Result<u64, StoreError> {
    check_schema(client)?;
    // One row per key and statement: PostgreSQL refuses to update a row twice in one
    // INSERT, so a batch keeps only the earliest filing of each period.
    let mut first: std::collections::BTreeMap<
        (i64, &str, &str, &str),
        &(i64, CompanyFinancialFact),
    > = std::collections::BTreeMap::new();
    for row in facts.iter().filter(|(_, f)| keep_financial_fact(f)) {
        let key = (
            row.0,
            row.1.concept.as_str(),
            row.1.start.as_str(),
            row.1.end.as_str(),
        );
        match first.get(&key) {
            Some(prev) if prev.1.filed <= row.1.filed => {}
            _ => {
                first.insert(key, row);
            }
        }
    }
    let kept: Vec<&(i64, CompanyFinancialFact)> = first.into_values().collect();
    let mut n = 0u64;
    for chunk in kept.chunks(10_000) {
        let ciks: Vec<i64> = chunk.iter().map(|(c, _)| *c).collect();
        let concepts: Vec<&str> = chunk.iter().map(|(_, f)| f.concept.as_str()).collect();
        let starts: Vec<&str> = chunk.iter().map(|(_, f)| f.start.as_str()).collect();
        let ends: Vec<&str> = chunk.iter().map(|(_, f)| f.end.as_str()).collect();
        let filed: Vec<&str> = chunk.iter().map(|(_, f)| f.filed.as_str()).collect();
        let values: Vec<f64> = chunk.iter().map(|(_, f)| f.value).collect();
        let accs: Vec<&str> = chunk.iter().map(|(_, f)| f.accession.as_str()).collect();
        n += client.execute(
            "INSERT INTO financial_fact (cik, concept, period_start, period_end, filed, value, accession)
             SELECT u.c, u.k, u.s, u.e::date, u.f::date, u.v, u.a
             FROM unnest($1::bigint[], $2::text[], $3::text[], $4::text[], $5::text[],
                         $6::float8[], $7::text[]) AS u(c, k, s, e, f, v, a)
             ON CONFLICT (cik, concept, period_start, period_end) DO UPDATE
             SET filed = EXCLUDED.filed, value = EXCLUDED.value, accession = EXCLUDED.accession
             WHERE EXCLUDED.filed < financial_fact.filed",
            &[&ciks, &concepts, &starts, &ends, &filed, &values, &accs],
        )?;
    }
    Ok(n)
}

/// Records one bulk file read.
pub fn log_bulk_load(
    client: &mut Client,
    name: &str,
    companies: i64,
    rows_added: i64,
) -> Result<(), StoreError> {
    client.execute(
        "INSERT INTO sec_bulk_load (name, companies, rows_added) VALUES ($1, $2, $3)",
        &[&name, &companies, &rows_added],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filing(form: &str, accepted: &str, items: &str) -> FilingRef {
        FilingRef {
            accession: format!("acc-{form}-{accepted}"),
            form: form.into(),
            filing_date: accepted.get(..10).unwrap_or("").into(),
            report_date: String::new(),
            acceptance_date_time: accepted.into(),
            primary_document: String::new(),
            items: items.into(),
        }
    }

    #[test]
    fn keeps_8k_items_and_late_notices_only() {
        let rows = filing_item_rows(
            7,
            &[
                // 01:00 UTC on 2 May is 21:00 on 1 May in New York.
                filing("8-K", "2024-05-02T01:00:00.000Z", "1.03,9.01,1.03"),
                filing("NT 10-K", "2024-04-01T14:00:00.000Z", ""),
                filing("10-K", "2024-03-01T14:00:00.000Z", ""),
                filing("8-K", "2011-06-01T14:00:00.000Z", "3.01"),
            ],
        );
        let got: Vec<(&str, &str, &str)> = rows
            .iter()
            .map(|r| (r.form.as_str(), r.known_on.as_str(), r.item.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("8-K", "2024-05-01", "1.03"),
                ("8-K", "2024-05-01", "9.01"),
                ("NT 10-K", "2024-04-01", ""),
            ]
        );
    }

    #[test]
    fn keeps_instants_and_fiscal_years_only() {
        let fact = |start: &str, end: &str| CompanyFinancialFact {
            concept: "NetIncomeLoss".into(),
            start: start.into(),
            end: end.into(),
            filed: "2021-03-01".into(),
            value: 1.0,
            accession: "a".into(),
        };
        assert!(keep_financial_fact(&fact("", "2020-12-31")));
        assert!(keep_financial_fact(&fact("2020-01-01", "2020-12-31")));
        assert!(keep_financial_fact(&fact("2019-12-29", "2020-12-26"))); // 52-53 week year
        assert!(!keep_financial_fact(&fact("2020-10-01", "2020-12-31")));
        assert!(!keep_financial_fact(&fact("2019-01-01", "2020-12-31")));
    }
}
