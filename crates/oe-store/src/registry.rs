//! The investor registry (Phase 2, migration `0018_registry`): one investor
//! id over the name index's candidates, built only from evidence, with every
//! link explained and a correction file for what the rules cannot know.
//!
//! The assembly is pure ([`assemble`]): candidates, the names each was filed
//! under, the CIK-less 13D/G names and the corrections go in; investors,
//! identities, links, aliases and review items come out. The database part
//! reads the name index and writes the derived tables in one transaction.
//!
//! Rules in this version (`registry@1`):
//! * `registry.same_cik@1` (tier A): an identity that is one SEC number (a
//!   CIK) is one investor, whichever forms it filed: Forms 3/4/5, 13D/G,
//!   13F, contested proxies. The SEC states it.
//! * `registry.bioguide@1` (tier A): a member of Congress is one Bioguide id.
//! * `registry.holder_name@1` (tier B): a 13D/G reporting person that is an
//!   entity and gives no SEC number joins the one investor whose filed names
//!   include exactly its name. Two investors with that name: not joined,
//!   put in the review queue.
//! * `registry.sec_former_name@1` (tier A): names a company had before, from
//!   the SEC's filing list (aliases).
//! * `registry.correction@1` (tier R): a reviewed line of
//!   `registry/corrections.tsv`.
//! * Kinds (person or organisation) by `registry.kind@1`, with the reason.
//!
//! Never linked automatically: names in footnotes, relatives, anything by a
//! similar but not identical name (principle 5).

use crate::db::{check_schema, StoreError};
use crate::rows::copy_field;
use oe_core::text::name_tokens;
use postgres::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;

pub const VERSION: &str = "registry@1";

#[derive(Debug, Clone, PartialEq)]
pub struct CandidateRow {
    pub key: String,
    pub display_name: String,
    /// insider, holder, fund, contest, official.
    pub kinds: Vec<String>,
    pub filings: i64,
    pub first_on: Option<String>,
    pub last_on: Option<String>,
}

/// A 13D/G reporting person that gave no SEC number.
#[derive(Debug, Clone, PartialEq)]
pub struct HolderName {
    pub name: String,
    /// The 13D/G person type (`IN` individual, others entities), if given.
    pub person_type: Option<String>,
    pub accession: String,
    pub known_on: Option<String>,
}

/// A name a company had before: (CIK, name, from, to).
pub type FormerName = (i64, String, Option<String>, Option<String>);

/// One line of `registry/corrections.tsv`.
#[derive(Debug, Clone, PartialEq)]
pub enum Correction {
    /// These two identities are one investor.
    Link { a: String, b: String, proof: String },
    /// This identity must not join that investor by a rule.
    Split { a: String, b: String, proof: String },
}

/// Reads the corrections file: tab-separated `action identity_a identity_b
/// proof reviewer date note`, `#` comments and the header line ignored. Every
/// line needs a proof (an accession number or an SEC address).
pub fn parse_corrections(text: &str) -> Result<Vec<Correction>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("action\t") {
            continue;
        }
        let f: Vec<&str> = t.split('\t').map(str::trim).collect();
        let at = |what: &str| format!("registry/corrections.tsv line {}: {what}", n + 1);
        if f.len() < 6 {
            return Err(at("needs action, two identities, proof, reviewer and date"));
        }
        let (a, b, proof) = (f[1].to_string(), f[2].to_string(), f[3].to_string());
        if a.is_empty() || b.is_empty() || a == b {
            return Err(at("two different identities"));
        }
        let proof_ok = is_accession(&proof) || proof.starts_with("https://www.sec.gov/");
        if !proof_ok {
            return Err(at(
                "the proof must be an accession number or an https://www.sec.gov/ address",
            ));
        }
        if f[4].is_empty() {
            return Err(at("a reviewer"));
        }
        out.push(match f[0] {
            "link" => Correction::Link { a, b, proof },
            "split" => Correction::Split { a, b, proof },
            other => return Err(at(&format!("unknown action {other:?} (link or split)"))),
        });
    }
    Ok(out)
}

/// The reviewed splits as a set that answers in either order.
pub fn split_pairs(corrections: &[Correction]) -> HashSet<(String, String)> {
    let mut out = HashSet::new();
    for c in corrections {
        if let Correction::Split { a, b, .. } = c {
            out.insert((a.clone(), b.clone()));
            out.insert((b.clone(), a.clone()));
        }
    }
    out
}

/// Is this identity key a Form 144 seller or an Item 408 person (not an
/// investor of its own)?
pub(crate) fn is_mention_key(k: &str) -> bool {
    k.starts_with("f144:") || k.starts_with("i408:")
}

/// Reviewed `link` lines that tie a Form 144 / Item 408 identity to an
/// insider: identity key → (the insider's identity key, proof).
pub fn mention_links(corrections: &[Correction]) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    for c in corrections {
        if let Correction::Link { a, b, proof } = c {
            if is_mention_key(a) && !is_mention_key(b) {
                out.insert(a.clone(), (b.clone(), proof.clone()));
            } else if is_mention_key(b) && !is_mention_key(a) {
                out.insert(b.clone(), (a.clone(), proof.clone()));
            }
        }
    }
    out
}

