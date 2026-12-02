//! Form 144 sellers and Item 408 plan holders linked to the insider they are
//! (Phase 2 P5, ADR 0013 addendum 3). A notice or a report names a person
//! next to a company and gives no SEC number of its own; these rules tie that
//! name to an insider the SEC already knows, only on evidence:
//!
//! * `registry.f144_filer_cik@1` (tier B): the Form 144's filer number is a
//!   Form 3/4/5 owner of the same company. The SEC states the number.
//! * `registry.f144_insider@1` (tier B): the seller's name tokens equal
//!   those of exactly one Form 3/4/5 owner of the same company.
//! * `registry.i408_insider@1` (tier B): the same for the person a 10-Q or
//!   10-K names in its Item 408 plan disclosure.
//!
//! Two insiders with the name, or two filer numbers, make a review item and
//! no link. Nothing is matched across companies or by similar spelling.
//! The identity is `f144:<company CIK>:<name tokens>` or `i408:...`.

use crate::db::StoreError;
use crate::registry::{name_key, Link, Registry, ReviewItem};
use postgres::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A name a filing gives next to a company.
#[derive(Debug, Clone, PartialEq)]
pub struct Mention {
    /// `f144` or `i408`.
    pub source: &'static str,
    pub accession: String,
    pub on: Option<String>,
    pub company: i64,
    pub name: String,
    /// The filer's SEC number (Form 144 only).
    pub filer_cik: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MentionReport {
    /// Tied to an insider by a reviewed correction.
    pub reviewed: usize,
    /// Every candidate rejected by a reviewed split.
    pub rejected: usize,
    pub f144_by_filer_cik: usize,
    pub f144_by_name: usize,
    pub i408_by_name: usize,
    pub for_review: usize,
    pub unmatched: usize,
}

/// A name with more words than this is not a person's.
const MAX_NAME_WORDS: usize = 8;

pub struct Insiders {
    /// (company, owner CIK) pairs of Form 3/4/5 owners.
    pub owners: HashSet<(i64, i64)>,
    /// (company, name tokens) → owner CIKs filed under that name.
    pub names: HashMap<(i64, String), BTreeSet<i64>>,
    /// Reviewed `split` corrections: (identity key, identity key of the
    /// investor's anchor), in either order.
    pub forbidden: HashSet<(String, String)>,
    /// Reviewed `link` corrections of a notice or report identity:
    /// identity key → (investor identity key, proof).
    pub forced: HashMap<String, (String, String)>,
}

impl Insiders {
    /// A reviewed split says this identity is not that investor.
    fn blocked(&self, identity: &str, investor: &str) -> bool {
        let anchor = investor.strip_prefix("inv:").unwrap_or(investor);
        self.forbidden
            .contains(&(identity.to_string(), anchor.to_string()))
            || self
                .forbidden
                .contains(&(anchor.to_string(), identity.to_string()))
    }
}

pub struct Linked {
    pub identity: String,
    pub investor: String,
    pub link: Link,
}

/// Decides every (source, company, name) group. `owner_of` maps an owner CIK
/// to its investor id.
pub fn link_mentions(
    mentions: &[Mention],
    insiders: &Insiders,
    owner_of: &dyn Fn(i64) -> Option<String>,
) -> (Vec<Linked>, Vec<ReviewItem>, MentionReport) {
    let mut groups: BTreeMap<(&'static str, i64, String), Vec<&Mention>> = BTreeMap::new();
    for m in mentions {
        let key = name_key(&m.name);
        if key.is_empty() || key.split(' ').count() > MAX_NAME_WORDS {
            continue;
        }
        groups
            .entry((m.source, m.company, key))
            .or_default()
            .push(m);
    }
    let mut linked = Vec::new();
    let mut review = Vec::new();
    let mut report = MentionReport::default();
    for ((source, company, key), list) in groups {
        let identity = format!("{source}:{company}:{key}");
        let first = list.iter().filter_map(|m| m.on.clone()).min();
        let latest = list
            .iter()
            .max_by(|a, b| (&a.on, &a.accession).cmp(&(&b.on, &b.accession)))
            .expect("not empty");
        let mut decide =
            |rule: &'static str, tier: char, investor: String, proof: &str, note: String| {
                linked.push(Linked {
                    identity: identity.clone(),
                    investor: investor.clone(),
                    link: Link {
                        investor_id: investor,
                        identity_key: identity.clone(),
                        rule_id: rule,
                        tier,
                        evidence_url: proof.starts_with("https://").then(|| proof.to_string()),
                        evidence_accession: (!proof.starts_with("https://"))
                            .then(|| proof.to_string()),
                        known_on: first.clone(),
                        note,
                    },
                });
            };
        // A reviewed link names the investor: it decides, whatever the rules say.
        if let Some((anchor, proof)) = insiders.forced.get(&identity) {
            let target = anchor
                .strip_prefix("cik:")
                .and_then(|n| n.parse::<i64>().ok())
                .and_then(owner_of);
            if let Some(inv) = target {
                decide(
                    "registry.correction@1",
                    'R',
                    inv,
                    proof,
                    format!("reviewed: {identity} is {anchor}"),
                );
                report.reviewed += 1;
                continue;
            }
        }
        // Filer numbers that are owners of this company.
        let mut by_cik: BTreeMap<String, &Mention> = BTreeMap::new();
        let mut blocked_by_review = 0usize;
        for m in &list {
            if let Some(c) = m
                .filer_cik
                .filter(|c| insiders.owners.contains(&(company, *c)))
            {
                if let Some(inv) = owner_of(c) {
                    if insiders.blocked(&identity, &inv) {
                        blocked_by_review += 1;
                        continue;
                    }
                    let e = by_cik.entry(inv).or_insert(m);
                    if (&m.on, &m.accession) > (&e.on, &e.accession) {
                        *e = m;
                    }
                }
            }
        }
        if by_cik.len() == 1 && blocked_by_review == 0 {
            let (inv, proof) = by_cik.into_iter().next().expect("one");
            decide(
                "registry.f144_filer_cik@1",
                'B',
                inv,
                &proof.accession,
                format!(
                    "Form 144 for {:?}: the filer's SEC number is a Form 3/4/5 owner of the same company",
                    proof.name
                ),
            );
            report.f144_by_filer_cik += 1;
            continue;
        }
        if by_cik.len() > 1 || (by_cik.len() == 1 && blocked_by_review > 0) {
            review.push(ReviewItem {
                rule_id: "registry.f144_filer_cik@1",
                identity_key: identity,
                candidates: by_cik.into_keys().collect(),
                note: "Form 144 notices under this name have different filer numbers that are owners of the company".into(),
                evidence_accession: Some(latest.accession.clone()),
            });
            report.for_review += 1;
            continue;
        }
        // By name, among the company's Form 3/4/5 owners.
        let owners: Vec<&i64> = insiders
            .names
            .get(&(company, key.clone()))
            .map(|s| s.iter().collect())
            .unwrap_or_default();
        let all: BTreeSet<String> = owners.iter().filter_map(|c| owner_of(**c)).collect();
        let open: BTreeSet<String> = all
            .iter()
            .filter(|inv| !insiders.blocked(&identity, inv))
            .cloned()
            .collect();
        let rule = if source == "f144" {
            "registry.f144_insider@1"
        } else {
            "registry.i408_insider@1"
        };
        match (all.len(), open.len()) {
            (0, _) => report.unmatched += 1,
            // Every candidate was rejected by review: nothing left to ask.
            (_, 0) => report.rejected += 1,
            (1, 1) => {
                let inv = open.into_iter().next().expect("one");
                if source == "f144" {
                    report.f144_by_name += 1;
                } else {
                    report.i408_by_name += 1;
                }
                decide(
                    rule,
                    'B',
                    inv,
                    &latest.accession,
                    format!(
                        "{:?} has the name tokens of exactly one Form 3/4/5 owner of the same company",
                        latest.name
                    ),
                );
            }
            (n, _) => {
                review.push(ReviewItem {
                    rule_id: rule,
                    identity_key: identity,
                    candidates: open.into_iter().collect(),
                    note: format!(
                        "{:?} matches {n} Form 3/4/5 owners of the same company",
                        latest.name
                    ),
                    evidence_accession: Some(latest.accession.clone()),
                });
                report.for_review += 1;
            }
        }
    }
    (linked, review, report)
}

/// Reads the notices, the reports and the insiders and adds the links to the
/// registry before it is written.
pub fn apply_mentions(
    client: &mut Client,
    reg: &mut Registry,
    forbidden: &HashSet<(String, String)>,
    forced: &HashMap<String, (String, String)>,
) -> Result<MentionReport, StoreError> {
    let mut insiders = Insiders {
        owners: HashSet::new(),
        names: HashMap::new(),
        forbidden: forbidden.clone(),
        forced: forced.clone(),
    };
    for r in client.query(
        "SELECT DISTINCT o.issuer_cik, r.owner_cik, r.owner_name
         FROM filing_owner_role r JOIN ownership_filing o USING (accession)",
        &[],
    )? {
        let (company, owner, name): (i64, i64, String) = (r.get(0), r.get(1), r.get(2));
        insiders.owners.insert((company, owner));
        let key = name_key(&name);
        if !key.is_empty() {
            insiders
                .names
                .entry((company, key))
                .or_default()
                .insert(owner);
        }
    }
    let mut mentions: Vec<Mention> = Vec::new();
    for r in client.query(
        "SELECT n.accession, (f.accepted_at AT TIME ZONE 'America/New_York')::date::text,
                n.issuer_cik, n.seller_name, f.filer_cik
         FROM form144_notice n JOIN filing f USING (accession)",
        &[],
    )? {
        mentions.push(Mention {
            source: "f144",
            accession: r.get(0),
            on: r.get(1),
            company: r.get(2),
            name: r.get(3),
            filer_cik: r.get(4),
        });
    }
    for r in client.query(
        "SELECT a.accession, (f.accepted_at AT TIME ZONE 'America/New_York')::date::text,
                a.registrant_cik, a.person
         FROM trading_arrangement a JOIN filing f USING (accession)
         WHERE a.person IS NOT NULL AND a.person <> ''",
        &[],
    )? {
        mentions.push(Mention {
            source: "i408",
            accession: r.get(0),
            on: r.get(1),
            company: r.get(2),
            name: r.get(3),
            filer_cik: None,
        });
    }
    let owner_map: HashMap<String, String> = reg
        .identities
        .iter()
        .map(|(k, inv, _)| (k.clone(), inv.clone()))
        .collect();
    let (linked, review, report) = link_mentions(&mentions, &insiders, &|c| {
        owner_map.get(&format!("cik:{c}")).cloned()
    });
    for l in linked {
        let kinds = l.identity.split(':').next().unwrap_or("").to_string();
        reg.identities.push((l.identity, l.investor, kinds));
        reg.links.push(l.link);
    }
    reg.identities.sort();
    reg.review.extend(review);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ins() -> Insiders {
        let mut names: HashMap<(i64, String), BTreeSet<i64>> = HashMap::new();
        names
            .entry((1, name_key("Smith John A")))
            .or_default()
            .insert(100);
        names
            .entry((1, name_key("Doe Jane")))
            .or_default()
            .insert(200);
        names
            .entry((1, name_key("Doe Jane")))
            .or_default()
            .insert(201);
        let owners = [(1, 100), (1, 200), (1, 201), (1, 300)]
            .into_iter()
            .collect();
        Insiders {
            owners,
            names,
            forbidden: HashSet::new(),
            forced: HashMap::new(),
        }
    }

    fn m(source: &'static str, acc: &str, name: &str, cik: Option<i64>) -> Mention {
        Mention {
            source,
            accession: acc.into(),
            on: Some("2025-05-01".into()),
            company: 1,
            name: name.into(),
            filer_cik: cik,
        }
    }

    fn who(c: i64) -> Option<String> {
        Some(format!("inv:cik:{c}"))
    }

    #[test]
    fn a_filer_number_that_is_an_owner_of_the_company_links_whatever_the_spelling() {
        let (l, r, rep) = link_mentions(
            &[m("f144", "0000000001-25-000001", "Trust of Doe", Some(300))],
            &ins(),
            &who,
        );
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].investor.as_str(), l[0].link.rule_id),
            ("inv:cik:300", "registry.f144_filer_cik@1")
        );
        assert!(l[0].identity.starts_with("f144:1:"));
        assert!(r.is_empty());
        assert_eq!(rep.f144_by_filer_cik, 1);
    }

    #[test]
    fn a_filer_number_that_is_not_an_owner_of_this_company_does_not_count() {
        // 999 owns nothing here: falls back to the name, which matches nobody.
        let (l, _, rep) = link_mentions(
            &[m("f144", "0000000001-25-000001", "Nobody Known", Some(999))],
            &ins(),
            &who,
        );
        assert!(l.is_empty());
        assert_eq!(rep.unmatched, 1);
    }

    #[test]
    fn the_name_links_when_exactly_one_owner_has_it_in_any_word_order() {
        let (l, _, rep) = link_mentions(
            &[
                m("f144", "0000000001-25-000001", "John A. Smith", Some(999)),
                m("i408", "0000000002-25-000002", "SMITH JOHN A", None),
            ],
            &ins(),
            &who,
        );
        assert_eq!(l.len(), 2);
        assert!(l
            .iter()
            .any(|x| x.link.rule_id == "registry.f144_insider@1"));
        assert!(l
            .iter()
            .any(|x| x.link.rule_id == "registry.i408_insider@1"
                && x.identity.starts_with("i408:1:")));
        assert_eq!((rep.f144_by_name, rep.i408_by_name), (1, 1));
    }

    #[test]
    fn two_owners_with_the_name_make_a_review_item_and_no_link() {
        let (l, r, rep) = link_mentions(
            &[m("i408", "0000000002-25-000002", "Jane Doe", None)],
            &ins(),
            &who,
        );
        assert!(l.is_empty());
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].candidates, ["inv:cik:200", "inv:cik:201"]);
        assert_eq!(rep.for_review, 1);
    }

    #[test]
    fn titles_and_long_texts_are_not_names() {
        let long = "the Chief Executive Officer and President of the Company and its subsidiaries";
        let (l, _, _) = link_mentions(
            &[m("i408", "0000000002-25-000002", long, None)],
            &ins(),
            &who,
        );
        assert!(l.is_empty());
    }

    #[test]
    fn a_reviewed_split_removes_one_candidate_and_asks_about_the_rest() {
        let mut i = ins();
        i.forbidden
            .insert(("i408:1:DOE JANE".into(), "cik:200".into()));
        let (l, r, rep) = link_mentions(
            &[m("i408", "0000000002-25-000002", "Jane Doe", None)],
            &i,
            &who,
        );
        assert!(l.is_empty(), "one left is still a question, not a guess");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].candidates, ["inv:cik:201"]);
        assert_eq!(
            r[0].evidence_accession.as_deref(),
            Some("0000000002-25-000002")
        );
        assert_eq!(rep.for_review, 1);
    }

    #[test]
    fn every_candidate_rejected_leaves_nothing_to_ask() {
        let mut i = ins();
        for c in ["cik:200", "cik:201"] {
            i.forbidden.insert((c.into(), "i408:1:DOE JANE".into()));
        }
        let (l, r, rep) = link_mentions(
            &[m("i408", "0000000002-25-000002", "Jane Doe", None)],
            &i,
            &who,
        );
        assert!(l.is_empty() && r.is_empty());
        assert_eq!(rep.rejected, 1);
    }

    #[test]
    fn a_reviewed_link_decides_with_tier_r_and_its_proof() {
        let mut i = ins();
        i.forced.insert(
            "i408:1:DOE JANE".into(),
            ("cik:201".into(), "0000000003-25-000003".into()),
        );
        let (l, r, rep) = link_mentions(
            &[m("i408", "0000000002-25-000002", "Jane Doe", None)],
            &i,
            &who,
        );
        assert!(r.is_empty());
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].investor, "inv:cik:201");
        assert_eq!(
            (l[0].link.rule_id, l[0].link.tier),
            ("registry.correction@1", 'R')
        );
        assert_eq!(
            l[0].link.evidence_accession.as_deref(),
            Some("0000000003-25-000003")
        );
        assert_eq!(rep.reviewed, 1);
    }
}
