//! One holder view per company (roadmap Phase 3): who holds a company, from
//! every source that says so, in one list. A holder line gathers, for one
//! investor, the latest of each kind of filing:
//!
//! * **13F** (a manager's quarterly report): shares and percent of the company
//!   at the last quarter end;
//! * **13D / 13G** (a stake over 5%): shares and percent of the class, the
//!   latest filing of each reporting person (an amendment replaces the one
//!   before it; a latest filing under 5% is an exit and is counted, not listed);
//! * **Form 3/4/5** (insiders, including 10% owners): shares owned after the
//!   latest reported open-market-or-other trade.
//!
//! Lines are joined only on evidence: the same SEC number, or, for a filing
//! that gives no number (every 13G), the same name when exactly one investor
//! in the list has it. Fund families (BlackRock's several 13F filers) are not
//! joined: that waits for the investor registry (Phase 2, relationships).

use crate::db::{check_schema, StoreError};
use crate::f13::{company_holders, Outstanding};
use oe_core::text::{identity_tokens, name_tokens};
use postgres::Client;
use std::collections::HashMap;

/// A 13F manager's report, a 13D/G filing or a Form 3/4/5 holding.
#[derive(Debug, Clone, PartialEq)]
pub struct HolderSource {
    /// `13f`, `13d`, `13g` or `form4`.
    pub kind: String,
    /// The date the number is as of: a quarter end (13F), the event date or
    /// filing date (13D/G), the last trade date (Form 4).
    pub as_of: String,
    pub filed_on: String,
    pub shares: Option<f64>,
    /// Percent of the company (13F: of shares outstanding) or of the class (13D/G).
    pub percent: Option<f64>,
    /// Short facts: "13G/A", "10% owner, director", "direct", ...
    pub detail: String,
    pub receipt: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HolderLine {
    pub name: String,
    /// SEC numbers of the filers joined in this line.
    pub ciks: Vec<i64>,
    /// How the sources were joined: `cik`, `name` or `alone`.
    pub linked_by: String,
    /// The roles at this company from Forms 3/4/5, as filed.
    pub roles: Option<String>,
    /// The largest share count among the sources: what the lines are ranked by.
    pub shares: f64,
    /// Newest first.
    pub sources: Vec<HolderSource>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HolderView {
    pub issuer_cik: i64,
    pub period: Option<String>,
    pub outstanding: Option<Outstanding>,
    pub rows: Vec<HolderLine>,
    /// Lines in all, before the limit.
    pub total_lines: usize,
    /// 13F managers (all), 13D/G holders listed, 13D/G holders who exited,
    /// Form 3/4/5 owners listed.
    pub managers_13f: i64,
    pub stakes_listed: usize,
    pub stakes_exited: usize,
    pub insiders_listed: usize,
}

/// One filer's row from one source, before joining.
#[derive(Debug, Clone, PartialEq)]
pub struct RawHolder {
    pub cik: Option<i64>,
    pub name: String,
    pub roles: Option<String>,
    pub source: HolderSource,
}

fn name_key(name: &str) -> String {
    let mut t = identity_tokens(name);
    t.sort();
    t.join(" ")
}

/// The name without its legal form ("Vanguard Capital Management LLC" and
/// "Vanguard Capital Management" share it); empty when under two words.
fn loose_key(name: &str) -> String {
    let mut t = name_tokens(name);
    if t.len() < 2 {
        return String::new();
    }
    t.sort();
    t.join(" ")
}

/// Joins raw rows into lines: same SEC number first, then a CIK-less row
/// joins the single line whose name matches exactly, else (when the row's
/// own name has no legal form, as 13Gs often write it) the single line whose
/// name matches once legal forms are left out. Lines are ranked by
/// their largest share count; sources inside a line, newest first.
pub fn join_holders(raw: Vec<RawHolder>) -> Vec<HolderLine> {
    let mut lines: Vec<HolderLine> = Vec::new();
    let mut by_cik: HashMap<i64, usize> = HashMap::new();
    let mut pending: Vec<RawHolder> = Vec::new();
    for r in raw {
        match r.cik {
            Some(c) => {
                let at = *by_cik.entry(c).or_insert_with(|| {
                    lines.push(HolderLine {
                        name: r.name.clone(),
                        ciks: vec![c],
                        linked_by: "cik".into(),
                        roles: None,
                        shares: 0.0,
                        sources: Vec::new(),
                    });
                    lines.len() - 1
                });
                add(&mut lines[at], r);
            }
            None => pending.push(r),
        }
    }
    // Names of the lines so far; a key shared by two lines is never used.
    let mut by_name: HashMap<String, Option<usize>> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        by_name
            .entry(name_key(&l.name))
            .and_modify(|v| *v = None)
            .or_insert(Some(i));
    }
    let mut by_loose: HashMap<String, Option<usize>> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        let k = loose_key(&l.name);
        if !k.is_empty() {
            by_loose
                .entry(k)
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
    }
    let mut nameless: HashMap<String, usize> = HashMap::new();
    for r in pending {
        let key = name_key(&r.name);
        if key.is_empty() {
            continue;
        }
        let loose = loose_key(&r.name);
        // Only a name with no legal form of its own may match loosely: "X LP"
        // never joins "X LLC".
        let without_form = !loose.is_empty() && loose == key;
        let found = by_name.get(&key).copied().flatten().or_else(|| {
            if without_form {
                by_loose.get(&loose).copied().flatten()
            } else {
                None
            }
        });
        let at = match found {
            Some(i) => {
                if lines[i].linked_by == "cik" {
                    lines[i].linked_by = "cik+name".into();
                }
                i
            }
            None => *nameless.entry(key).or_insert_with(|| {
                lines.push(HolderLine {
                    name: r.name.clone(),
                    ciks: Vec::new(),
                    linked_by: "alone".into(),
                    roles: None,
                    shares: 0.0,
                    sources: Vec::new(),
                });
                lines.len() - 1
            }),
        };
        add(&mut lines[at], r);
    }
    for l in &mut lines {
        l.sources
            .sort_by(|a, b| b.as_of.cmp(&a.as_of).then_with(|| a.kind.cmp(&b.kind)));
    }
    lines.sort_by(|a, b| {
        b.shares
            .partial_cmp(&a.shares)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.cmp(&b.name))
    });
    lines
}

