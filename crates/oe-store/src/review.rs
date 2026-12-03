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
    /// Short summary of the candidate's Form 3/4/5 roles and companies, when known.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewDecision {
    pub seq: i32,
    pub action: String,
    pub identity_a: String,
    pub name_a: String,
    pub identity_b: String,
    pub name_b: String,
    pub proof: String,
    pub proof_url: Option<String>,
    pub reviewer: String,
    pub decided_on: String,
    pub note: String,
    pub applied: bool,
    pub outcome: String,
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
    /// Reviewed decisions loaded from `registry/corrections.tsv`, newest first (up to 200).
    pub history: Vec<ReviewDecision>,
    /// Total decisions recorded in `registry_correction` (may exceed `history.len()`).
    pub history_total: i64,
    /// When the registry was last built, and how many corrections it applied.
    pub built_at: Option<String>,
    pub corrections_applied: i32,
}

/// What an identity key says about itself: (name, where it was named).
/// `f144:<company>:<name key>` and `i408:...` carry the company; the
/// `holder:` and `bioguide:` names are replaced by the caller with their
/// display names.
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
        (Some("bioguide"), Some(id), None) => {
            (id.to_string(), "member of Congress (House)".to_string())
        }
        _ => (key.to_string(), "an identity of the name index".to_string()),
    }
}

/// Formats a proof string into a clickable URL when it is already an HTTPS URL
/// or an SEC accession number.
fn proof_url_for(proof: &str, filers: &HashMap<String, i64>) -> Option<String> {
    if proof.starts_with("https://") {
        return Some(proof.to_string());
    }
    let cik = filers
        .get(proof)
        .copied()
        .or_else(|| proof.get(..10).and_then(|p| p.parse().ok()))?;
    Some(oe_edgar::filing_folder_url(
        cik as u64,
        &proof.replace('-', ""),
    ))
}

/// Short summary of up to two companies where each CIK filed Forms 3/4/5.
fn candidate_role_details(
    client: &mut Client,
    ciks: &[i64],
) -> Result<HashMap<i64, String>, StoreError> {
    if ciks.is_empty() {
        return Ok(HashMap::new());
    }
    let mut by_owner: HashMap<i64, Vec<String>> = HashMap::new();
    for r in client.query(
        "SELECT owner_cik, issuer_name, ticker, director, officer, ten_pct, title
         FROM (
             SELECT r.owner_cik,
                    (array_agg(i.issuer_name ORDER BY f.accepted_at DESC, r.accession DESC))[1] AS issuer_name,
                    (array_agg(i.ticker ORDER BY f.accepted_at DESC, r.accession DESC) FILTER (WHERE i.ticker IS NOT NULL AND i.ticker <> ''))[1] AS ticker,
                    bool_or(r.is_director) AS director,
                    bool_or(r.is_officer) AS officer,
                    bool_or(r.is_ten_percent_owner) AS ten_pct,
                    (array_agg(r.officer_title ORDER BY f.accepted_at DESC, r.accession DESC) FILTER (WHERE r.officer_title IS NOT NULL AND r.officer_title <> ''))[1] AS title,
                    count(*) AS n,
                    row_number() OVER (PARTITION BY r.owner_cik ORDER BY count(*) DESC, i.issuer_cik) AS rn
             FROM filing_owner_role r
             JOIN ownership_issuer i USING (accession)
             JOIN filing f USING (accession)
             WHERE r.owner_cik = ANY($1)
             GROUP BY r.owner_cik, i.issuer_cik
         ) sub
         WHERE rn <= 2
         ORDER BY owner_cik, rn",
        &[&ciks],
    )? {
        let owner: i64 = r.get(0);
        let issuer: String = r.get(1);
        let ticker: Option<String> = r.get(2);
        let director: bool = r.get(3);
        let officer: bool = r.get(4);
        let ten_pct: bool = r.get(5);
        let title: Option<String> = r.get(6);
        let mut roles: Vec<String> = Vec::new();
        if director {
            roles.push("director".into());
        }
        if officer {
            if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
                roles.push(t.trim().to_string());
            } else {
                roles.push("officer".into());
            }
        }
        if ten_pct {
            roles.push("10% owner".into());
        }
        let role = if roles.is_empty() {
            "insider".to_string()
        } else {
            roles.join(", ")
        };
        let co = match ticker {
            Some(t) => format!("{issuer} ({t})"),
            None => issuer,
        };
        by_owner.entry(owner).or_default().push(format!("{role} at {co}"));
    }
    Ok(by_owner
        .into_iter()
        .map(|(k, v)| (k, v.join("; ")))
        .collect())
}