fn is_accession(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    p.len() == 3
        && p[0].len() == 10
        && p[1].len() == 2
        && p[2].len() == 6
        && p.iter().all(|x| x.chars().all(|c| c.is_ascii_digit()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Investor {
    pub id: String,
    pub anchor: String,
    pub kind: &'static str,
    pub kind_by: &'static str,
    pub display_name: String,
    pub first_on: Option<String>,
    pub last_on: Option<String>,
    pub filings: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub investor_id: String,
    pub identity_key: String,
    pub rule_id: &'static str,
    pub tier: char,
    pub evidence_url: Option<String>,
    pub evidence_accession: Option<String>,
    pub known_on: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alias {
    pub investor_id: String,
    pub name: String,
    pub source: &'static str,
    pub from_on: Option<String>,
    pub to_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewItem {
    pub rule_id: &'static str,
    /// The filing that shows the name: the proof to start from.
    pub evidence_accession: Option<String>,
    pub identity_key: String,
    pub candidates: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Registry {
    pub investors: Vec<Investor>,
    /// (identity key, investor id, kinds)
    pub identities: Vec<(String, String, String)>,
    pub links: Vec<Link>,
    pub aliases: Vec<Alias>,
    pub review: Vec<ReviewItem>,
    /// (old id, kept id, reason, evidence)
    pub redirects: Vec<(String, String, &'static str, String)>,
    pub corrections_applied: usize,
    /// Corrections that named an identity the registry does not have.
    pub corrections_unmatched: Vec<String>,
}

pub(crate) fn name_key(name: &str) -> String {
    let mut t = name_tokens(name);
    t.sort();
    t.join(" ")
}

/// Words that make a name an organisation's.
const ENTITY_WORDS: &[&str] = &[
    "INC",
    "LLC",
    "LP",
    "LLLP",
    "LTD",
    "LIMITED",
    "CORP",
    "CORPORATION",
    "CO",
    "COMPANY",
    "TRUST",
    "FUND",
    "FUNDS",
    "PARTNERS",
    "PARTNERSHIP",
    "CAPITAL",
    "MANAGEMENT",
    "GROUP",
    "HOLDINGS",
    "BANK",
    "ASSOCIATES",
    "ADVISORS",
    "ADVISERS",
    "INVESTMENT",
    "INVESTMENTS",
    "SECURITIES",
    "FOUNDATION",
    "PLC",
    "NV",
    "AG",
    "SA",
    "FINANCIAL",
    "ASSET",
    "EQUITY",
    "VENTURES",
    "INSURANCE",
    "SERVICES",
    "RESOURCES",
    "ENTERPRISES",
    "FUNDING",
    "TECHNOLOGIES",
];

/// Person or organisation, and which signal decided it.
pub fn kind_of(c: &CandidateRow, person_type: Option<&str>) -> (&'static str, &'static str) {
    let has = |k: &str| c.kinds.iter().any(|x| x == k);
    if c.key.starts_with("bioguide:") || has("official") {
        return ("person", "official");
    }
    if has("fund") {
        return ("organisation", "13f_manager");
    }
    if has("f13_named") {
        return ("organisation", "13f_named_manager");
    }
    match person_type {
        Some("IN") => return ("person", "13dg_individual"),
        Some(t) if !t.is_empty() => return ("organisation", "13dg_entity"),
        _ => {}
    }
    let upper = c.display_name.to_ascii_uppercase();
    let raw: Vec<String> = upper
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    if raw.iter().any(|w| ENTITY_WORDS.contains(&w.as_str())) {
        return ("organisation", "name_words");
    }
    if has("contest") && !has("insider") {
        return ("organisation", "contest_filer");
    }
    ("person", "insider_default")
}

fn older(a: &Investor, b: &Investor) -> bool {
    // The investor whose first filing is earlier is kept; ties by anchor.
    match (&a.first_on, &b.first_on) {
        (Some(x), Some(y)) if x != y => x < y,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        _ => a.anchor <= b.anchor,
    }
}

/// Builds the registry from the name index and the evidence around it.
///
/// `person_types`: the 13D/G person type of each identity key that has one
/// (`IN` individual, anything else an entity). `former`: names companies
/// had before, by CIK.
pub fn assemble(
    candidates: &[CandidateRow],
    names: &HashMap<String, Vec<String>>,
    person_types: &HashMap<String, String>,
    holder_names: &[HolderName],
    former: &[FormerName],
    corrections: &[Correction],
) -> Registry {
    let mut r = Registry::default();
    let mut investors: BTreeMap<String, Investor> = BTreeMap::new(); // by id
    let mut owner: HashMap<String, String> = HashMap::new(); // identity key -> investor id
    let mut kinds_of: HashMap<String, String> = HashMap::new();
    let have: HashSet<&str> = candidates.iter().map(|c| c.key.as_str()).collect();

    for c in candidates {
        let (kind, kind_by) = kind_of(c, person_types.get(&c.key).map(String::as_str));
        let id = format!("inv:{}", c.key);
        investors.insert(
            id.clone(),
            Investor {
                id: id.clone(),
                anchor: c.key.clone(),
                kind,
                kind_by,
                display_name: c.display_name.clone(),
                first_on: c.first_on.clone(),
                last_on: c.last_on.clone(),
                filings: c.filings,
            },
        );
        owner.insert(c.key.clone(), id.clone());
        kinds_of.insert(c.key.clone(), c.kinds.join(","));
        let (rule, evidence): (&'static str, Option<String>) =
            if let Some(n) = c.key.strip_prefix("cik:") {
                (
                    "registry.same_cik@1",
                    Some(format!(
                        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK={n}"
                    )),
                )
            } else if let Some(b) = c.key.strip_prefix("bioguide:") {
                (
                    "registry.bioguide@1",
                    Some(format!("https://bioguide.congress.gov/search/bio/{b}")),
                )
            } else {
                ("registry.identity@1", None)
            };
        r.links.push(Link {
            investor_id: id,
            identity_key: c.key.clone(),
            rule_id: rule,
            tier: if rule == "registry.identity@1" {
                'S'
            } else {
                'A'
            },
            evidence_url: evidence,
            evidence_accession: None,
            known_on: c.first_on.clone(),
            note: match rule {
                "registry.same_cik@1" => "one SEC number".into(),
                "registry.bioguide@1" => "one Bioguide id".into(),
                _ => "stands alone: no SEC number ties it to another identity".into(),
            },
        });
    }

    // Names each investor was filed under, to find a 13D/G name's owner.
    let mut by_name: HashMap<String, BTreeSet<String>> = HashMap::new();
    for c in candidates.iter().filter(|c| c.key.starts_with("cik:")) {
        let list: Vec<&String> = names
            .get(&c.key)
            .map(|v| v.iter().collect())
            .unwrap_or_default();
        for n in list.into_iter().chain(std::iter::once(&c.display_name)) {
            let k = name_key(n);
            if !k.is_empty() {
                by_name.entry(k).or_default().insert(c.key.clone());
            }
        }
    }
    let forbidden = split_pairs(corrections);
    // Identities a reviewed link already settled need no question.
    let decided: HashSet<&str> = corrections
        .iter()
        .filter_map(|c| match c {
            Correction::Link { a, b, .. } => Some([a.as_str(), b.as_str()]),
            _ => None,
        })
        .flatten()
        .collect();

    // `registry.holder_name@1`: an entity that gave no number.
    let mut seen_holders: HashSet<String> = HashSet::new();
    for h in holder_names {
        if h.person_type.as_deref() == Some("IN") {
            continue; // an individual inside a group: never linked by name
        }
        let key = name_key(&h.name);
        if key.is_empty() || !seen_holders.insert(key.clone()) {
            continue;
        }
        let identity = format!("holder:{key}");
        let Some(cands) = by_name.get(&key) else {
            continue;
        };
        if have.contains(identity.as_str()) {
            // The name index kept it apart because several investors have
            // this name (or a reviewed split): it stays its own investor,
            // and the maintainer is asked which one it is, if any.
            let open: Vec<&String> = cands
                .iter()
                .filter(|c| !forbidden.contains(&(identity.clone(), (*c).clone())))
                .collect();
            if open.len() > 1 && !decided.contains(identity.as_str()) {
                r.review.push(ReviewItem {
                    rule_id: "registry.holder_name@1",
                    evidence_accession: Some(h.accession.clone()),
                    identity_key: identity,
                    candidates: open.iter().map(|k| format!("inv:{k}")).collect(),
                    note: format!(
                        "13D/G reporting person {:?} gave no SEC number; {} investors have this name",
                        h.name,
                        open.len()
                    ),
                });
            }
            continue;
        }
        if cands.len() == 1 {
            let target = cands.iter().next().expect("one").clone();
            if forbidden.contains(&(identity.clone(), target.clone())) {
                continue;
            }
            let id = format!("inv:{target}");
            if !investors.contains_key(&id) {
                continue;
            }
            owner.insert(identity.clone(), id.clone());
            kinds_of.insert(identity.clone(), "holder".into());
            r.links.push(Link {
                investor_id: id,
                identity_key: identity,
                rule_id: "registry.holder_name@1",
                tier: 'B',
                evidence_url: None,
                evidence_accession: Some(h.accession.clone()),
                known_on: h.known_on.clone(),
                note: format!(
                    "13D/G reporting person {:?} gave no SEC number; exactly one investor has this name",
                    h.name
                ),
            });
        } else if cands.len() > 1 && !decided.contains(identity.as_str()) {
            r.review.push(ReviewItem {
                rule_id: "registry.holder_name@1",
                evidence_accession: Some(h.accession.clone()),
                identity_key: identity,
                candidates: cands.iter().map(|k| format!("inv:{k}")).collect(),
                note: format!(
                    "13D/G reporting person {:?} gave no SEC number; {} investors have this name",
                    h.name,
                    cands.len()
                ),
            });
        }
    }

    // Corrections: reviewed links join two investors; the older one is kept.
    for c in corrections {
        let Correction::Link { a, b, proof } = c else {
            continue;
        };
        if is_mention_key(a) || is_mention_key(b) {
            // Ties a notice's name to an insider: applied with the mentions.
            r.corrections_applied += 1;
            continue;
        }
        let (Some(ia), Some(ib)) = (owner.get(a).cloned(), owner.get(b).cloned()) else {
            r.corrections_unmatched.push(format!("link {a} {b}"));
            continue;
        };
        if ia == ib {
            r.corrections_applied += 1;
            continue;
        }
        let (keep, drop) = if older(&investors[&ia], &investors[&ib]) {
            (ia, ib)
        } else {
            (ib, ia)
        };
        for v in owner.values_mut() {
            if *v == drop {
                *v = keep.clone();
            }
        }
        for l in &mut r.links {
            if l.investor_id == drop {
                l.investor_id = keep.clone();
            }
        }
        // Earlier redirects to the dropped investor follow it.
        for red in &mut r.redirects {
            if red.1 == drop {
                red.1 = keep.clone();
            }
        }
        let gone = investors.remove(&drop).expect("listed");
        let kept = investors.get_mut(&keep).expect("listed");
        kept.filings += gone.filings;
        if gone.last_on > kept.last_on {
            kept.last_on = gone.last_on.clone();
        }
        r.redirects
            .push((drop, keep.clone(), "correction", proof.clone()));
        r.links.push(Link {
            investor_id: keep,
            identity_key: if owner.contains_key(b) {
                b.clone()
            } else {
                a.clone()
            },
            rule_id: "registry.correction@1",
            tier: 'R',
            evidence_url: proof.starts_with("https://").then(|| proof.clone()),
            evidence_accession: is_accession(proof).then(|| proof.clone()),
            known_on: None,
            note: format!("reviewed: {a} and {b} are one investor"),
        });
        r.corrections_applied += 1;
    }

    // Identities.
    let mut ids: Vec<(String, String, String)> = owner
        .iter()
        .map(|(k, inv)| {
            (
                k.clone(),
                inv.clone(),
                kinds_of.get(k).cloned().unwrap_or_default(),
            )
        })
        .collect();
    ids.sort();
    r.identities = ids;

    // Aliases: every name filed under, then the SEC's former names.
    let mut seen: HashSet<(String, String, &'static str)> = HashSet::new();
    for c in candidates {
        let Some(inv) = owner.get(&c.key) else {
            continue;
        };
        let all: Vec<&String> = names
            .get(&c.key)
            .map(|v| v.iter().collect())
            .unwrap_or_default();
        for n in all.into_iter().chain(std::iter::once(&c.display_name)) {
            if seen.insert((inv.clone(), n.clone(), "filed")) {
                r.aliases.push(Alias {
                    investor_id: inv.clone(),
                    name: n.clone(),
                    source: "filed",
                    from_on: None,
                    to_on: None,
                });
            }
        }
    }
    for (cik, name, from, to) in former {
        let Some(inv) = owner.get(&format!("cik:{cik}")) else {
            continue;
        };
        if seen.insert((inv.clone(), name.clone(), "sec_former_name")) {
            r.aliases.push(Alias {
                investor_id: inv.clone(),
                name: name.clone(),
                source: "sec_former_name",
                from_on: from.clone(),
                to_on: to.clone(),
            });
        }
    }
    r.investors = investors.into_values().collect();
    r
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RegistryReport {
    pub investors: usize,
    pub identities: usize,
    pub links: usize,
    pub aliases: usize,
    pub review_items: usize,
    pub corrections: usize,
    pub corrections_unmatched: Vec<String>,
    /// `rule tier: count`, `kind by: count`.
    pub summary: Vec<String>,
    /// Form 144 sellers and Item 408 people tied to insiders.
    pub mentions: crate::mentions::MentionReport,
}

fn summarize(r: &Registry) -> Vec<String> {
    let mut m: BTreeMap<String, usize> = BTreeMap::new();
    for l in &r.links {
        *m.entry(format!("{} (tier {})", l.rule_id, l.tier))
            .or_default() += 1;
    }
    for i in &r.investors {
        *m.entry(format!("kind {} by {}", i.kind, i.kind_by))
            .or_default() += 1;
    }
    for a in &r.aliases {
        *m.entry(format!("aliases from {}", a.source)).or_default() += 1;
    }
    m.into_iter().map(|(k, v)| format!("{k}: {v}")).collect()
}

fn opt(v: &Option<String>) -> String {
    v.as_deref().map_or_else(|| "\\N".to_string(), copy_field)
}

/// Rebuilds the registry from the name index (run `oe people-index` first),
/// the 13D/G persons, the former names and the corrections.
pub fn build_registry(
    client: &mut Client,
    corrections: &[Correction],
) -> Result<RegistryReport, StoreError> {
    check_schema(client)?;
    let candidates: Vec<CandidateRow> = client
        .query(
            "SELECT candidate_key, display_name, kinds, filings, first_on::text, last_on::text FROM people_candidate",
            &[],
        )?
        .iter()
        .map(|r| CandidateRow {
            key: r.get(0),
            display_name: r.get(1),
            kinds: r.get::<_, String>(2).split(',').map(str::to_string).collect(),
            filings: r.get(3),
            first_on: r.get(4),
            last_on: r.get(5),
        })
        .collect();
    let mut candidates = candidates;
    // Managers a 13F names by SEC number that the name index does not know
    // (an adviser or subsidiary that filed nothing else we hold): the family
    // is the point, so they are investors too.
    for r in client.query(
        "SELECT 'cik:' || m.other_cik, (array_agg(m.other_name ORDER BY f.filed_on DESC))[1],
                count(DISTINCT m.accession), min(f.filed_on)::text, max(f.filed_on)::text
         FROM f13_other_manager m JOIN f13_filing f USING (accession)
         WHERE m.other_cik IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM people_candidate c WHERE c.candidate_key = 'cik:' || m.other_cik)
         GROUP BY m.other_cik",
        &[],
    )? {
        candidates.push(CandidateRow {
            key: r.get(0),
            display_name: r.get(1),
            kinds: vec!["f13_named".to_string()],
            filings: r.get(2),
            first_on: r.get(3),
            last_on: r.get(4),
        });
    }
    let mut names: HashMap<String, Vec<String>> = HashMap::new();
    for row in client.query("SELECT candidate_key, name FROM people_name", &[])? {
        names.entry(row.get(0)).or_default().push(row.get(1));
    }
    // A 13D/G person type per identity: an individual if every filing says so.
    let mut person_types: HashMap<String, String> = HashMap::new();
    for row in client.query(
        "SELECT 'cik:' || cik, CASE WHEN bool_and(person_type = 'IN') THEN 'IN' ELSE max(person_type) FILTER (WHERE person_type <> 'IN') END
         FROM schedule13_person WHERE cik IS NOT NULL AND person_type IS NOT NULL GROUP BY cik",
        &[],
    )? {
        if let Some(t) = row.get::<_, Option<String>>(1) {
            person_types.insert(row.get(0), t);
        }
    }
    let holder_names: Vec<HolderName> = client
        .query(
            "SELECT p.name, p.person_type, min(p.accession),
                    min((f.accepted_at AT TIME ZONE 'America/New_York')::date)::text
             FROM schedule13_person p JOIN filing f USING (accession)
             WHERE p.cik IS NULL GROUP BY p.name, p.person_type",
            &[],
        )?
        .iter()
        .map(|r| HolderName {
            name: r.get(0),
            person_type: r.get(1),
            accession: r.get(2),
            known_on: r.get(3),
        })
        .collect();
    // CIK-less holder candidates take their type from their filings.
    for h in &holder_names {
        if let Some(t) = &h.person_type {
            person_types
                .entry(format!("holder:{}", name_key(&h.name)))
                .or_insert_with(|| t.clone());
        }
    }
    let former: Vec<FormerName> = client
        .query(
            "SELECT cik, name, from_on::text, to_on::text FROM issuer_alias",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();

    let mut reg = assemble(
        &candidates,
        &names,
        &person_types,
        &holder_names,
        &former,
        corrections,
    );
    let mentions = crate::mentions::apply_mentions(
        client,
        &mut reg,
        &split_pairs(corrections),
        &mention_links(corrections),
    )?;
    let summary = summarize(&reg);

    let mut tx = client.transaction()?;
    tx.batch_execute(
        "TRUNCATE investor, investor_redirect, identity, investor_link, investor_alias, review_item, investor_relationship",
    )?;
    {
        let mut w = tx.copy_in(
            "COPY investor (investor_id, anchor, kind, kind_by, display_name, first_on, last_on, filings, built_by) FROM STDIN",
        )?;
        for i in &reg.investors {
            let line = [
                copy_field(&i.id),
                copy_field(&i.anchor),
                i.kind.to_string(),
                i.kind_by.to_string(),
                copy_field(&i.display_name),
                opt(&i.first_on),
                opt(&i.last_on),
                i.filings.to_string(),
                VERSION.to_string(),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
        }
        w.finish()?;
    }
    {
        let mut w = tx.copy_in("COPY identity (identity_key, investor_id, kinds) FROM STDIN")?;
        for (k, inv, kinds) in &reg.identities {
            w.write_all(
                format!(
                    "{}\t{}\t{}\n",
                    copy_field(k),
                    copy_field(inv),
                    copy_field(kinds)
                )
                .as_bytes(),
            )?;
        }
        w.finish()?;
    }
    {
        let mut w = tx.copy_in(
            "COPY investor_link (investor_id, identity_key, rule_id, tier, evidence_url, evidence_accession, known_on, note) FROM STDIN",
        )?;
        for l in &reg.links {
            let line = [
                copy_field(&l.investor_id),
                copy_field(&l.identity_key),
                l.rule_id.to_string(),
                l.tier.to_string(),
                opt(&l.evidence_url),
                opt(&l.evidence_accession),
                opt(&l.known_on),
                copy_field(&l.note),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
        }
        w.finish()?;
    }
    {
        let mut w = tx.copy_in(
            "COPY investor_alias (investor_id, name, source, from_on, to_on) FROM STDIN",
        )?;
        for a in &reg.aliases {
            let line = [
                copy_field(&a.investor_id),
                copy_field(&a.name),
                a.source.to_string(),
                opt(&a.from_on),
                opt(&a.to_on),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
        }
        w.finish()?;
    }
    for (old, keep, reason, evidence) in &reg.redirects {
        tx.execute(
            "INSERT INTO investor_redirect (old_id, investor_id, reason, evidence) VALUES ($1, $2, $3, $4)",
            &[old, keep, reason, evidence],
        )?;
    }
    for item in &reg.review {
        tx.execute(
            "INSERT INTO review_item (rule_id, identity_key, candidates, note, evidence_accession) VALUES ($1, $2, $3, $4, $5)",
            &[&item.rule_id, &item.identity_key, &item.candidates.join(" "), &item.note, &item.evidence_accession],
        )?;
    }
    tx.execute(
        "INSERT INTO registry_build (version, investors, identities, links, aliases, review_items, corrections, summary)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        &[
            &VERSION,
            &(reg.investors.len() as i32),
            &(reg.identities.len() as i32),
            &(reg.links.len() as i32),
            &(reg.aliases.len() as i32),
            &(reg.review.len() as i32),
            &(reg.corrections_applied as i32),
            &summary.join("\n"),
        ],
    )?;
    tx.commit()?;
    Ok(RegistryReport {
        investors: reg.investors.len(),
        identities: reg.identities.len(),
        links: reg.links.len(),
        aliases: reg.aliases.len(),
        review_items: reg.review.len(),
        corrections: reg.corrections_applied,
        corrections_unmatched: reg.corrections_unmatched,
        summary,
        mentions,
    })
}

/// An investor with everything that explains it.
#[derive(Debug, Clone, PartialEq)]
pub struct InvestorView {
    pub investor_id: String,
    /// Set when the id asked for was an old one that now resolves here.
    pub redirected_from: Option<String>,
    pub kind: String,
    pub kind_by: String,
    pub display_name: String,
    pub first_on: Option<String>,
    pub last_on: Option<String>,
    pub filings: i64,
    /// (identity key, kinds)
    pub identities: Vec<(String, String)>,
    pub links: Vec<Link2>,
    pub aliases: Vec<(String, String, Option<String>, Option<String>)>,
    /// Other investors named together with this one in a filing.
    pub relationships: Vec<RelationView>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RelationView {
    pub other_id: String,
    pub other_name: String,
    pub kind: String,
    pub rule_id: String,
    pub evidence_accession: String,
    pub filings: i32,
    pub first_on: Option<String>,
    pub last_on: Option<String>,
    /// For `reports_for`: true if the other investor's 13F reports contain
    /// this investor's holdings, false if this investor's contain the
    /// other's; none for relationships without a direction.
    pub other_is_parent: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link2 {
    pub identity_key: String,
    pub rule_id: String,
    pub tier: String,
    pub evidence_url: Option<String>,
    pub evidence_accession: Option<String>,
    pub known_on: Option<String>,
    pub note: String,
}

/// The investor for an id (`inv:cik:1067983`, an old id that was redirected)
/// or an identity key (`cik:1067983`, `holder:...`).
pub fn investor_view(client: &mut Client, key: &str) -> Result<Option<InvestorView>, StoreError> {
    check_schema(client)?;
    let mut id = key.to_string();
    let mut from = None;
    if let Some(r) = client.query_opt(
        "SELECT investor_id FROM investor_redirect WHERE old_id = $1",
        &[&key],
    )? {
        from = Some(key.to_string());
        id = r.get(0);
    } else if let Some(r) = client.query_opt(
        "SELECT investor_id FROM identity WHERE identity_key = $1",
        &[&key],
    )? {
        id = r.get(0);
    }
    let Some(i) = client.query_opt(
        "SELECT investor_id, kind, kind_by, display_name, first_on::text, last_on::text, filings
         FROM investor WHERE investor_id = $1",
        &[&id],
    )?
    else {
        return Ok(None);
    };
    let identities = client
        .query(
            "SELECT identity_key, kinds FROM identity WHERE investor_id = $1 ORDER BY identity_key",
            &[&id],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let links = client
        .query(
            "SELECT identity_key, rule_id, tier::text, evidence_url, evidence_accession, known_on::text, note
             FROM investor_link WHERE investor_id = $1 ORDER BY tier, identity_key, rule_id",
            &[&id],
        )?
        .iter()
        .map(|r| Link2 {
            identity_key: r.get(0),
            rule_id: r.get(1),
            tier: r.get(2),
            evidence_url: r.get(3),
            evidence_accession: r.get(4),
            known_on: r.get(5),
            note: r.get(6),
        })
        .collect();
    let aliases = client
        .query(
            "SELECT name, source, from_on::text, to_on::text FROM investor_alias WHERE investor_id = $1
             ORDER BY source, to_on DESC NULLS FIRST, name LIMIT 200",
            &[&id],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    let relationships = client
        .query(
            "SELECT o.investor_id, o.display_name, r.kind, r.rule_id, r.evidence_accession, r.filings,
                    r.first_on::text, r.last_on::text, r.parent
             FROM (SELECT to_investor AS other, * FROM investor_relationship WHERE from_investor = $1
                   UNION ALL
                   SELECT from_investor AS other, * FROM investor_relationship WHERE to_investor = $1) r
             JOIN investor o ON o.investor_id = r.other
             ORDER BY r.filings DESC, o.display_name LIMIT 100",
            &[&id],
        )?
        .iter()
        .map(|r| RelationView {
            other_id: r.get(0),
            other_name: r.get(1),
            kind: r.get(2),
            rule_id: r.get(3),
            evidence_accession: r.get(4),
            filings: r.get(5),
            first_on: r.get(6),
            last_on: r.get(7),
            other_is_parent: r
                .get::<_, Option<String>>(8)
                .map(|p| p == r.get::<_, String>(0)),
        })
        .collect();
    Ok(Some(InvestorView {
        investor_id: i.get(0),
        redirected_from: from,
        kind: i.get(1),
        kind_by: i.get(2),
        display_name: i.get(3),
        first_on: i.get(4),
        last_on: i.get(5),
        filings: i.get(6),
        identities,
        links,
        aliases,
        relationships,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(key: &str, name: &str, kinds: &[&str], first: &str) -> CandidateRow {
        CandidateRow {
            key: key.into(),
            display_name: name.into(),
            kinds: kinds.iter().map(|k| k.to_string()).collect(),
            filings: 3,
            first_on: Some(first.into()),
            last_on: Some("2026-01-01".into()),
        }
    }

    fn names(list: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
            .collect()
    }

    #[test]
    fn corrections_need_a_proof() {
        let text = "# comment\naction\tidentity_a\tidentity_b\tproof\treviewer\tdate\tnote\n\
            link\tcik:1\tcik:2\t0001193125-24-012345\tmaint\t2027-03-02\tsame person\n\
            split\tholder:ACME FUND\tcik:3\thttps://www.sec.gov/Archives/edgar/data/3/x\tmaint\t2027-03-05\tdifferent funds\n";
        let c = parse_corrections(text).unwrap();
        assert_eq!(c.len(), 2);
        assert!(matches!(&c[0], Correction::Link { a, .. } if a == "cik:1"));
        assert!(parse_corrections("link\tcik:1\tcik:2\tno proof here\tm\t2027-01-01\tx").is_err());
        assert!(parse_corrections("link\tcik:1\tcik:1\t0001193125-24-012345\tm\td\tx").is_err());
        assert!(parse_corrections("merge\ta\tb\t0001193125-24-012345\tm\td\tx").is_err());
        assert!(parse_corrections("link\ta\tb").is_err());
        assert!(parse_corrections("").unwrap().is_empty());
    }

    #[test]
    fn every_candidate_is_one_investor_with_a_stable_id_and_a_reason() {
        let cs = vec![
            cand(
                "cik:1067983",
                "Berkshire Hathaway Inc",
                &["fund", "holder", "insider"],
                "2015-01-01",
            ),
            cand("cik:7", "Doe Jane", &["insider"], "2016-01-01"),
            cand(
                "bioguide:P000197",
                "Nancy Pelosi",
                &["official"],
                "2013-01-01",
            ),
            cand(
                "holder:ACME FUND",
                "Acme Fund LP",
                &["holder"],
                "2020-01-01",
            ),
        ];
        let r = assemble(&cs, &HashMap::new(), &HashMap::new(), &[], &[], &[]);
        assert_eq!(r.investors.len(), 4);
        let ids: Vec<&str> = r.investors.iter().map(|i| i.id.as_str()).collect();
        assert!(ids.contains(&"inv:cik:1067983") && ids.contains(&"inv:bioguide:P000197"));
        let get = |id: &str| r.investors.iter().find(|i| i.id == id).unwrap();
        assert_eq!(get("inv:cik:1067983").kind, "organisation");
        assert_eq!(get("inv:cik:7").kind_by, "insider_default");
        assert_eq!(get("inv:bioguide:P000197").kind, "person");
        assert_eq!(get("inv:holder:ACME FUND").kind_by, "name_words");
        let l = r
            .links
            .iter()
            .find(|l| l.identity_key == "cik:1067983")
            .unwrap();
        assert_eq!((l.rule_id, l.tier), ("registry.same_cik@1", 'A'));
        assert!(l.evidence_url.as_deref().unwrap().contains("CIK=1067983"));
        // A rebuild gives the same ids.
        let again = assemble(&cs, &HashMap::new(), &HashMap::new(), &[], &[], &[]);
        assert_eq!(again.investors, r.investors);
    }

    #[test]
    fn a_13g_name_joins_only_when_exactly_one_investor_has_it() {
        let cs = vec![
            cand("cik:1", "BlackRock, Inc.", &["fund"], "2015-01-01"),
            cand("cik:2", "Acme Capital LP", &["holder"], "2018-01-01"),
            cand("cik:3", "ACME CAPITAL", &["insider"], "2019-01-01"),
        ];
        let holders = vec![
            HolderName {
                name: "BLACKROCK INC".into(),
                person_type: Some("HC".into()),
                accession: "0000000001-26-000001".into(),
                known_on: Some("2026-02-01".into()),
            },
            HolderName {
                name: "Acme Capital".into(),
                person_type: Some("PN".into()),
                accession: "0000000002-26-000002".into(),
                known_on: None,
            },
            HolderName {
                name: "Jane Doe".into(),
                person_type: Some("IN".into()),
                accession: "0000000003-26-000003".into(),
                known_on: None,
            },
        ];
        let r = assemble(&cs, &HashMap::new(), &HashMap::new(), &holders, &[], &[]);
        let join = r
            .links
            .iter()
            .find(|l| l.rule_id == "registry.holder_name@1")
            .unwrap();
        assert_eq!((join.investor_id.as_str(), join.tier), ("inv:cik:1", 'B'));
        assert_eq!(
            join.evidence_accession.as_deref(),
            Some("0000000001-26-000001")
        );
        assert_eq!(
            r.links
                .iter()
                .filter(|l| l.rule_id == "registry.holder_name@1")
                .count(),
            1
        );
        assert_eq!(
            r.review.len(),
            1,
            "Acme Capital belongs to two investors: for review"
        );
        assert_eq!(r.review[0].candidates, ["inv:cik:2", "inv:cik:3"]);
        assert!(r
            .identities
            .iter()
            .any(|(k, inv, _)| k.starts_with("holder:BLACKROCK") && inv == "inv:cik:1"));
        assert!(
            !r.identities.iter().any(|(k, _, _)| k.contains("DOE")),
            "an individual in a group is never linked by name"
        );
    }

    #[test]
    fn a_reviewed_split_blocks_a_name_join() {
        let cs = vec![cand("cik:1", "BlackRock, Inc.", &["fund"], "2015-01-01")];
        let holders = vec![HolderName {
            name: "BlackRock Inc".into(),
            person_type: Some("HC".into()),
            accession: "0000000001-26-000001".into(),
            known_on: None,
        }];
        let split = vec![Correction::Split {
            a: "holder:BLACKROCK".into(),
            b: "cik:1".into(),
            proof: "0000000001-26-000001".into(),
        }];
        let r = assemble(&cs, &HashMap::new(), &HashMap::new(), &holders, &[], &split);
        assert!(r
            .links
            .iter()
            .all(|l| l.rule_id != "registry.holder_name@1"));
    }

    #[test]
    fn a_reviewed_link_merges_keeps_the_older_id_and_redirects_the_other() {
        let cs = vec![
            cand("cik:9", "Doe Jane Q", &["insider"], "2019-05-05"),
            cand("cik:3", "Doe Jane", &["insider"], "2014-02-02"),
            cand("cik:5", "Someone Else", &["insider"], "2015-01-01"),
        ];
        let fix = vec![
            Correction::Link {
                a: "cik:9".into(),
                b: "cik:3".into(),
                proof: "0001193125-24-012345".into(),
            },
            Correction::Link {
                a: "cik:9".into(),
                b: "cik:404".into(),
                proof: "0001193125-24-012345".into(),
            },
        ];
        let r = assemble(
            &cs,
            &names(&[("cik:9", &["Doe Jane Q"]), ("cik:3", &["Doe Jane"])]),
            &HashMap::new(),
            &[],
            &[],
            &fix,
        );
        assert_eq!(r.investors.len(), 2);
        assert!(r
            .investors
            .iter()
            .any(|i| i.id == "inv:cik:3" && i.filings == 6));
        assert_eq!(
            r.redirects,
            vec![(
                "inv:cik:9".to_string(),
                "inv:cik:3".to_string(),
                "correction",
                "0001193125-24-012345".to_string()
            )]
        );
        assert_eq!(r.corrections_applied, 1);
        assert_eq!(r.corrections_unmatched, ["link cik:9 cik:404"]);
        assert!(r.identities.iter().all(|(_, inv, _)| inv != "inv:cik:9"));
        let rv = r
            .links
            .iter()
            .find(|l| l.rule_id == "registry.correction@1")
            .unwrap();
        assert_eq!((rv.tier, rv.investor_id.as_str()), ('R', "inv:cik:3"));
        assert_eq!(
            r.aliases
                .iter()
                .filter(|a| a.investor_id == "inv:cik:3")
                .count(),
            2,
            "both names kept"
        );
    }

    #[test]
    fn former_names_become_aliases_with_dates() {
        let cs = vec![cand(
            "cik:1326801",
            "Meta Platforms, Inc.",
            &["insider", "holder"],
            "2015-01-01",
        )];
        let former = vec![(
            1326801,
            "Facebook Inc".to_string(),
            Some("2005-05-06".to_string()),
            Some("2021-10-27".to_string()),
        )];
        let r = assemble(&cs, &HashMap::new(), &HashMap::new(), &[], &former, &[]);
        let a = r
            .aliases
            .iter()
            .find(|a| a.source == "sec_former_name")
            .unwrap();
        assert_eq!(
            (a.name.as_str(), a.to_on.as_deref()),
            ("Facebook Inc", Some("2021-10-27"))
        );
    }

    fn two_blackrocks() -> Vec<CandidateRow> {
        vec![
            cand("cik:1", "BlackRock, Inc.", &["fund"], "2015-01-01"),
            cand("cik:2", "BlackRock Inc", &["holder"], "2016-01-01"),
            cand(
                "holder:BLACKROCK",
                "BlackRock Inc",
                &["holder"],
                "2017-01-01",
            ),
        ]
    }

    fn blackrock_holder() -> Vec<HolderName> {
        vec![HolderName {
            name: "BlackRock Inc".into(),
            person_type: Some("HC".into()),
            accession: "0000000001-26-000001".into(),
            known_on: None,
        }]
    }

    #[test]
    fn a_name_that_fits_two_investors_goes_to_review_with_its_filing() {
        let r = assemble(
            &two_blackrocks(),
            &HashMap::new(),
            &HashMap::new(),
            &blackrock_holder(),
            &[],
            &[],
        );
        assert_eq!(r.review.len(), 1);
        assert_eq!(r.review[0].identity_key, "holder:BLACKROCK");
        assert_eq!(r.review[0].candidates, ["inv:cik:1", "inv:cik:2"]);
        assert_eq!(
            r.review[0].evidence_accession.as_deref(),
            Some("0000000001-26-000001")
        );
    }

    #[test]
    fn a_reviewed_split_or_link_closes_the_question() {
        let one_split = [Correction::Split {
            a: "holder:BLACKROCK".into(),
            b: "cik:1".into(),
            proof: "0000000001-26-000001".into(),
        }];
        let r = assemble(
            &two_blackrocks(),
            &HashMap::new(),
            &HashMap::new(),
            &blackrock_holder(),
            &[],
            &one_split,
        );
        assert!(r.review.is_empty(), "one candidate left: nothing to choose");
        // The same split written the other way round counts too.
        let swapped = [Correction::Split {
            a: "cik:1".into(),
            b: "holder:BLACKROCK".into(),
            proof: "0000000001-26-000001".into(),
        }];
        assert!(split_pairs(&swapped).contains(&("holder:BLACKROCK".into(), "cik:1".into())));
        let linked = [Correction::Link {
            a: "holder:BLACKROCK".into(),
            b: "cik:2".into(),
            proof: "0000000001-26-000001".into(),
        }];
        let r = assemble(
            &two_blackrocks(),
            &HashMap::new(),
            &HashMap::new(),
            &blackrock_holder(),
            &[],
            &linked,
        );
        assert!(r.review.is_empty());
        assert_eq!(r.corrections_applied, 1);
    }

    #[test]
    fn a_link_for_a_notice_identity_waits_for_the_mentions() {
        let l = [Correction::Link {
            a: "f144:1:DOE JANE".into(),
            b: "cik:2".into(),
            proof: "0000000001-26-000001".into(),
        }];
        let m = mention_links(&l);
        assert_eq!(m["f144:1:DOE JANE"].0, "cik:2");
        let r = assemble(
            &two_blackrocks(),
            &HashMap::new(),
            &HashMap::new(),
            &[],
            &[],
            &l,
        );
        assert!(r.corrections_unmatched.is_empty());
        assert_eq!(r.corrections_applied, 1);
    }
}