fn add(line: &mut HolderLine, r: RawHolder) {
    if let Some(s) = r.source.shares {
        if s > line.shares {
            line.shares = s;
        }
    }
    if line.roles.is_none() {
        line.roles = r.roles;
    }
    line.sources.push(r.source);
}

fn receipt(filer_cik: i64, accession: &str) -> String {
    oe_edgar::filing_folder_url(filer_cik as u64, &accession.replace('-', ""))
}

/// Who holds a company: the latest 13F quarter, the 13D/G stakes and the
/// insiders' holdings, in one list of at most `limit` lines.
pub fn holder_view(
    client: &mut Client,
    issuer_cik: i64,
    limit: usize,
) -> Result<Option<HolderView>, StoreError> {
    check_schema(client)?;
    let mut raw: Vec<RawHolder> = Vec::new();

    // 13F: the managers of the latest quarter most managers reported.
    let f13 = company_holders(client, issuer_cik, None, 100)?;
    let (period, outstanding, managers_13f) = match &f13 {
        Some(h) => (Some(h.period.clone()), h.outstanding.clone(), h.holders),
        None => (None, None, 0),
    };
    if let Some(h) = &f13 {
        let out = h.outstanding.as_ref().map(|o| o.shares);
        for r in &h.rows {
            raw.push(RawHolder {
                cik: Some(r.filer_cik),
                name: r.name.clone(),
                roles: None,
                source: HolderSource {
                    kind: "13f".into(),
                    as_of: h.period.clone(),
                    filed_on: r.filed_on.clone(),
                    shares: Some(r.shares),
                    percent: out.filter(|o| *o > 0.0).map(|o| r.shares / o * 100.0),
                    detail: "13F report".into(),
                    receipt: receipt(r.filer_cik, &r.accession),
                },
            });
        }
    }

    // 13D/G: the latest filing of each reporting person.
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let (mut stakes_listed, mut stakes_exited) = (0usize, 0usize);
    for row in client.query(
        "SELECT p.name, p.cik, p.aggregate_shares::float8, p.percent_of_class::float8, p.person_type,
                s.submission_type, s.schedule::text, s.event_date::text,
                f.accession, f.filer_cik,
                (f.accepted_at AT TIME ZONE 'America/New_York')::date::text
         FROM schedule13_filing s
         JOIN schedule13_person p USING (accession)
         JOIN filing f USING (accession)
         WHERE s.issuer_cik = $1
         ORDER BY f.accepted_at DESC, p.position",
        &[&issuer_cik],
    )? {
        let name: String = row.get(0);
        let cik: Option<i64> = row.get(1);
        let person_type: Option<String> = row.get(4);
        // An individual inside a group filing is not listed on their own
        // (the same rule as the name index).
        if cik.is_none() && person_type.as_deref().is_some_and(|t| t == "IN") {
            continue;
        }
        let key = match cik {
            Some(c) => format!("c{c}"),
            None => format!("n{}", name_key(&name)),
        };
        if !seen.insert(key) {
            continue;
        }
        let percent: Option<f64> = row.get(3);
        if percent.is_some_and(|p| p < 5.0) {
            stakes_exited += 1;
            continue;
        }
        stakes_listed += 1;
        let submission: String = row.get(5);
        let schedule: String = row.get(6);
        let event: Option<String> = row.get(7);
        let filed: String = row.get(10);
        let accession: String = row.get(8);
        let filer: i64 = row.get(9);
        raw.push(RawHolder {
            cik,
            name,
            roles: None,
            source: HolderSource {
                kind: if schedule == "D" { "13d".into() } else { "13g".into() },
                as_of: event.unwrap_or_else(|| filed.clone()),
                filed_on: filed,
                shares: row.get(2),
                percent,
                detail: submission,
                receipt: receipt(filer, &accession),
            },
        });
    }

    // Forms 3/4/5: roles, then the latest shares owned after a trade.
    let mut roles: HashMap<i64, (String, String)> = HashMap::new();
    for row in client.query(
        "SELECT DISTINCT ON (r.owner_cik) r.owner_cik, r.owner_name, r.is_director, r.is_officer,
                r.is_ten_percent_owner, r.officer_title
         FROM filing_owner_role r
         JOIN ownership_issuer i USING (accession)
         JOIN filing f USING (accession)
         WHERE i.issuer_cik = $1
         ORDER BY r.owner_cik, f.accepted_at DESC",
        &[&issuer_cik],
    )? {
        let mut parts: Vec<String> = Vec::new();
        if row.get::<_, bool>(4) {
            parts.push("10% owner".into());
        }
        if row.get::<_, bool>(3) {
            parts.push(
                row.get::<_, Option<String>>(5)
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| "officer".into()),
            );
        }
        if row.get::<_, bool>(2) {
            parts.push("director".into());
        }
        roles.insert(row.get(0), (row.get(1), parts.join(", ")));
    }
    let mut insiders_listed = 0usize;
    for row in client.query(
        "SELECT owner_cik, direct_indirect, shares_after, transaction_date, accession, filer_cik, filed_on
         FROM (
             SELECT DISTINCT ON (t.owner_cik, t.direct_indirect)
                    t.owner_cik, t.direct_indirect::text AS direct_indirect,
                    t.shares_after::float8 AS shares_after,
                    t.transaction_date::text AS transaction_date,
                    f.accession, f.filer_cik,
                    (f.accepted_at AT TIME ZONE 'America/New_York')::date::text AS filed_on
             FROM insider_transaction t
             JOIN filing f ON f.accession = t.accession
             WHERE t.issuer_cik = $1 AND NOT t.is_derivative
               AND t.shares_after IS NOT NULL
               AND t.transaction_date >= (now() - interval '3 years')::date
               AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
               AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
             ORDER BY t.owner_cik, t.direct_indirect,
                      t.transaction_date DESC, f.accepted_at DESC, t.accession DESC, t.row_in_filing DESC
         ) latest
         WHERE shares_after > 0",
        &[&issuer_cik],
    )? {
        let owner: i64 = row.get(0);
        let (name, role) = roles.get(&owner).cloned().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        insiders_listed += 1;
        let how: Option<String> = row.get(1);
        let accession: String = row.get(4);
        raw.push(RawHolder {
            cik: Some(owner),
            name,
            roles: (!role.is_empty()).then_some(role),
            source: HolderSource {
                kind: "form4".into(),
                as_of: row.get(3),
                filed_on: row.get(6),
                shares: row.get(2),
                percent: None,
                detail: match how.as_deref() {
                    Some("I") => "owned indirectly".into(),
                    _ => "owned directly".into(),
                },
                receipt: receipt(row.get(5), &accession),
            },
        });
    }

    if raw.is_empty() {
        return Ok(None);
    }
    let mut lines = join_holders(raw);
    let total_lines = lines.len();
    lines.truncate(limit);
    Ok(Some(HolderView {
        issuer_cik,
        period,
        outstanding,
        rows: lines,
        total_lines,
        managers_13f,
        stakes_listed,
        stakes_exited,
        insiders_listed,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(kind: &str, cik: Option<i64>, name: &str, shares: f64, as_of: &str) -> RawHolder {
        RawHolder {
            cik,
            name: name.into(),
            roles: None,
            source: HolderSource {
                kind: kind.into(),
                as_of: as_of.into(),
                filed_on: as_of.into(),
                shares: Some(shares),
                percent: None,
                detail: String::new(),
                receipt: String::new(),
            },
        }
    }

    #[test]
    fn the_same_number_joins_and_a_unique_name_joins_a_13g() {
        let lines = join_holders(vec![
            raw("13f", Some(1), "BlackRock, Inc.", 1000.0, "2026-06-30"),
            raw("13g", None, "BLACKROCK INC", 1200.0, "2026-02-01"),
            raw("13f", Some(2), "Vanguard Group Inc", 900.0, "2026-06-30"),
            raw("13g", None, "Someone Else Fund LP", 300.0, "2025-12-31"),
            raw("13d", Some(1), "BlackRock, Inc.", 800.0, "2024-01-01"),
        ]);
        assert_eq!(lines.len(), 3);
        let b = &lines[0];
        assert_eq!((b.name.as_str(), b.shares), ("BlackRock, Inc.", 1200.0));
        assert_eq!(b.linked_by, "cik+name");
        let kinds: Vec<&str> = b.sources.iter().map(|s| s.kind.as_str()).collect();
        assert_eq!(kinds, ["13f", "13g", "13d"], "newest first");
        assert_eq!(lines[1].name, "Vanguard Group Inc");
        assert_eq!(
            (lines[2].linked_by.as_str(), lines[2].ciks.len()),
            ("alone", 0)
        );
    }

    #[test]
    fn a_name_two_investors_share_is_never_used() {
        let lines = join_holders(vec![
            raw("13f", Some(1), "Acme Capital LP", 10.0, "2026-06-30"),
            raw("form4", Some(2), "ACME CAPITAL L.P.", 20.0, "2026-05-01"),
            raw("13g", None, "Acme Capital, LP", 30.0, "2026-01-01"),
            raw("13g", None, "Acme Capital II, LP", 40.0, "2026-01-01"),
        ]);
        assert_eq!(
            lines.len(),
            4,
            "the 13G stays alone: two investors have its name; Fund II is another holder"
        );
        assert_eq!(lines.iter().filter(|l| l.linked_by == "alone").count(), 2);
    }

    #[test]
    fn a_13g_name_without_its_legal_form_joins_the_one_line_that_has_it() {
        let lines = join_holders(vec![
            raw(
                "13f",
                Some(2100119),
                "VANGUARD CAPITAL MANAGEMENT LLC",
                1540.0,
                "2026-06-30",
            ),
            raw(
                "13f",
                Some(2100121),
                "VANGUARD PORTFOLIO MANAGEMENT LLC",
                500.0,
                "2026-06-30",
            ),
            raw(
                "13g",
                None,
                "Vanguard Capital Management",
                1777.0,
                "2026-03-31",
            ),
        ]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].ciks, [2100119]);
        assert_eq!(lines[0].linked_by, "cik+name");
        assert_eq!(lines[0].sources.len(), 2);
        assert_eq!(lines[0].shares, 1777.0);
    }

    #[test]
    fn a_loose_name_never_joins_another_legal_form_or_two_lines() {
        let lines = join_holders(vec![
            raw("13f", Some(1), "Acme Capital LLC", 10.0, "2026-06-30"),
            raw("13g", None, "Acme Capital LP", 20.0, "2026-01-01"),
            raw("13f", Some(3), "Birch Partners LLC", 10.0, "2026-06-30"),
            raw("13f", Some(4), "Birch Partners Inc", 10.0, "2026-06-30"),
            raw("13g", None, "Birch Partners", 30.0, "2026-01-01"),
            raw("13f", Some(5), "Cedar LLC", 10.0, "2026-06-30"),
            raw("13g", None, "Cedar", 30.0, "2026-01-01"),
        ]);
        assert_eq!(
            lines.iter().filter(|l| l.linked_by == "alone").count(),
            3,
            "LP is not LLC; two Birch lines; one word is too little"
        );
    }

    #[test]
    fn roles_come_with_the_insider() {
        let mut r = raw("form4", Some(5), "DOE JANE", 50.0, "2026-03-03");
        r.roles = Some("CEO, director".into());
        let lines = join_holders(vec![raw("13f", Some(5), "Doe Jane", 10.0, "2026-06-30"), r]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].roles.as_deref(), Some("CEO, director"));
        assert_eq!(lines[0].shares, 50.0);
    }
}
