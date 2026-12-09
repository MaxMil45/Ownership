//! `company.leadership_change@1` (events/specs/company.leadership_change.v1.md):
//! original 8-Ks listing Item 5.02 (directors and officers) for companies
//! whose insiders file Forms 3/4/5, from `issuer_filing_item`.

use crate::db::StoreError;
use postgres::Client;

/// One 8-K with Item 5.02.
#[derive(Debug, Clone, PartialEq)]
pub struct LeadershipChange {
    pub issuer_cik: i64,
    /// Latest name on the company's Forms 3/4/5.
    pub issuer_name: Option<String>,
    pub accession: String,
    /// `YYYY-MM-DD`, the SEC's filing date (US Eastern).
    pub known_on: String,
    /// The same 8-K's other items, sorted ("5.07", "9.01").
    pub other_items: Vec<String>,
}

/// Every original 8-K with Item 5.02 filed since 2015 by a company with
/// Form 3/4/5 filings, oldest first.
pub fn leadership_changes(client: &mut Client) -> Result<Vec<LeadershipChange>, StoreError> {
    let rows = client.query(
        "WITH f AS (
             SELECT DISTINCT i.issuer_cik, i.accession, i.known_on
             FROM issuer_filing_item i
             WHERE i.item = '5.02' AND i.form = '8-K' AND i.known_on >= DATE '2015-01-01'
               AND EXISTS (SELECT 1 FROM ownership_issuer w WHERE w.issuer_cik = i.issuer_cik)
         ),
         names AS (
             SELECT DISTINCT ON (w.issuer_cik) w.issuer_cik, w.issuer_name
             FROM ownership_issuer w
             WHERE w.issuer_cik IN (SELECT issuer_cik FROM f) AND w.issuer_name <> ''
             ORDER BY w.issuer_cik, w.accession DESC
         )
         SELECT f.issuer_cik, n.issuer_name, f.accession, f.known_on::text,
                COALESCE(array_agg(o.item ORDER BY o.item)
                         FILTER (WHERE o.item NOT IN ('5.02', '')), '{}') AS other
         FROM f
         LEFT JOIN names n ON n.issuer_cik = f.issuer_cik
         LEFT JOIN issuer_filing_item o
                ON o.accession = f.accession AND o.issuer_cik = f.issuer_cik
         GROUP BY f.issuer_cik, n.issuer_name, f.accession, f.known_on
         ORDER BY f.known_on, f.issuer_cik, f.accession",
        &[],
    )?;
    Ok(rows
        .iter()
        .map(|r| LeadershipChange {
            issuer_cik: r.get(0),
            issuer_name: r.get(1),
            accession: r.get(2),
            known_on: r.get(3),
            other_items: r.get(4),
        })
        .collect())
}

/// What an 8-K item is about, in a few words; `None` for items without a
/// short name here.
pub fn item_words(item: &str) -> Option<&'static str> {
    Some(match item {
        "1.01" => "material agreement",
        "1.02" => "agreement ended",
        "1.03" => "bankruptcy",
        "2.01" => "acquisition or sale of assets",
        "2.02" => "results",
        "2.03" => "new debt",
        "2.05" => "exit or restructuring costs",
        "2.06" => "impairment",
        "3.01" => "listing notice",
        "3.03" => "shareholder rights changed",
        "4.01" => "auditor change",
        "4.02" => "past financials not to be relied on",
        "5.01" => "change in control",
        "5.03" => "charter or bylaws",
        "5.05" => "code of ethics",
        "5.07" => "shareholder vote",
        "5.08" => "director nomination dates",
        "7.01" => "Reg FD disclosure",
        "8.01" => "other events",
        "9.01" => "exhibits",
        _ => return None,
    })
}
