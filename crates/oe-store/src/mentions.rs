//! Form 144 sellers and Item 408 plan holders linked to the insider they are
//! (Phase 2 P5, ADR 0013 addendum 3). A notice or a report names a person
//! next to a company and gives no SEC number of its own; these rules tie that
//! name to an insider the SEC already knows, only on evidence:
//!
//! * `registry.f144_filer_cik@2` (tier B): the Form 144's filer number is a
//!   Form 3/4/5 owner of the same company, and the seller's name is that
//!   owner's own (person to person, organisation to organisation; see
//!   [`seller_is_filer`]). The SEC states the number. @1 took the number
//!   alone and so tied family trusts and companies filed under an insider's
//!   number to the insider (ADR 0013 addendum 10); those now go to review.
//! * `registry.f144_insider@2` (tier B): the seller's name tokens equal
//!   those of exactly one Form 3/4/5 owner of the same company.
//! * `registry.i408_insider@2` (tier B): the same for the person a 10-Q or
//!   10-K names in its Item 408 plan disclosure.
//! * `registry.f144_near_name@1` and `registry.i408_near_name@1` (tier C,
//!   review only — never auto-linked): when exact matching finds no owner at
//!   the same company, suggests owners whose name differs only by a
//!   non-conflicting middle initial, an initial matching a middle name, or a
//!   first-name nickname (excluding organisation words and generational
//!   conflicts such as Jr. vs Sr.). Double surnames ("Smith-Jones" vs "Smith")
//!   are not suggested; initials are compared as an unordered set.
//!
//! * `registry.form_d_related@1` (tier B): a related person (officer, director
//!   or promoter) named on a Form D whose issuer also files Forms 3/4/5, when
//!   the name tokens equal those of exactly one Form 3/4/5 owner of that same
//!   issuer (ADR 0019). Exact only: no near-name suggestions for Form D.
//!
//! Two insiders with the name, or two filer numbers, make a review item and
//! no link. Nothing is matched across companies.
//! The identity is `f144:<company CIK>:<name key>`, `i408:...` or `fd:...` (the name key
//! of an organisation keeps its fund number and legal form; @2).

use crate::db::StoreError;
use crate::registry::{generation_suffix, is_entity_word, name_key, Link, Registry, ReviewItem};
use oe_core::text::{is_organisation_name, name_alternatives, name_tokens};
use postgres::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A name a filing gives next to a company.
#[derive(Debug, Clone, PartialEq)]
pub struct Mention {
    /// `f144`, `i408` or `fd` (a Form D related person; `company` is the issuer).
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
    pub form_d_by_name: usize,
    /// Form D related persons at companies with Forms 3/4/5 that matched no owner.
    pub form_d_unmatched: usize,
    pub for_review: usize,
    /// Tier-C near-name suggestions (middle initial or nickname, review only).
    pub near_for_review: usize,
    pub unmatched: usize,
}

/// A name with more words than this is not a person's.
const MAX_NAME_WORDS: usize = 8;

/// Cap on candidates attached to one near-name review item to avoid noise.
pub const MAX_NEAR_CANDIDATES: usize = 5;

pub struct Insiders {
    /// (company, owner CIK) pairs of Form 3/4/5 owners.
    pub owners: HashSet<(i64, i64)>,
    /// (company, name tokens) → owner CIKs filed under that name.
    pub names: HashMap<(i64, String), BTreeSet<i64>>,
    /// company → distinct `(owner CIK, raw owner name)` pairs for tier-C
    /// near-name matching when exact tokens find nobody.
    pub by_company: HashMap<i64, Vec<(i64, String)>>,
    /// Reviewed `split` corrections: (identity key, identity key of the
    /// investor's anchor), in either order.
    pub forbidden: HashSet<(String, String)>,
    /// Reviewed `link` corrections of a notice or report identity:
    /// identity key → (investor identity key, proof).
    pub forced: HashMap<String, (String, String)>,
}

/// Pre-parsed person name for fast tier-C near-name comparisons.
struct ParsedName {
    gen: Option<&'static str>,
    core: Vec<String>,
    init: Vec<String>,
}

