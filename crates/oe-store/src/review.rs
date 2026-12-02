//! The review queue (Phase 2 P6, ADR 0013 addendum 4): the questions the
//! registry's rules would not answer by themselves. An identity has no SEC
//! number and its name fits several investors, or a Form 144 / Item 408 name
//! fits several insiders of one company. Nothing here is applied: the
//! maintainer reads the evidence and writes a `link` (accept one candidate)
//! or `split` (reject one) line in `registry/corrections.tsv`; the next
//! `oe registry-build` applies it and the question disappears.
//!
//! The queue is derived (rebuilt with the registry); this module only reads.

use crate::db::{check_schema, StoreError};
use postgres::Client;
use std::collections::HashMap;

/// Items one page shows at most.
pub const MAX_PAGE: i64 = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewCandidate {
    pub investor_id: String,
    /// The identity key to write in a correction line (`cik:1234`).
    pub anchor: String,
    pub display_name: String,
    pub kind: String,
    pub filings: i64,
    pub first_on: Option<String>,
    pub last_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewEntry {
    pub item_id: i64,
    pub rule_id: String,
    pub identity_key: String,
    /// The name the question is about, as readable text.
    pub subject: String,
    /// Where it was named: a 13D/G, or Form 144 notices at a company.
    pub context: String,
    pub note: String,
    pub evidence_accession: Option<String>,
    pub evidence_url: Option<String>,
    pub candidates: Vec<ReviewCandidate>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReviewPage {
    pub total: i64,
    /// Open items per rule (all rules, whatever the filter).
    pub by_rule: Vec<(String, i64)>,
    pub items: Vec<ReviewEntry>,
    /// When the registry was last built, and how many corrections it applied.
    pub built_at: Option<String>,
    pub corrections_applied: i32,
}

/// What an identity key says about itself: (name, where it was named).
/// `f144:<company>:<name key>` and `i408:...` carry the company; the
/// `holder:` name is replaced by the caller with its display name.
pub fn describe_identity(key: &str, company_name: Option<&str>) -> (String, String) {
    let mut p = key.splitn(3, ':');
    match (p.next(), p.next(), p.next()) {
        (Some(src @ ("f144" | "i408")), Some(company), Some(name)) => {
            let at = company_name.map_or_else(|| format!("CIK {company}"), str::to_string);
            let what = if src == "f144" {
                "Form 144 notices"
            } else {
                "trading-plan disclosures (Item 408)"
            };
            (name.to_string(), format!("named in {what} at {at}"))
        }
        (Some("holder"), Some(first), rest) => {
            let name = match rest {
                Some(r) => format!("{first}:{r}"),
                None => first.to_string(),
            };
            (
                name,
                "named as a reporting person in 13D/G filings, without an SEC number".to_string(),
            )
        }
        _ => (key.to_string(), "an identity of the name index".to_string()),
    }
}

/// The open questions (by rule, then identity), `limit` at a time.
pub fn review_queue(
    client: &mut Client,
    rule: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<ReviewPage, StoreError> {
    check_schema(client)?;
    let limit = limit.clamp(1, MAX_PAGE);
    let offset = offset.max(0);
    let mut page = ReviewPage::default();
    for r in client.query(
        "SELECT rule_id, count(*) FROM review_item WHERE status = 'open' GROUP BY rule_id ORDER BY rule_id",
        &[],
    )? {
        page.by_rule.push((r.get(0), r.get(1)));
    }
    page.total = page
        .by_rule
        .iter()
        .filter(|(r, _)| rule.is_none_or(|w| w == r))
        .map(|(_, n)| n)
        .sum();
    if let Some(r) = client.query_opt(
        "SELECT built_at::text, corrections FROM registry_build ORDER BY build_id DESC LIMIT 1",
        &[],
    )? {
        page.built_at = r.get(0);
        page.corrections_applied = r.get(1);
    }

    let rows = client.query(
        "SELECT item_id, rule_id, identity_key, candidates, note, evidence_accession
         FROM review_item
         WHERE status = 'open' AND ($1::text IS NULL OR rule_id = $1)
         ORDER BY rule_id, identity_key
         LIMIT $2 OFFSET $3",
        &[&rule, &limit, &offset],
    )?;
    if rows.is_empty() {
        return Ok(page);
    }

    // Candidate investors, all in one query.
    let mut wanted: Vec<String> = Vec::new();
    for r in &rows {
        let c: String = r.get(3);
        wanted.extend(c.split(' ').filter(|s| !s.is_empty()).map(str::to_string));
    }
    let mut investors: HashMap<String, ReviewCandidate> = HashMap::new();
    for r in client.query(
        "SELECT investor_id, anchor, display_name, kind, filings, first_on::text, last_on::text
         FROM investor WHERE investor_id = ANY($1)",
        &[&wanted],
    )? {
        let id: String = r.get(0);
        investors.insert(
            id.clone(),
            ReviewCandidate {
                investor_id: id,
                anchor: r.get(1),
                display_name: r.get(2),
                kind: r.get(3),
                filings: r.get(4),
                first_on: r.get(5),
                last_on: r.get(6),
            },
        );
    }

    // The holders' display names and the companies of the notices.
    let holder_keys: Vec<String> = rows
        .iter()
        .map(|r| r.get::<_, String>(2))
        .filter(|k| k.starts_with("holder:"))
        .collect();
    let mut holder_names: HashMap<String, String> = HashMap::new();
    if !holder_keys.is_empty() {
        for r in client.query(
            "SELECT candidate_key, display_name FROM people_candidate WHERE candidate_key = ANY($1)",
            &[&holder_keys],
        )? {
            holder_names.insert(r.get(0), r.get(1));
        }
    }
    let companies: Vec<i64> = rows
        .iter()
        .filter_map(|r| company_of(&r.get::<_, String>(2)))
        .collect();
    let mut company_names: HashMap<i64, String> = HashMap::new();
    if !companies.is_empty() {
        for r in client.query(
            "SELECT DISTINCT ON (issuer_cik) issuer_cik, issuer_name FROM ownership_issuer
             WHERE issuer_cik = ANY($1) ORDER BY issuer_cik, accession DESC",
            &[&companies],
        )? {
            company_names.insert(r.get(0), r.get(1));
        }
    }

    // Filing addresses: the filing's own filer number, else the accession's.
    let accessions: Vec<String> = rows
        .iter()
        .filter_map(|r| r.get::<_, Option<String>>(5))
        .collect();
    let mut filers: HashMap<String, i64> = HashMap::new();
    if !accessions.is_empty() {
        for r in client.query(
            "SELECT accession, filer_cik FROM filing WHERE accession = ANY($1) AND filer_cik IS NOT NULL",
            &[&accessions],
        )? {
            filers.insert(r.get(0), r.get(1));
        }
    }

    for r in &rows {
        let identity: String = r.get(2);
        let company = company_of(&identity).and_then(|c| company_names.get(&c));
        let (mut subject, context) = describe_identity(&identity, company.map(String::as_str));
        if let Some(n) = holder_names.get(&identity) {
            subject = n.clone();
        }
        let accession: Option<String> = r.get(5);
        let evidence_url = accession.as_ref().map(|a| {
            let cik = filers
                .get(a)
                .copied()
                .or_else(|| a.get(..10).and_then(|p| p.parse().ok()))
                .unwrap_or(0);
            oe_edgar::filing_folder_url(cik as u64, &a.replace('-', ""))
        });
        let list: String = r.get(3);
        let mut candidates: Vec<ReviewCandidate> = list
            .split(' ')
            .filter_map(|id| investors.get(id).cloned())
            .collect();
        candidates.sort_by(|a, b| (b.filings, &a.display_name).cmp(&(a.filings, &b.display_name)));
        page.items.push(ReviewEntry {
            item_id: r.get(0),
            rule_id: r.get(1),
            identity_key: identity,
            subject,
            context,
            note: r.get(4),
            evidence_accession: accession,
            evidence_url,
            candidates,
        });
    }
    Ok(page)
}

/// The company CIK in a Form 144 / Item 408 identity key.
fn company_of(key: &str) -> Option<i64> {
    let mut p = key.splitn(3, ':');
    match (p.next(), p.next()) {
        (Some("f144" | "i408"), Some(c)) => c.parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_identity_says_the_name_and_the_company() {
        let (n, c) = describe_identity("f144:320193:COOK TIMOTHY D", Some("Apple Inc."));
        assert_eq!(n, "COOK TIMOTHY D");
        assert!(c.contains("Form 144") && c.contains("Apple Inc."));
        let (_, c) = describe_identity("i408:1:SMITH JOHN", None);
        assert!(c.contains("Item 408") && c.contains("CIK 1"));
        assert_eq!(company_of("i408:42:X Y"), Some(42));
        assert_eq!(company_of("holder:X"), None);
    }

    #[test]
    fn a_holder_identity_is_a_13dg_name_without_a_number() {
        let (n, c) = describe_identity("holder:ACME FUND", None);
        assert_eq!(n, "ACME FUND");
        assert!(c.contains("13D/G"));
    }
}
