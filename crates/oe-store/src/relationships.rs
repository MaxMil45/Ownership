//! Relationships between investors (Phase 2 P5, migration
//! `0019_relationships`): what a filing states about two investors that are
//! not one. Rules in this version:
//!
//! * `registry.joint_filer@1`: the reporting owners of one Form 3/4/5 (a
//!   person and their fund, a fund and its adviser). Filings with more than
//!   [`MAX_JOINT_OWNERS`] owners are left out.
//! * `registry.group_member@1`: persons of one Schedule 13D/G that tick "member
//!   of a group" (box a). Box b says the opposite and is never read as a group.
//! * `registry.co_reporter@1`: persons that file one Schedule 13D/G together,
//!   group or not (a parent and its subsidiaries). More than
//!   [`MAX_GROUP_PERSONS`] persons: left out.
//!
//! None of these says one investor is another, or who controls whom.

use crate::db::{check_schema, StoreError};
use crate::registry::name_key;
use crate::rows::copy_field;
use postgres::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;

pub const MAX_JOINT_OWNERS: usize = 12;
pub const MAX_GROUP_PERSONS: usize = 30;

/// One filing that names several investors together.
#[derive(Debug, Clone, PartialEq)]
pub struct Together {
    pub accession: String,
    pub on: Option<String>,
    pub kind: &'static str,
    pub rule_id: &'static str,
    /// Investor ids.
    pub members: Vec<String>,
    /// The member whose 13F reports contain the others' holdings, if the
    /// filing says so.
    pub parent: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Relationship {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
    pub rule_id: &'static str,
    pub evidence_accession: String,
    pub filings: i32,
    pub first_on: Option<String>,
    pub last_on: Option<String>,
    pub parent: Option<String>,
}

/// Every pair of different investors named together, with the number of
/// filings, the dates and the latest filing as proof.
pub fn pair_up(filings: &[Together], max_members: usize) -> Vec<Relationship> {
    type Key = (String, String, &'static str, &'static str);
    let mut m: BTreeMap<Key, Relationship> = BTreeMap::new();
    for f in filings {
        let set: BTreeSet<&String> = f.members.iter().collect();
        if set.len() < 2 || set.len() > max_members {
            continue;
        }
        let list: Vec<&&String> = set.iter().collect();
        for (i, a) in list.iter().enumerate() {
            for b in &list[i + 1..] {
                let key = ((**a).clone(), (**b).clone(), f.kind, f.rule_id);
                let e = m.entry(key).or_insert_with(|| Relationship {
                    from: (**a).clone(),
                    to: (**b).clone(),
                    kind: f.kind,
                    rule_id: f.rule_id,
                    evidence_accession: f.accession.clone(),
                    filings: 0,
                    first_on: f.on.clone(),
                    last_on: f.on.clone(),
                    parent: f.parent.clone().filter(|p| p == **a || p == **b),
                });
                e.filings += 1;
                if f.on > e.last_on || (f.on == e.last_on && f.accession > e.evidence_accession) {
                    e.last_on = f.on.clone();
                    e.evidence_accession = f.accession.clone();
                }
                if f.on < e.first_on {
                    e.first_on = f.on.clone();
                }
            }
        }
    }
    m.into_values().collect()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RelationshipReport {
    pub relationships: usize,
    pub joint_filer: usize,
    pub group_member: usize,
    pub co_reporter: usize,
    /// 13F fund families (included managers and notices).
    pub reports_for: usize,
    /// Other managers of 13F filings that no identity matched (no number, or
    /// a number the name index does not know).
    pub unresolved_managers: usize,
    /// Filings left out for having too many names.
    pub too_large: usize,
    /// 13D/G persons that no identity matched (individuals without a number).
    pub unresolved_persons: usize,
}

fn opt(v: &Option<String>) -> String {
    v.as_deref().map_or_else(|| "\\N".to_string(), copy_field)
}

/// Rebuilds the relationships from the filings and the registry's identities
/// (run after `build_registry`).
pub fn build_relationships(client: &mut Client) -> Result<RelationshipReport, StoreError> {
    check_schema(client)?;
    let mut identity: HashMap<String, String> = HashMap::new();
    for r in client.query("SELECT identity_key, investor_id FROM identity", &[])? {
        identity.insert(r.get(0), r.get(1));
    }
    let mut report = RelationshipReport::default();
    let mut together: Vec<Together> = Vec::new();

    // Form 3/4/5 co-owners.
    let mut current: Option<(String, Option<String>, Vec<String>)> = None;
    let flush = |c: Option<(String, Option<String>, Vec<String>)>,
                 out: &mut Vec<Together>,
                 too: &mut usize| {
        if let Some((accession, on, members)) = c {
            if members.len() > MAX_JOINT_OWNERS {
                *too += 1;
                return;
            }
            out.push(Together {
                accession,
                on,
                kind: "joint_filer",
                rule_id: "registry.joint_filer@1",
                members,
                parent: None,
            });
        }
    };
    for r in client.query(
        "SELECT o.accession, o.owner_cik, (f.accepted_at AT TIME ZONE 'America/New_York')::date::text
         FROM filing_owner o JOIN filing f USING (accession)
         WHERE o.accession IN (SELECT accession FROM filing_owner GROUP BY accession HAVING count(*) > 1)
         ORDER BY o.accession, o.position",
        &[],
    )? {
        let accession: String = r.get(0);
        let cik: i64 = r.get(1);
        let on: Option<String> = r.get(2);
        if current.as_ref().is_some_and(|c| c.0 != accession) {
            flush(current.take(), &mut together, &mut report.too_large);
        }
        let entry = current.get_or_insert_with(|| (accession, on, Vec::new()));
        if let Some(inv) = identity.get(&format!("cik:{cik}")) {
            entry.2.push(inv.clone());
        }
    }
    flush(current.take(), &mut together, &mut report.too_large);

    // Schedule 13D/G persons.
    struct P {
        accession: String,
        on: Option<String>,
        group: bool,
        investor: Option<String>,
    }
    let mut persons: Vec<P> = Vec::new();
    for r in client.query(
        "SELECT p.accession, p.cik, p.name, p.member_of_group, (f.accepted_at AT TIME ZONE 'America/New_York')::date::text
         FROM schedule13_person p JOIN filing f USING (accession)
         WHERE p.accession IN (SELECT accession FROM schedule13_person GROUP BY accession HAVING count(*) > 1)
         ORDER BY p.accession, p.position",
        &[],
    )? {
        let cik: Option<i64> = r.get(1);
        let name: String = r.get(2);
        let key = match cik {
            Some(c) => format!("cik:{c}"),
            None => format!("holder:{}", name_key(&name)),
        };
        let investor = identity.get(&key).cloned();
        if investor.is_none() {
            report.unresolved_persons += 1;
        }
        persons.push(P {
            accession: r.get(0),
            on: r.get(4),
            group: r.get::<_, Option<String>>(3).as_deref() == Some("a"),
            investor,
        });
    }
    let mut i = 0;
    while i < persons.len() {
        let mut j = i;
        while j < persons.len() && persons[j].accession == persons[i].accession {
            j += 1;
        }
        let slice = &persons[i..j];
        if slice.len() > MAX_GROUP_PERSONS {
            report.too_large += 1;
        } else {
            let all: Vec<String> = slice.iter().filter_map(|p| p.investor.clone()).collect();
            let grouped: Vec<String> = slice
                .iter()
                .filter(|p| p.group)
                .filter_map(|p| p.investor.clone())
                .collect();
            together.push(Together {
                accession: slice[0].accession.clone(),
                on: slice[0].on.clone(),
                kind: "co_reporter",
                rule_id: "registry.co_reporter@1",
                members: all,
                parent: None,
            });
            together.push(Together {
                accession: slice[0].accession.clone(),
                on: slice[0].on.clone(),
                kind: "group_member",
                rule_id: "registry.group_member@1",
                members: grouped,
                parent: None,
            });
        }
        i = j;
    }

    // 13F fund families: who reports whose holdings.
    for row in client.query(
        "SELECT m.accession, f.filer_cik, m.other_cik, m.kind, f.filed_on::text
         FROM f13_other_manager m JOIN f13_filing f USING (accession)
         ORDER BY f.filed_on, m.accession, m.kind, m.sequence",
        &[],
    )? {
        let filer: i64 = row.get(1);
        let other: Option<i64> = row.get(2);
        let kind: String = row.get(3);
        let Some(other) = other else {
            report.unresolved_managers += 1;
            continue;
        };
        let (Some(a), Some(b)) = (
            identity.get(&format!("cik:{filer}")),
            identity.get(&format!("cik:{other}")),
        ) else {
            report.unresolved_managers += 1;
            continue;
        };
        if a == b {
            continue;
        }
        // The parent's reports contain the other's holdings.
        let (parent, rule_id) = if kind == "included" {
            (a.clone(), "registry.f13_included_manager@1")
        } else {
            (b.clone(), "registry.f13_notice@1")
        };
        together.push(Together {
            accession: row.get(0),
            on: row.get(4),
            kind: "reports_for",
            rule_id,
            members: vec![a.clone(), b.clone()],
            parent: Some(parent),
        });
    }

    let rels = pair_up(&together, MAX_GROUP_PERSONS);
    for r in &rels {
        match r.kind {
            "joint_filer" => report.joint_filer += 1,
            "group_member" => report.group_member += 1,
            "reports_for" => report.reports_for += 1,
            _ => report.co_reporter += 1,
        }
    }
    report.relationships = rels.len();

    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE investor_relationship")?;
    {
        let mut w = tx.copy_in(
            "COPY investor_relationship (from_investor, to_investor, kind, rule_id, tier, evidence_accession, filings, first_on, last_on, parent) FROM STDIN",
        )?;
        for r in &rels {
            let line = [
                copy_field(&r.from),
                copy_field(&r.to),
                r.kind.to_string(),
                r.rule_id.to_string(),
                "B".to_string(),
                copy_field(&r.evidence_accession),
                r.filings.to_string(),
                opt(&r.first_on),
                opt(&r.last_on),
                opt(&r.parent),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(acc: &str, on: &str, kind: &'static str, members: &[&str]) -> Together {
        Together {
            accession: acc.into(),
            on: Some(on.into()),
            kind,
            rule_id: if kind == "joint_filer" {
                "registry.joint_filer@1"
            } else {
                "registry.group_member@1"
            },
            members: members.iter().map(|m| m.to_string()).collect(),
            parent: None,
        }
    }

    #[test]
    fn pairs_are_ordered_counted_and_proved_by_the_latest_filing() {
        let f = vec![
            t(
                "0000000001-24-000001",
                "2024-01-05",
                "joint_filer",
                &["inv:cik:9", "inv:cik:2"],
            ),
            t(
                "0000000001-25-000002",
                "2025-03-01",
                "joint_filer",
                &["inv:cik:2", "inv:cik:9", "inv:cik:2"],
            ),
            t(
                "0000000001-25-000003",
                "2025-04-01",
                "joint_filer",
                &["inv:cik:5"],
            ),
        ];
        let r = pair_up(&f, 12);
        assert_eq!(r.len(), 1);
        assert_eq!(
            (r[0].from.as_str(), r[0].to.as_str()),
            ("inv:cik:2", "inv:cik:9")
        );
        assert_eq!(r[0].filings, 2);
        assert_eq!(r[0].first_on.as_deref(), Some("2024-01-05"));
        assert_eq!(r[0].evidence_accession, "0000000001-25-000002");
    }

    #[test]
    fn three_members_make_three_pairs_and_a_big_filing_makes_none() {
        let three = t(
            "0000000001-24-000001",
            "2024-01-05",
            "group_member",
            &["a", "b", "c"],
        );
        assert_eq!(pair_up(std::slice::from_ref(&three), 30).len(), 3);
        assert!(pair_up(&[three], 2).is_empty());
    }

    #[test]
    fn a_parent_is_kept_when_it_is_one_of_the_pair() {
        let mut f = t(
            "0000000001-24-000001",
            "2024-01-05",
            "reports_for",
            &["inv:cik:9", "inv:cik:2"],
        );
        f.parent = Some("inv:cik:9".into());
        let r = pair_up(&[f], 30);
        assert_eq!(r[0].parent.as_deref(), Some("inv:cik:9"));
        let mut g = t(
            "0000000001-24-000002",
            "2024-01-05",
            "reports_for",
            &["inv:cik:9", "inv:cik:2"],
        );
        g.parent = Some("inv:cik:77".into());
        assert_eq!(pair_up(&[g], 30)[0].parent, None);
    }

    #[test]
    fn kinds_stay_apart() {
        let f = vec![
            t(
                "0000000001-24-000001",
                "2024-01-05",
                "joint_filer",
                &["a", "b"],
            ),
            t(
                "0000000001-24-000002",
                "2024-01-06",
                "group_member",
                &["a", "b"],
            ),
        ];
        assert_eq!(pair_up(&f, 12).len(), 2);
    }
}