/// Splits `name_tokens` into sorted core words (length >= 2) and sorted
/// single-letter initials (length == 1), along with any generational suffix.
/// Returns `None` if any token is an organisation word (`ENTITY_WORDS`) or
/// fewer than 2 core words exist.
fn parse_near(raw: &str) -> Option<ParsedName> {
    let toks = name_tokens(raw);
    if toks.iter().any(|t| is_entity_word(t)) {
        return None;
    }
    let mut core = Vec::new();
    let mut init = Vec::new();
    for t in toks {
        if t.chars().count() == 1 {
            init.push(t);
        } else {
            core.push(t);
        }
    }
    if core.len() < 2 {
        return None;
    }
    core.sort();
    init.sort();
    Some(ParsedName {
        gen: generation_suffix(raw),
        core,
        init,
    })
}

/// Non-conflicting unordered initial sets: one is a subset of the other.
fn initials_compatible(a: &[String], b: &[String]) -> bool {
    a.iter().all(|x| b.contains(x)) || b.iter().all(|x| a.contains(x))
}

fn near_parts_match(a: &ParsedName, b: &ParsedName) -> bool {
    if let (Some(ga), Some(gb)) = (a.gen, b.gen) {
        if ga != gb {
            return false;
        }
    }
    if a.core == b.core && a.init == b.init {
        return false; // exact match: handled by tier-B rules, not tier-C
    }
    if a.core.len() == b.core.len() {
        if !initials_compatible(&a.init, &b.init) {
            return false;
        }
        if a.core == b.core {
            return true;
        }
        let only_a: Vec<&String> = a.core.iter().filter(|w| !b.core.contains(w)).collect();
        let only_b: Vec<&String> = b.core.iter().filter(|w| !a.core.contains(w)).collect();
        return only_a.len() == 1
            && only_b.len() == 1
            && name_alternatives(only_a[0])
                .iter()
                .any(|alt| alt == only_b[0]);
    }
    if a.core.len().abs_diff(b.core.len()) == 1 {
        let (s_core, s_init, l_core, l_init) = if a.core.len() < b.core.len() {
            (&a.core, &a.init, &b.core, &b.init)
        } else {
            (&b.core, &b.init, &a.core, &a.init)
        };
        if !s_core.iter().all(|w| l_core.contains(w)) {
            return false;
        }
        let extra = l_core.iter().find(|w| !s_core.contains(w));
        let Some(first) = extra.and_then(|w| w.chars().next()).map(|c| c.to_string()) else {
            return false;
        };
        if !s_init.contains(&first) {
            return false;
        }
        let rem: Vec<String> = s_init.iter().filter(|i| **i != first).cloned().collect();
        return initials_compatible(&rem, l_init);
    }
    false
}

/// Tier-C near-name test (review only, never auto-linked): true when two
/// person names are NOT exact token matches, carry no conflicting generational
/// suffixes (`JR` vs `SR`, `II` vs `III`), contain no organisation words, and
/// satisfy either:
/// * same number of core words (>= 2) with non-conflicting initials, where
///   either all core words are identical (middle initial added/dropped) or
///   exactly one core word differs via a known first-name nickname; OR
/// * one side has one extra core word whose first letter appears as an initial
///   on the other side (e.g. "John A Smith" vs "John Andrew Smith") and the
///   remaining initials do not conflict.
///
/// Double surnames ("Smith-Jones" vs "Smith") have an unmatched extra word
/// with no initial and are intentionally not suggested. Initials are compared
/// as an unordered set.
pub fn near_name_match(a_raw: &str, b_raw: &str) -> bool {
    let (Some(a), Some(b)) = (parse_near(a_raw), parse_near(b_raw)) else {
        return false;
    };
    near_parts_match(&a, &b)
}

/// Whether a Form 144 seller's name is the filer's own name: both people or
/// both organisations, and the same identity key, a near name (initials,
/// nicknames) or, for people, every word of the shorter name in the longer
/// one (a middle name given once). A trust or company filed under an
/// insider's own SEC number is not that insider (`registry.f144_filer_cik@2`).
pub fn seller_is_filer(seller: &str, filer_names: &[&str]) -> bool {
    // "Intrepid Production Corporation c/o Robert P. Jornayvaz III": sold by
    // the company, in the insider's care.
    if seller.to_ascii_uppercase().contains("C/O") {
        return false;
    }
    let org = is_organisation_name(seller);
    filer_names.iter().any(|n| {
        if is_organisation_name(n) != org {
            return false;
        }
        if name_key(seller) == name_key(n) {
            return true;
        }
        if org {
            return false;
        }
        if near_name_match(seller, n) {
            return true;
        }
        let words = |s: &str| -> Vec<String> {
            name_tokens(s)
                .into_iter()
                .filter(|t| t.chars().count() > 1)
                .collect()
        };
        let (a, b) = (words(seller), words(n));
        let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        if short.len() >= 2
            && long.len() <= short.len() + 1
            && short.iter().all(|w| long.contains(w))
        {
            return true;
        }
        same_person_spelled_otherwise(&name_tokens(seller), &name_tokens(n))
    })
}