/// Recent decisions from `registry_correction`, newest first.
fn load_history(client: &mut Client) -> Result<Vec<ReviewDecision>, StoreError> {
    let rows = client.query(
        "SELECT seq, action, identity_a, identity_b, proof, reviewer, decided_on::text, note, applied, outcome
         FROM registry_correction
         ORDER BY decided_on DESC, seq DESC
         LIMIT 200",
        &[],
    )?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut cand_keys: Vec<String> = Vec::new();
    let mut companies: Vec<i64> = Vec::new();
    let mut accs: Vec<String> = Vec::new();
    for r in &rows {
        for idx in [2, 3] {
            let k: String = r.get(idx);
            if let Some(c) = company_of(&k) {
                companies.push(c);
            } else {
                cand_keys.push(k);
            }
        }
        let proof: String = r.get(4);
        if !proof.starts_with("https://") {
            accs.push(proof);
        }
    }
    let mut names: HashMap<String, String> = HashMap::new();
    if !cand_keys.is_empty() {
        for r in client.query(
            "SELECT candidate_key, display_name FROM people_candidate WHERE candidate_key = ANY($1)",
            &[&cand_keys],
        )? {
            names.insert(r.get(0), r.get(1));
        }
        // Also check investor anchors (e.g. f13_named_manager not in people_candidate).
        for r in client.query(
            "SELECT anchor, display_name FROM investor WHERE anchor = ANY($1)",
            &[&cand_keys],
        )? {
            names.entry(r.get(0)).or_insert_with(|| r.get(1));
        }
    }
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
    let mut filers: HashMap<String, i64> = HashMap::new();
    if !accs.is_empty() {
        for r in client.query(
            "SELECT accession, filer_cik FROM filing WHERE accession = ANY($1) AND filer_cik IS NOT NULL",
            &[&accs],
        )? {
            filers.insert(r.get(0), r.get(1));
        }
    }
    let label = |k: &str| -> String {
        if let Some(n) = names.get(k) {
            return n.clone();
        }
        let co = company_of(k).and_then(|c| company_names.get(&c));
        let (subj, ctx) = describe_identity(k, co.map(String::as_str));
        if company_of(k).is_some() {
            format!("{subj} ({ctx})")
        } else {
            subj
        }
    };
    Ok(rows
        .iter()
        .map(|r| {
            let identity_a: String = r.get(2);
            let identity_b: String = r.get(3);
            let proof: String = r.get(4);
            ReviewDecision {
                seq: r.get(0),
                action: r.get(1),
                name_a: label(&identity_a),
                identity_a,
                name_b: label(&identity_b),
                identity_b,
                proof_url: proof_url_for(&proof, &filers),
                proof,
                reviewer: r.get(5),
                decided_on: r.get(6),
                note: r.get(7),
                applied: r.get(8),
                outcome: r.get(9),
            }
        })
        .collect())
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
    page.history_total = client
        .query_one("SELECT count(*) FROM registry_correction", &[])?
        .get(0);
    page.history = load_history(client)?;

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
    let mut cand_ciks: Vec<i64> = Vec::new();
    for r in client.query(
        "SELECT investor_id, anchor, display_name, kind, filings, first_on::text, last_on::text
         FROM investor WHERE investor_id = ANY($1)",
        &[&wanted],
    )? {
        let id: String = r.get(0);
        let anchor: String = r.get(1);
        if let Some(cik) = anchor.strip_prefix("cik:").and_then(|n| n.parse().ok()) {
            cand_ciks.push(cik);
        }
        investors.insert(
            id.clone(),
            ReviewCandidate {
                investor_id: id,
                anchor,
                display_name: r.get(2),
                kind: r.get(3),
                filings: r.get(4),
                first_on: r.get(5),
                last_on: r.get(6),
                detail: None,
            },
        );
    }
    let details = candidate_role_details(client, &cand_ciks)?;
    for cand in investors.values_mut() {
        if let Some(cik) = cand
            .anchor
            .strip_prefix("cik:")
            .and_then(|n| n.parse::<i64>().ok())
        {
            cand.detail = details.get(&cik).cloned();
        }
    }

    // The holders' and officials' display names and the companies of the notices.
    let named_keys: Vec<String> = rows
        .iter()
        .map(|r| r.get::<_, String>(2))
        .filter(|k| k.starts_with("holder:") || k.starts_with("bioguide:"))
        .collect();
    let mut named: HashMap<String, (String, Option<String>, Option<String>)> = HashMap::new();
    if !named_keys.is_empty() {
        for r in client.query(
            "SELECT candidate_key, display_name, first_on::text, last_on::text
             FROM people_candidate WHERE candidate_key = ANY($1)",
            &[&named_keys],
        )? {
            named.insert(r.get(0), (r.get(1), r.get(2), r.get(3)));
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
        let (mut subject, mut context) = describe_identity(&identity, company.map(String::as_str));
        if let Some((n, first, last)) = named.get(&identity) {
            subject = n.clone();
            if identity.starts_with("bioguide:") {
                if let (Some(f), Some(l)) = (first.as_deref(), last.as_deref()) {
                    if f.len() >= 4 && l.len() >= 4 {
                        context = format!("member of Congress ({}–{})", &f[..4], &l[..4]);
                    }
                }
            }
        }
        let accession: Option<String> = r.get(5);
        let evidence_url = accession.as_ref().and_then(|a| proof_url_for(a, &filers));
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

    #[test]
    fn a_bioguide_identity_is_a_member_of_congress() {
        let (n, c) = describe_identity("bioguide:P000197", None);
        assert_eq!(n, "P000197");
        assert!(c.contains("Congress"));
    }
}