/// Two people's names that differ only in how a given name is written: a
/// shared surname word (3+ letters), and every other word of each name meets
/// a word of the other that shares its first two letters or is a known short
/// form (Kim / Kimberley, Avi / Avraham, Vic / Vicente); a middle initial may
/// be left out. "John Doe" and "Jane Doe" do not meet (one letter only), so a
/// spouse's sale filed under the insider's number still goes to review.
fn same_person_spelled_otherwise(a: &[String], b: &[String]) -> bool {
    let shared: Vec<&String> = a
        .iter()
        .filter(|t| t.chars().count() >= 3 && b.contains(t))
        .collect();
    if shared.is_empty() {
        return false;
    }
    let meets = |x: &str, y: &str| {
        let common = x.chars().zip(y.chars()).take_while(|(p, q)| p == q).count();
        common >= 2 || name_alternatives(x).iter().any(|alt| alt == y)
    };
    let rest = |v: &[String]| -> Vec<String> {
        v.iter()
            .filter(|t| !shared.contains(t) && t.chars().count() > 1)
            .cloned()
            .collect()
    };
    let (ra, rb) = (rest(a), rest(b));
    if ra.is_empty() && rb.is_empty() {
        return true;
    }
    !ra.is_empty()
        && !rb.is_empty()
        && ra.iter().all(|x| rb.iter().any(|y| meets(x, y)))
        && rb.iter().all(|y| ra.iter().any(|x| meets(x, y)))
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
    // Lazily parsed per-company owner names so each owner name is tokenized at
    // most once even when a company has many unmatched mentions.
    let mut parsed_owners: HashMap<i64, Vec<(i64, ParsedName)>> = HashMap::new();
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
        // Filer numbers that are owners of the company but whose own names
        // are not the seller's (a trust or company filed under them).
        let mut not_seller: BTreeSet<String> = BTreeSet::new();
        for m in &list {
            if let Some(c) = m
                .filer_cik
                .filter(|c| insiders.owners.contains(&(company, *c)))
            {
                let own: Vec<&str> = insiders
                    .by_company
                    .get(&company)
                    .map(|rows| {
                        rows.iter()
                            .filter(|(cik, _)| *cik == c)
                            .map(|(_, n)| n.as_str())
                            .collect()
                    })
                    .unwrap_or_default();
                if !seller_is_filer(&m.name, &own) {
                    if let Some(inv) = owner_of(c) {
                        not_seller.insert(inv);
                    }
                    continue;
                }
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
                "registry.f144_filer_cik@2",
                'B',
                inv,
                &proof.accession,
                format!(
                    "Form 144 for {:?}: filed under the SEC number of a Form 3/4/5 owner of the same company with that name",
                    proof.name
                ),
            );
            report.f144_by_filer_cik += 1;
            continue;
        }
        if by_cik.is_empty() && !not_seller.is_empty() {
            review.push(ReviewItem {
                rule_id: "registry.f144_filer_cik@2",
                identity_key: identity,
                candidates: not_seller.into_iter().collect(),
                note: "Form 144 filed under the SEC number of an owner of the company, but the seller's name is not that owner's (a trust, company or another person)".into(),
                evidence_accession: Some(latest.accession.clone()),
            });
            report.for_review += 1;
            continue;
        }
        if by_cik.len() > 1 || (by_cik.len() == 1 && blocked_by_review > 0) {
            review.push(ReviewItem {
                rule_id: "registry.f144_filer_cik@2",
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
        let rule = match source {
            "f144" => "registry.f144_insider@2",
            "fd" => "registry.form_d_related@1",
            _ => "registry.i408_insider@2",
        };
        match (all.len(), open.len()) {
            (0, _) => {
                if source == "fd" {
                    report.form_d_unmatched += 1;
                    continue;
                }
                // No exact-token owner at this company: try tier-C near-name
                // suggestions (review only, never auto-linked).
                let mut near_all: BTreeSet<String> = BTreeSet::new();
                if let Some(mention_parts) = parse_near(&latest.name) {
                    let pool = parsed_owners.entry(company).or_insert_with(|| {
                        insiders
                            .by_company
                            .get(&company)
                            .map(|rows| {
                                rows.iter()
                                    .filter_map(|(cik, name)| Some((*cik, parse_near(name)?)))
                                    .collect()
                            })
                            .unwrap_or_default()
                    });
                    for (owner_cik, owner_parts) in pool.iter() {
                        if near_parts_match(&mention_parts, owner_parts) {
                            if let Some(inv) = owner_of(*owner_cik) {
                                near_all.insert(inv);
                            }
                        }
                    }
                }
                let mut near_open: Vec<String> = near_all
                    .iter()
                    .filter(|inv| !insiders.blocked(&identity, inv))
                    .cloned()
                    .collect();
                if near_all.is_empty() {
                    report.unmatched += 1;
                } else if near_open.is_empty() {
                    report.rejected += 1;
                } else {
                    let near_rule = if source == "f144" {
                        "registry.f144_near_name@1"
                    } else {
                        "registry.i408_near_name@1"
                    };
                    let total = near_open.len();
                    near_open.truncate(MAX_NEAR_CANDIDATES);
                    let note = if total > MAX_NEAR_CANDIDATES {
                        format!(
                            "{:?} is close to {total} Form 3/4/5 owners of the same company (showing {MAX_NEAR_CANDIDATES}; middle initial or nickname, review only)",
                            latest.name
                        )
                    } else if total == 1 {
                        format!(
                            "{:?} is close to 1 Form 3/4/5 owner of the same company (middle initial or nickname, review only)",
                            latest.name
                        )
                    } else {
                        format!(
                            "{:?} is close to {total} Form 3/4/5 owners of the same company (middle initial or nickname, review only)",
                            latest.name
                        )
                    };
                    review.push(ReviewItem {
                        rule_id: near_rule,
                        identity_key: identity,
                        candidates: near_open,
                        note,
                        evidence_accession: Some(latest.accession.clone()),
                    });
                    report.near_for_review += 1;
                }
            }
            // Every candidate was rejected by review: nothing left to ask.
            (_, 0) => report.rejected += 1,
            (1, 1) => {
                let inv = open.into_iter().next().expect("one");
                match source {
                    "f144" => report.f144_by_name += 1,
                    "fd" => report.form_d_by_name += 1,
                    _ => report.i408_by_name += 1,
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
/// registry before it is written. Also returns every mention identity key seen
/// (whether linked, queued or unmatched) so correction history can tell
/// whether a `split` matched a real mention.
pub fn apply_mentions(
    client: &mut Client,
    reg: &mut Registry,
    forbidden: &HashSet<(String, String)>,
    forced: &HashMap<String, (String, String)>,
) -> Result<(MentionReport, HashSet<String>), StoreError> {
    let mut insiders = Insiders {
        owners: HashSet::new(),
        names: HashMap::new(),
        by_company: HashMap::new(),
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
            insiders
                .by_company
                .entry(company)
                .or_default()
                .push((owner, name));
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
    // Related persons of Form D filings, only at companies that also file Forms
    // 3/4/5 (the rule links to a Form 3/4/5 owner of the same company).
    for r in client.query(
        "SELECT p.accession, f.filed_on::text, f.issuer_cik, p.name
         FROM form_d_related_person p JOIN form_d_filing f USING (accession)
         WHERE f.issuer_cik IN (SELECT DISTINCT issuer_cik FROM ownership_filing)",
        &[],
    )? {
        mentions.push(Mention {
            source: "fd",
            accession: r.get(0),
            on: r.get(1),
            company: r.get(2),
            name: r.get(3),
            filer_cik: None,
        });
    }
    let known_mentions: HashSet<String> = mentions
        .iter()
        .filter_map(|m| {
            let key = name_key(&m.name);
            (!key.is_empty() && key.split(' ').count() <= MAX_NAME_WORDS)
                .then(|| format!("{}:{}:{key}", m.source, m.company))
        })
        .collect();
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
    Ok((report, known_mentions))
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
        let mut by_company: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
        by_company.insert(
            1,
            vec![
                (100, "Smith John A".into()),
                (200, "Doe Jane".into()),
                (201, "Doe Jane".into()),
                (300, "Cook Timothy D".into()),
            ],
        );
        Insiders {
            owners,
            names,
            by_company,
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
    fn a_filer_number_links_only_the_filer_s_own_name() {
        // A trust filed under an insider's own number is not the insider.
        let (l, r, _) = link_mentions(
            &[m(
                "f144",
                "0000000001-25-000002",
                "Cook Family Trust",
                Some(300),
            )],
            &ins(),
            &who,
        );
        assert!(l.is_empty());
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].rule_id, "registry.f144_filer_cik@2");
        assert_eq!(r[0].candidates, ["inv:cik:300"]);
        assert!(seller_is_filer("Timothy D. Cook", &["Cook Timothy D"]));
        assert!(
            seller_is_filer("Julie Ann O'Neill", &["O'Neill Julie"]),
            "a middle name given once"
        );
        assert!(!seller_is_filer(
            "Michael D. Goldberg Family Trust",
            &["Goldberg Michael D"]
        ));
        assert!(!seller_is_filer(
            "Intrepid Production Corp c/o Robert Jornayvaz",
            &["Jornayvaz Robert P III"]
        ));
        assert!(!seller_is_filer("Daniel E. Pinto", &["Petno Douglas B"]));
        assert!(!seller_is_filer(
            "INTREPID PRODUCTION CORPORATIONC/O ROBERT P JORNAYVAZ III",
            &["Jornayvaz Robert P III"]
        ));
        assert!(
            !seller_is_filer("Robert Jornayvaz Smith Jones", &["Jornayvaz Robert"]),
            "two extra words: another name"
        );
        assert!(seller_is_filer("DME Advisors, LP", &["DME Advisors, L.P."]));
        assert!(seller_is_filer("K. Kim Nero", &["Nero Kimberley"]));
        assert!(seller_is_filer("Avi Gabay", &["Gabay Avraham"]));
        assert!(seller_is_filer("Elyahu Tendler", &["Tendler Ely D"]));
        assert!(seller_is_filer("Vicente S. Angoco", &["Angoco Vic S Jr"]));
        assert!(
            !seller_is_filer("Jane Doe", &["Doe John"]),
            "a spouse is not the filer"
        );
        assert!(!seller_is_filer("Kuo Ting Tsong", &["Tsong Andy"]));

        let (l, r, rep) = link_mentions(
            &[m(
                "f144",
                "0000000001-25-000001",
                "Timothy D Cook",
                Some(300),
            )],
            &ins(),
            &who,
        );
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].investor.as_str(), l[0].link.rule_id),
            ("inv:cik:300", "registry.f144_filer_cik@2")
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
            .any(|x| x.link.rule_id == "registry.f144_insider@2"));
        assert!(l
            .iter()
            .any(|x| x.link.rule_id == "registry.i408_insider@2"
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

    #[test]
    fn near_name_handles_middle_initials_nicknames_and_rejects_conflicts() {
        // Middle initial omitted / added.
        assert!(near_name_match("John Smith", "SMITH JOHN A"));
        assert!(near_name_match("John A. Smith", "Smith John"));
        // Initial vs full middle name.
        assert!(near_name_match("John A. Smith", "John Andrew Smith"));
        assert!(near_name_match("John Andrew Smith", "SMITH JOHN A"));
        // Nickname + middle initial.
        assert!(near_name_match("Tim Cook", "COOK TIMOTHY D"));
        assert!(near_name_match("Bill Gates", "GATES WILLIAM"));
        // Generational suffix on one side only is allowed.
        assert!(near_name_match("John Smith", "John A. Smith Jr."));
        // Rejections:
        assert!(
            !near_name_match("John A. Smith", "SMITH JOHN A"),
            "exact match is not near"
        );
        assert!(
            !near_name_match("John A. Smith", "John B. Smith"),
            "conflicting initials"
        );
        assert!(
            !near_name_match("John Smith Jr.", "John A. Smith Sr."),
            "father and son"
        );
        assert!(
            !near_name_match("John Smith II", "John A. Smith III"),
            "generation conflict"
        );
        assert!(
            !near_name_match("John Smith", "John Smith-Jones"),
            "double surname not suggested"
        );
        assert!(
            !near_name_match("John Smith Trust", "John A. Smith Trust"),
            "entity words excluded"
        );
        assert!(
            !near_name_match("J. Smith", "John Smith"),
            "single-word core excluded"
        );
    }

    #[test]
    fn near_name_mentions_queue_for_review_and_never_auto_link() {
        let (l, r, rep) = link_mentions(
            &[
                m("f144", "0000000001-25-000001", "John Smith", Some(999)),
                m("i408", "0000000002-25-000002", "Tim Cook", None),
            ],
            &ins(),
            &who,
        );
        assert!(l.is_empty(), "tier C never links on its own");
        assert_eq!(r.len(), 2);
        assert_eq!(rep.near_for_review, 2);
        let f144 = r
            .iter()
            .find(|x| x.rule_id == "registry.f144_near_name@1")
            .unwrap();
        assert_eq!(f144.candidates, ["inv:cik:100"]);
        let i408 = r
            .iter()
            .find(|x| x.rule_id == "registry.i408_near_name@1")
            .unwrap();
        assert_eq!(i408.candidates, ["inv:cik:300"]);
    }

    #[test]
    fn a_split_closes_a_near_name_suggestion_and_a_link_resolves_it() {
        let mut i = ins();
        i.forbidden
            .insert(("f144:1:JOHN SMITH".into(), "cik:100".into()));
        i.forced.insert(
            "i408:1:COOK TIM".into(),
            ("cik:300".into(), "0000000002-25-000002".into()),
        );
        let (l, r, rep) = link_mentions(
            &[
                m("f144", "0000000001-25-000001", "John Smith", Some(999)),
                m("i408", "0000000002-25-000002", "Tim Cook", None),
            ],
            &i,
            &who,
        );
        assert!(r.is_empty());
        assert_eq!(rep.rejected, 1);
        assert_eq!(rep.reviewed, 1);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].investor, "inv:cik:300");
        assert_eq!(l[0].link.tier, 'R');
    }

    #[test]
    fn a_form_d_related_person_links_only_on_an_exact_name_at_the_same_company() {
        let (l, r, rep) = link_mentions(
            &[
                m("fd", "0000000001-25-000001", "John A Smith", None),
                // Nobody with this name at the company; Cook is a near match
                // of "Timothy Cook" but Form D never suggests near names.
                m("fd", "0000000001-25-000001", "Tim Cook", None),
                // Two owners with this name: a question, not a link.
                m("fd", "0000000001-25-000001", "Jane Doe", None),
            ],
            &ins(),
            &who,
        );
        assert_eq!(l.len(), 1);
        assert_eq!(
            l[0].identity,
            "fd:1:JOHN SMITH A".replace("JOHN SMITH A", &name_key("John A Smith"))
        );
        assert_eq!(l[0].link.rule_id, "registry.form_d_related@1");
        assert_eq!(l[0].link.tier, 'B');
        assert_eq!(l[0].investor, "inv:cik:100");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].rule_id, "registry.form_d_related@1");
        assert_eq!(r[0].candidates, ["inv:cik:200", "inv:cik:201"]);
        assert_eq!(
            (
                rep.form_d_by_name,
                rep.form_d_unmatched,
                rep.for_review,
                rep.near_for_review
            ),
            (1, 1, 1, 0)
        );
    }

    #[test]
    fn a_form_d_person_is_not_matched_across_companies_and_a_split_blocks_the_link() {
        let mut other = m("fd", "0000000003-25-000003", "John A Smith", None);
        other.company = 2;
        let (l, _, rep) = link_mentions(&[other], &ins(), &who);
        assert!(l.is_empty());
        assert_eq!(rep.form_d_unmatched, 1);

        let mut i = ins();
        i.forbidden.insert((
            format!("fd:1:{}", name_key("John A Smith")),
            "cik:100".into(),
        ));
        let (l, r, rep) = link_mentions(
            &[m("fd", "0000000001-25-000001", "John A Smith", None)],
            &i,
            &who,
        );
        assert!(l.is_empty() && r.is_empty());
        assert_eq!(rep.rejected, 1);
    }
}
