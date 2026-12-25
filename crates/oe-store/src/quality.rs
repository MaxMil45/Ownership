//! Registry quality tooling (Phase 2 P8, plan section 10, ADR 0013 addendum 7):
//!
//! * `parse_gold`: parses `registry/gold.tsv` (identity keys + human verdict:
//!   `same`, `different`, `unsure`, optional rule hint, proof and note).
//! * `draw_gold_sample`: deterministically samples pairs across tier-B automatic
//!   links, open tier-C review items, and unlinked same-name `cik:` pairs (at
//!   most one pair per name group of size 2..=20, excluding entity words) into a
//!   local worksheet under `data/`.
//! * `score_gold` / `score_gold_db`: measures precision per rule & tier, flags
//!   any wrong automatic (tier A/B) link (Gate 2 target: 0), measures tier-C
//!   suggestion acceptance rate per rule, and computes recall over true
//!   duplicates (`same`).
//! * `check_build_drift`: compares tier-A and tier-B rule counts against the
//!   previous `registry_build.summary` and flags jumps > 3x (or drops < 1/3x)
//!   so broken rules fail loudly before overwriting the registry.

use crate::db::{check_schema, StoreError};
use crate::registry::{is_entity_word, valid_proof, Correction};
use postgres::Client;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Default factor for [`check_build_drift`]: a rule with at least
/// [`DRIFT_MIN_BASE`] links in the previous build cannot more than triple or
/// fall below one third without `--allow-jump`.
pub const DRIFT_MAX_FACTOR: f64 = 3.0;
pub const DRIFT_MIN_BASE: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct DriftWarning {
    pub rule_id: String,
    pub tier: char,
    pub prev: usize,
    pub curr: usize,
}

impl DriftWarning {
    pub fn describe(&self) -> String {
        if self.curr == 0 {
            format!(
                "{} (tier {}): {} -> 0 (rule produced no links)",
                self.rule_id, self.tier, self.prev
            )
        } else {
            let ratio = self.curr as f64 / self.prev as f64;
            format!(
                "{} (tier {}): {} -> {} ({:.2}x)",
                self.rule_id, self.tier, self.prev, self.curr, ratio
            )
        }
    }
}

/// Parses `"<rule> (tier <T>): <count>"` lines from `registry_build.summary`
/// for automatic tiers (`A` and `B`) only; ignores tiers `R`/`S` (which move
/// whenever `corrections.tsv` is edited) and kind/alias lines.
pub fn parse_auto_rule_counts(summary: &str) -> BTreeMap<(String, char), usize> {
    let mut out = BTreeMap::new();
    for line in summary.lines() {
        let t = line.trim();
        let Some((left, right)) = t.rsplit_once(": ") else {
            continue;
        };
        let Ok(n) = right.trim().parse::<usize>() else {
            continue;
        };
        let Some(head) = left.strip_suffix(')') else {
            continue;
        };
        let Some((rule, tier_s)) = head.rsplit_once(" (tier ") else {
            continue;
        };
        let mut chars = tier_s.chars();
        let (Some(tier), None) = (chars.next(), chars.next()) else {
            continue;
        };
        if matches!(tier, 'A' | 'B') {
            out.insert((rule.to_string(), tier), n);
        }
    }
    out
}

/// Compares tier-A and tier-B rule counts between the previous and current
/// builds. Any rule whose new count exceeds `max(prev, min_base) * max_factor`
/// (catches small rules exploding) or — when `prev >= min_base` — drops below
/// `prev / max_factor` (including 0 when a rule disappeared) produces a
/// warning. Brand-new rules with no earlier count are not flagged.
pub fn check_build_drift(
    prev_summary: &str,
    curr_summary: &str,
    max_factor: f64,
    min_base: usize,
) -> Vec<DriftWarning> {
    let prev = parse_auto_rule_counts(prev_summary);
    let curr = parse_auto_rule_counts(curr_summary);
    let mut warnings = Vec::new();
    for ((rule, tier), p) in prev {
        let c = curr.get(&(rule.clone(), tier)).copied().unwrap_or(0);
        let ceiling = (p.max(min_base) as f64) * max_factor;
        let too_high = (c as f64) > ceiling;
        let too_low = p >= min_base && (c as f64) * max_factor < (p as f64);
        if too_high || too_low {
            warnings.push(DriftWarning {
                rule_id: rule,
                tier,
                prev: p,
                curr: c,
            });
        }
    }
    warnings
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoldVerdict {
    Same,
    Different,
    Unsure,
}

impl GoldVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            GoldVerdict::Same => "same",
            GoldVerdict::Different => "different",
            GoldVerdict::Unsure => "unsure",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldEntry {
    pub line: usize,
    pub identity_a: String,
    pub identity_b: String,
    pub verdict: GoldVerdict,
    pub rule_hint: String,
    pub proof: String,
    pub note: String,
}

/// Canonical unordered pair key so `(a, b)` and `(b, a)` always match.
pub fn pair_key(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

/// Parses `registry/gold.tsv`: tab-separated
/// `identity_a identity_b verdict [rule_hint] [proof] [note]`.
/// `#` comments, blank lines and the header row are ignored; CRLF is stripped.
/// Duplicate unordered pairs and invalid proofs are rejected.
pub fn parse_gold(text: &str) -> Result<Vec<GoldEntry>, String> {
    let mut out = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (n, raw) in text.lines().enumerate() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("identity_a\t") {
            continue;
        }
        let f: Vec<&str> = t.split('\t').map(str::trim).collect();
        let at = |what: &str| format!("registry/gold.tsv line {}: {what}", n + 1);
        if f.len() < 3 {
            return Err(at("needs identity_a, identity_b and verdict"));
        }
        let (a, b) = (f[0].to_string(), f[1].to_string());
        if a.is_empty() || b.is_empty() || a == b {
            return Err(at("two different non-empty identities"));
        }
        let verdict = match f[2] {
            "same" => GoldVerdict::Same,
            "different" => GoldVerdict::Different,
            "unsure" => GoldVerdict::Unsure,
            other => {
                return Err(at(&format!(
                    "verdict must be same, different or unsure (got {other:?})"
                )))
            }
        };
        let rule_hint = f.get(3).copied().unwrap_or("").to_string();
        let proof = f.get(4).copied().unwrap_or("").to_string();
        if !proof.is_empty() && !valid_proof(&proof) {
            return Err(at(
                "proof must be blank, an accession number, or an SEC / House Clerk / Bioguide address",
            ));
        }
        let note = f
            .get(5..)
            .map(|parts| {
                parts
                    .iter()
                    .copied()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        if !seen.insert(pair_key(&a, &b)) {
            return Err(at("duplicate pair in gold sample"));
        }
        out.push(GoldEntry {
            line: n + 1,
            identity_a: a,
            identity_b: b,
            verdict,
            rule_hint,
            proof,
            note,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairState {
    /// Both identities belong to the same investor in the current registry.
    Linked { tier: char, rule_id: String },
    /// Not linked, but paired by an open `review_item`.
    Suggested { rule_id: String },
    /// Present in the ledger/registry, neither linked nor suggested.
    Unlinked,
    /// At least one identity was not found in this database.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RulePrecision {
    pub rule_id: String,
    pub tier: char,
    pub true_pos: usize,
    pub false_pos: usize,
    pub unsure: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SuggestionStats {
    pub rule_id: String,
    pub accepted: usize,
    pub rejected: usize,
    pub unsure: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrongLink {
    pub identity_a: String,
    pub identity_b: String,
    pub rule_id: String,
    pub tier: char,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct QualityReport {
    pub total: usize,
    pub same: usize,
    pub different: usize,
    pub unsure: usize,
    pub missing: usize,
    /// Pairs that also appear in `registry/corrections.tsv` (reported apart
    /// because corrections score themselves).
    pub in_corrections: usize,
    pub by_rule: Vec<RulePrecision>,
    pub wrong_auto_links: Vec<WrongLink>,
    pub tier_c: Vec<SuggestionStats>,
    /// True duplicates (`same`, present, not in corrections) linked automatically (tier A/B).
    pub same_auto_linked: usize,
    /// True duplicates (`same`, present) linked by any tier (A/B/R).
    pub same_linked: usize,
    /// True duplicates (`same`, present) suggested at tier C.
    pub same_suggested: usize,
    /// Total present `same` pairs evaluated for recall.
    pub same_evaluated: usize,
    /// Total present `same` pairs excluding circular correction pairs.
    pub same_auto_evaluated: usize,
}

impl QualityReport {
    pub fn recall_linked(&self) -> Option<f64> {
        if self.same_evaluated > 0 {
            Some(self.same_linked as f64 / self.same_evaluated as f64)
        } else {
            None
        }
    }

    pub fn recall_auto(&self) -> Option<f64> {
        if self.same_auto_evaluated > 0 {
            Some(self.same_auto_linked as f64 / self.same_auto_evaluated as f64)
        } else {
            None
        }
    }

    pub fn recall_with_review(&self) -> Option<f64> {
        (self.same_evaluated > 0)
            .then(|| (self.same_linked + self.same_suggested) as f64 / self.same_evaluated as f64)
    }
}

/// Pure scorer over parsed gold entries, the current registry's resolved state
/// per unordered pair, and actions (`"link"` / `"split"`) already listed in
/// `registry/corrections.tsv`. A pair is treated as circular (self-scoring)
/// only when a reviewed `link` agrees with a `same` verdict; a failed `split`
/// whose pair is still linked at tier A/B is still reported in
/// `wrong_auto_links`.
pub fn score_gold(
    entries: &[GoldEntry],
    states: &HashMap<(String, String), PairState>,
    correction_actions: &HashMap<(String, String), &'static str>,
) -> QualityReport {
    let mut rep = QualityReport {
        total: entries.len(),
        ..Default::default()
    };
    let mut rule_map: BTreeMap<(char, String), RulePrecision> = BTreeMap::new();
    let mut sug_map: BTreeMap<String, SuggestionStats> = BTreeMap::new();

    for e in entries {
        match e.verdict {
            GoldVerdict::Same => rep.same += 1,
            GoldVerdict::Different => rep.different += 1,
            GoldVerdict::Unsure => rep.unsure += 1,
        }
        let pk = pair_key(&e.identity_a, &e.identity_b);
        let corr_action = correction_actions.get(&pk).copied();
        if corr_action.is_some() {
            rep.in_corrections += 1;
        }
        let circular_link = corr_action == Some("link") && e.verdict == GoldVerdict::Same;
        let state = states.get(&pk).cloned().unwrap_or(PairState::Missing);
        if state == PairState::Missing {
            rep.missing += 1;
            continue;
        }
        if e.verdict == GoldVerdict::Same {
            rep.same_evaluated += 1;
            if !circular_link {
                rep.same_auto_evaluated += 1;
            }
        }
        match state {
            PairState::Linked { tier, rule_id } => {
                if e.verdict == GoldVerdict::Same {
                    rep.same_linked += 1;
                    if !circular_link && matches!(tier, 'A' | 'B') {
                        rep.same_auto_linked += 1;
                    }
                }
                // Only exclude circular `link` + `same` pairs from automatic
                // precision; a `different` pair still linked at tier A/B
                // (even if listed as a `split`) is a genuine wrong auto link.
                if circular_link && matches!(tier, 'A' | 'B') {
                    continue;
                }
                let entry =
                    rule_map
                        .entry((tier, rule_id.clone()))
                        .or_insert_with(|| RulePrecision {
                            rule_id: rule_id.clone(),
                            tier,
                            ..Default::default()
                        });
                match e.verdict {
                    GoldVerdict::Same => entry.true_pos += 1,
                    GoldVerdict::Different => {
                        entry.false_pos += 1;
                        if matches!(tier, 'A' | 'B') {
                            rep.wrong_auto_links.push(WrongLink {
                                identity_a: e.identity_a.clone(),
                                identity_b: e.identity_b.clone(),
                                rule_id,
                                tier,
                                note: e.note.clone(),
                            });
                        }
                    }
                    GoldVerdict::Unsure => entry.unsure += 1,
                }
            }
            PairState::Suggested { rule_id } => {
                if e.verdict == GoldVerdict::Same {
                    rep.same_suggested += 1;
                }
                let entry = sug_map
                    .entry(rule_id.clone())
                    .or_insert_with(|| SuggestionStats {
                        rule_id,
                        ..Default::default()
                    });
                match e.verdict {
                    GoldVerdict::Same => entry.accepted += 1,
                    GoldVerdict::Different => entry.rejected += 1,
                    GoldVerdict::Unsure => entry.unsure += 1,
                }
            }
            PairState::Unlinked | PairState::Missing => {}
        }
    }
    rep.by_rule = rule_map.into_values().collect();
    rep.tier_c = sug_map.into_values().collect();
    rep
}

/// Rank of a link on a single identity when it has more than one link row:
/// reviewed `R` wins over `B` (filing-stated) over `A` (same CIK/Bioguide)
/// over `S` (stands alone).
fn own_link_rank(tier: char) -> u8 {
    match tier {
        'R' => 4,
        'B' => 3,
        'A' => 2,
        'S' => 1,
        _ => 0,
    }
}

/// Picks which link explains a pair `(a, b)` on one investor with `anchor`:
/// the non-anchor side's best link; if neither is the anchor, the weaker of
/// the two (`B` before `A` before `R`).
fn attribute_link(
    anchor: &str,
    a: &str,
    link_a: Option<&(char, String)>,
    b: &str,
    link_b: Option<&(char, String)>,
) -> (char, String) {
    let pick = if a == anchor {
        link_b.or(link_a)
    } else if b == anchor {
        link_a.or(link_b)
    } else {
        match (link_a, link_b) {
            (Some(la), Some(lb)) => {
                // Weakest automatic tier first: B < A < R.
                let strength = |t: char| match t {
                    'S' => 0,
                    'B' => 1,
                    'A' => 2,
                    'R' => 3,
                    _ => 0,
                };
                if strength(la.0) <= strength(lb.0) {
                    Some(la)
                } else {
                    Some(lb)
                }
            }
            (Some(l), None) | (None, Some(l)) => Some(l),
            (None, None) => None,
        }
    };
    pick.cloned()
        .unwrap_or(('S', "registry.identity@1".to_string()))
}

fn mention_company(key: &str) -> Option<(&'static str, i64)> {
    let mut p = key.splitn(3, ':');
    match (p.next(), p.next()) {
        (Some("f144"), Some(c)) => Some(("f144", c.parse().ok()?)),
        (Some("i408"), Some(c)) => Some(("i408", c.parse().ok()?)),
        _ => None,
    }
}

/// Evaluates `entries` against the PostgreSQL registry (`identity`,
/// `investor_link`, `review_item`, and `people_candidate`/filings for presence).
pub fn score_gold_db(
    client: &mut Client,
    entries: &[GoldEntry],
    corrections: &[Correction],
) -> Result<QualityReport, StoreError> {
    check_schema(client)?;
    let corr_actions: HashMap<(String, String), &'static str> = corrections
        .iter()
        .map(|c| {
            let (a, b) = c.identities();
            (pair_key(a, b), c.action())
        })
        .collect();
    if entries.is_empty() {
        return Ok(score_gold(entries, &HashMap::new(), &corr_actions));
    }

    let mut all_keys: Vec<String> = entries
        .iter()
        .flat_map(|e| [e.identity_a.clone(), e.identity_b.clone()])
        .collect();
    all_keys.sort();
    all_keys.dedup();

    // identity_key -> (investor_id, anchor)
    let mut id_to_inv: HashMap<String, (String, String)> = HashMap::new();
    for r in client.query(
        "SELECT i.identity_key, v.investor_id, v.anchor
         FROM identity i JOIN investor v USING (investor_id)
         WHERE i.identity_key = ANY($1)",
        &[&all_keys],
    )? {
        id_to_inv.insert(r.get(0), (r.get(1), r.get(2)));
    }

    // Best link per identity_key (tier R > B > A > S).
    let mut best_link: HashMap<String, (char, String)> = HashMap::new();
    for r in client.query(
        "SELECT identity_key, tier::text, rule_id FROM investor_link WHERE identity_key = ANY($1)",
        &[&all_keys],
    )? {
        let key: String = r.get(0);
        let tier_s: String = r.get(1);
        let tier = tier_s.chars().next().unwrap_or('S');
        let rule: String = r.get(2);
        let replace = best_link.get(&key).is_none_or(|(old_t, old_r)| {
            (own_link_rank(tier), &rule) > (own_link_rank(*old_t), old_r)
        });
        if replace {
            best_link.insert(key, (tier, rule));
        }
    }

    // Open review items whose identity_key is in the sample.
    let mut review_map: HashMap<String, Vec<(String, HashSet<String>)>> = HashMap::new();
    for r in client.query(
        "SELECT identity_key, rule_id, candidates
         FROM review_item WHERE status = 'open' AND identity_key = ANY($1)",
        &[&all_keys],
    )? {
        let key: String = r.get(0);
        let rule: String = r.get(1);
        let cands: HashSet<String> = r
            .get::<_, String>(2)
            .split(' ')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        review_map.entry(key).or_default().push((rule, cands));
    }

    // Presence check for keys not in `identity` or `review_item`: check
    // `people_candidate`, and for `f144:`/`i408:` verify the actual name key
    // exists at that company so mistyped keys count as Missing, not Unlinked.
    let mut present: HashSet<String> = id_to_inv.keys().chain(review_map.keys()).cloned().collect();
    for r in client.query(
        "SELECT candidate_key FROM people_candidate WHERE candidate_key = ANY($1)",
        &[&all_keys],
    )? {
        present.insert(r.get(0));
    }
    let f144_ciks: Vec<i64> = all_keys
        .iter()
        .filter(|k| !present.contains(*k))
        .filter_map(|k| {
            mention_company(k)
                .filter(|(s, _)| *s == "f144")
                .map(|(_, c)| c)
        })
        .collect();
    if !f144_ciks.is_empty() {
        for r in client.query(
            "SELECT DISTINCT issuer_cik, seller_name FROM form144_notice WHERE issuer_cik = ANY($1)",
            &[&f144_ciks],
        )? {
            let cik: i64 = r.get(0);
            let name: String = r.get(1);
            let nk = crate::registry::name_key(&name);
            if !nk.is_empty() {
                present.insert(format!("f144:{cik}:{nk}"));
            }
        }
    }
    let i408_ciks: Vec<i64> = all_keys
        .iter()
        .filter(|k| !present.contains(*k))
        .filter_map(|k| {
            mention_company(k)
                .filter(|(s, _)| *s == "i408")
                .map(|(_, c)| c)
        })
        .collect();
    if !i408_ciks.is_empty() {
        for r in client.query(
            "SELECT DISTINCT registrant_cik, person FROM trading_arrangement
             WHERE registrant_cik = ANY($1) AND person IS NOT NULL AND person <> ''",
            &[&i408_ciks],
        )? {
            let cik: i64 = r.get(0);
            let name: String = r.get(1);
            let nk = crate::registry::name_key(&name);
            if !nk.is_empty() {
                present.insert(format!("i408:{cik}:{nk}"));
            }
        }
    }

    let mut states: HashMap<(String, String), PairState> = HashMap::new();
    for e in entries {
        let a = &e.identity_a;
        let b = &e.identity_b;
        let pk = pair_key(a, b);
        let state = match (id_to_inv.get(a), id_to_inv.get(b)) {
            (Some((ia, anchor)), Some((ib, _))) if ia == ib => {
                let (tier, rule_id) =
                    attribute_link(anchor, a, best_link.get(a), b, best_link.get(b));
                PairState::Linked { tier, rule_id }
            }
            (inv_a, inv_b) => {
                let suggested = inv_b
                    .and_then(|(ib, _)| {
                        review_map
                            .get(a)?
                            .iter()
                            .find_map(|(rule, cands)| cands.contains(ib).then(|| rule.clone()))
                    })
                    .or_else(|| {
                        inv_a.and_then(|(ia, _)| {
                            review_map
                                .get(b)?
                                .iter()
                                .find_map(|(rule, cands)| cands.contains(ia).then(|| rule.clone()))
                        })
                    });
                if let Some(rule_id) = suggested {
                    PairState::Suggested { rule_id }
                } else if present.contains(a) && present.contains(b) {
                    PairState::Unlinked
                } else {
                    PairState::Missing
                }
            }
        };
        states.insert(pk, state);
    }
    Ok(score_gold(entries, &states, &corr_actions))
}

/// One row of the local review worksheet written by `oe registry-sample`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamplePair {
    pub stratum: String,
    pub rule_id: String,
    pub identity_a: String,
    pub name_a: String,
    pub identity_b: String,
    pub name_b: String,
    pub evidence_url: String,
}

/// Draws a deterministic stratified sample across tier-B automatic links, open
/// tier-C review items, and unlinked same-name person `cik:` pairs (at most
/// one pair per name group of size 2..=20, excluding entity words). Filters
/// out `exclude` (`gold.tsv` and `corrections.tsv`) in SQL before ranking so a
/// second draw with the same seed fills up to `per_rule` fresh pairs.
pub fn draw_gold_sample(
    client: &mut Client,
    per_rule: i64,
    seed: &str,
    exclude: &HashSet<(String, String)>,
) -> Result<Vec<SamplePair>, StoreError> {
    check_schema(client)?;
    let per_rule = per_rule.clamp(1, 500);
    let mut ex_a: Vec<String> = Vec::with_capacity(exclude.len());
    let mut ex_b: Vec<String> = Vec::with_capacity(exclude.len());
    for (a, b) in exclude {
        let (lo, hi) = pair_key(a, b);
        ex_a.push(lo);
        ex_b.push(hi);
    }
    let mut out: Vec<SamplePair> = Vec::new();
    let mut seen: HashSet<(String, String)> = exclude.clone();
    let mut accs: Vec<String> = Vec::new();

    // Stratum 1: Tier-B automatic links (up to per_rule non-excluded per rule).
    let b_rows = client.query(
        "SELECT rule_id, identity_key, anchor, display_name, evidence_accession, evidence_url
         FROM (
             SELECT l.rule_id, l.identity_key, v.anchor, v.display_name,
                    l.evidence_accession, l.evidence_url,
                    row_number() OVER (PARTITION BY l.rule_id ORDER BY md5($1 || '|' || l.identity_key || '|' || l.rule_id), l.identity_key) AS rn
             FROM investor_link l
             JOIN investor v USING (investor_id)
             WHERE l.tier = 'B' AND l.identity_key <> v.anchor
               AND NOT EXISTS (
                   SELECT 1 FROM unnest($3::text[], $4::text[]) AS ex(a, b)
                   WHERE ex.a = LEAST(l.identity_key, v.anchor)
                     AND ex.b = GREATEST(l.identity_key, v.anchor)
               )
         ) s
         WHERE rn <= $2
         ORDER BY rule_id, rn",
        &[&seed, &per_rule, &ex_a, &ex_b],
    )?;
    for r in &b_rows {
        let rule: String = r.get(0);
        let a: String = r.get(1);
        let b: String = r.get(2);
        let name_b: String = r.get(3);
        let acc: Option<String> = r.get(4);
        let url: Option<String> = r.get(5);
        if !seen.insert(pair_key(&a, &b)) {
            continue;
        }
        if let Some(a_acc) = &acc {
            accs.push(a_acc.clone());
        }
        out.push(SamplePair {
            stratum: "tier_b".into(),
            rule_id: rule,
            name_a: a.clone(),
            identity_a: a,
            identity_b: b,
            name_b,
            evidence_url: url.or(acc).unwrap_or_default(),
        });
    }

    // Stratum 2: Open Tier-C review items — expand candidates, drop excluded
    // pairs, pick the first surviving candidate per item, then take per_rule
    // per rule.
    let c_rows = client.query(
        "WITH expanded AS (
             SELECT ri.item_id, ri.rule_id, ri.identity_key, ri.evidence_accession,
                    v.anchor, v.display_name, cand.ord
             FROM review_item ri
             CROSS JOIN LATERAL unnest(string_to_array(ri.candidates, ' ')) WITH ORDINALITY AS cand(inv_id, ord)
             JOIN investor v ON v.investor_id = cand.inv_id
             WHERE ri.status = 'open' AND ri.candidates <> ''
               AND NOT EXISTS (
                   SELECT 1 FROM unnest($3::text[], $4::text[]) AS ex(a, b)
                   WHERE ex.a = LEAST(ri.identity_key, v.anchor)
                     AND ex.b = GREATEST(ri.identity_key, v.anchor)
               )
         ), first_per_item AS (
             SELECT DISTINCT ON (item_id) rule_id, identity_key, anchor, display_name, evidence_accession
             FROM expanded
             ORDER BY item_id, ord
         ), ranked AS (
             SELECT *,
                    row_number() OVER (PARTITION BY rule_id ORDER BY md5($1 || '|' || identity_key || '|' || rule_id), identity_key) AS rn
             FROM first_per_item
         )
         SELECT rule_id, identity_key, anchor, display_name, evidence_accession
         FROM ranked
         WHERE rn <= $2
         ORDER BY rule_id, rn",
        &[&seed, &per_rule, &ex_a, &ex_b],
    )?;
    for r in &c_rows {
        let rule: String = r.get(0);
        let a: String = r.get(1);
        let b: String = r.get(2);
        let name_b: String = r.get(3);
        let acc: Option<String> = r.get(4);
        if !seen.insert(pair_key(&a, &b)) {
            continue;
        }
        if let Some(a_acc) = &acc {
            accs.push(a_acc.clone());
        }
        out.push(SamplePair {
            stratum: "tier_c".into(),
            rule_id: rule,
            name_a: a.clone(),
            identity_a: a,
            identity_b: b,
            name_b,
            evidence_url: acc.unwrap_or_default(),
        });
    }

    // Stratum 3: Unlinked same-name person `cik:` pairs — deduplicate to one
    // key per (name, investor) first so merged CIKs never drop a group, filter
    // excluded pairs in SQL before ranking, then skip any remaining entity words.
    let raw_same = client.query(
        "WITH base AS (
             SELECT DISTINCT ON (skey, sub.investor_id)
                    sub.identity_key, sub.investor_id, sub.display_name, sub.skey
             FROM (
                 SELECT i.identity_key, i.investor_id, c.display_name,
                        array_to_string(ARRAY(SELECT unnest(string_to_array(c.display_tokens, ' ')) ORDER BY 1), ' ') AS skey
                 FROM identity i
                 JOIN people_candidate c ON c.candidate_key = i.identity_key
                 JOIN investor v USING (investor_id)
                 WHERE i.identity_key LIKE 'cik:%'
                   AND v.kind = 'person'
                   AND array_length(string_to_array(c.display_tokens, ' '), 1) >= 2
             ) sub
             ORDER BY sub.skey, sub.investor_id, md5($1 || '|' || sub.identity_key), sub.identity_key
         ), groups AS (
             SELECT skey FROM base
             GROUP BY skey
             HAVING count(*) BETWEEN 2 AND 20
         ), ranked AS (
             SELECT b.skey, b.identity_key, b.investor_id, b.display_name,
                    row_number() OVER (PARTITION BY b.skey ORDER BY md5($1 || '|' || b.identity_key), b.identity_key) AS rn
             FROM base b JOIN groups g USING (skey)
         )
         SELECT a.identity_key, a.display_name, b.identity_key, b.display_name, a.skey
         FROM ranked a
         JOIN ranked b ON a.skey = b.skey AND a.rn = 1 AND b.rn = 2
         WHERE NOT EXISTS (
             SELECT 1 FROM unnest($3::text[], $4::text[]) AS ex(a, b)
             WHERE ex.a = LEAST(a.identity_key, b.identity_key)
               AND ex.b = GREATEST(a.identity_key, b.identity_key)
         )
         ORDER BY md5($1 || '|' || a.skey), a.skey
         LIMIT $2",
        &[&seed, &(per_rule * 4), &ex_a, &ex_b],
    )?;
    let mut same_added = 0i64;
    for r in &raw_same {
        if same_added >= per_rule {
            break;
        }
        let a: String = r.get(0);
        let na: String = r.get(1);
        let b: String = r.get(2);
        let nb: String = r.get(3);
        let skey: String = r.get(4);
        if skey.split(' ').any(is_entity_word) {
            continue;
        }
        if !seen.insert(pair_key(&a, &b)) {
            continue;
        }
        out.push(SamplePair {
            stratum: "unlinked_same_name".into(),
            rule_id: "unlinked.same_name".into(),
            identity_a: a,
            name_a: na,
            identity_b: b,
            name_b: nb,
            evidence_url: String::new(),
        });
        same_added += 1;
    }

    // Resolve readable names for `holder:` / `bioguide:` subjects and SEC URLs
    // for accession proofs.
    let lookup_keys: Vec<String> = out
        .iter()
        .map(|p| p.identity_a.clone())
        .filter(|k| k.starts_with("holder:") || k.starts_with("bioguide:"))
        .collect();
    if !lookup_keys.is_empty() {
        let mut names: HashMap<String, String> = HashMap::new();
        for r in client.query(
            "SELECT candidate_key, display_name FROM people_candidate WHERE candidate_key = ANY($1)",
            &[&lookup_keys],
        )? {
            names.insert(r.get(0), r.get(1));
        }
        for p in &mut out {
            if let Some(n) = names.get(&p.identity_a) {
                p.name_a = n.clone();
            }
        }
    }
    if !accs.is_empty() {
        accs.sort();
        accs.dedup();
        let mut filers: HashMap<String, i64> = HashMap::new();
        for r in client.query(
            "SELECT accession, filer_cik FROM filing WHERE accession = ANY($1) AND filer_cik IS NOT NULL
             UNION ALL
             SELECT accession, filer_cik FROM f13_filing WHERE accession = ANY($1)",
            &[&accs],
        )? {
            filers.entry(r.get(0)).or_insert_with(|| r.get(1));
        }
        for p in &mut out {
            if !p.evidence_url.is_empty() && !p.evidence_url.starts_with("https://") {
                if let Some(cik) = filers
                    .get(&p.evidence_url)
                    .copied()
                    .or_else(|| p.evidence_url.get(..10).and_then(|s| s.parse().ok()))
                {
                    p.evidence_url =
                        oe_edgar::filing_folder_url(cik as u64, &p.evidence_url.replace('-', ""));
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_guard_checks_only_tier_a_and_b_rules() {
        let prev = "\
registry.same_cik@1 (tier A): 180000
registry.holder_name@1 (tier B): 5000
registry.f144_insider@1 (tier B): 10
registry.correction@1 (tier R): 25
registry.identity@1 (tier S): 500
kind person by insider_default: 140000
aliases from filed: 200000";
        let curr = "\
registry.same_cik@1 (tier A): 185000
registry.holder_name@1 (tier B): 16000
registry.f144_insider@1 (tier B): 90
registry.correction@1 (tier R): 200
registry.identity@1 (tier S): 50
kind person by insider_default: 140000";
        let w = check_build_drift(prev, curr, DRIFT_MAX_FACTOR, DRIFT_MIN_BASE);
        assert_eq!(
            w.len(),
            2,
            "holder_name (5000->16000) and f144_insider (10->90 > 20*3) both flagged; R/S ignored"
        );
        assert!(w
            .iter()
            .any(|x| x.rule_id == "registry.holder_name@1" && x.curr == 16000));
        assert!(w
            .iter()
            .any(|x| x.rule_id == "registry.f144_insider@1" && x.curr == 90));

        // A small rule (< 20) dropping to 0 is allowed, while a large rule (>= 20) dropping to 0 is caught.
        let dropped = "registry.same_cik@1 (tier A): 180000";
        let w2 = check_build_drift(prev, dropped, DRIFT_MAX_FACTOR, DRIFT_MIN_BASE);
        assert_eq!(w2.len(), 1);
        assert_eq!(
            (w2[0].rule_id.as_str(), w2[0].curr),
            ("registry.holder_name@1", 0)
        );
    }

    #[test]
    fn parse_gold_validates_verdicts_proofs_crlf_and_duplicates() {
        let text = "# comment\r\nidentity_a\tidentity_b\tverdict\trule_hint\tproof\tnote\r\n\
            cik:1\tholder:ACME\tsame\tregistry.holder_name@1\t0001193125-24-012345\tverified\twith tab\r\n\
            cik:2\tcik:3\tdifferent\tunlinked.same_name\t\tnot the same\r\n\
            bioguide:P000197\tcik:9\tunsure\tregistry.official_insider@1\thttps://bioguide.congress.gov/search/bio/P000197\tcheck\r\n";
        let g = parse_gold(text).unwrap();
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].verdict, GoldVerdict::Same);
        assert_eq!(g[0].note, "verified with tab");
        assert_eq!(g[1].verdict, GoldVerdict::Different);
        assert_eq!(g[2].verdict, GoldVerdict::Unsure);

        // Reversed duplicate is rejected.
        assert!(parse_gold("cik:1\tcik:2\tsame\ncik:2\tcik:1\tdifferent").is_err());
        // Bad verdict or bad proof rejected.
        assert!(parse_gold("cik:1\tcik:2\tmaybe").is_err());
        assert!(parse_gold("cik:1\tcik:2\tsame\trule\thttps://example.com/x\tnote").is_err());
        assert!(parse_gold("cik:1\tcik:1\tsame").is_err());
    }

    #[test]
    fn score_gold_computes_precision_recall_and_flags_wrong_auto_links() {
        let entries = parse_gold(
            "cik:1\tholder:A\tsame\tr\t\t\n\
             cik:2\tholder:B\tdifferent\tr\t\tfalse match\n\
             f144:1:JOHN SMITH\tcik:3\tsame\tr\t\t\n\
             f144:1:JANE DOE\tcik:4\tdifferent\tr\t\t\n\
             cik:5\tcik:6\tsame\tr\t\tmissed\n\
             cik:7\tcik:8\tsame\tr\t\treviewed\n\
             cik:9\tcik:10\tsame\tr\t\tnot in db\n",
        )
        .unwrap();
        let mut states = HashMap::new();
        states.insert(
            pair_key("cik:1", "holder:A"),
            PairState::Linked {
                tier: 'B',
                rule_id: "registry.holder_name@1".into(),
            },
        );
        states.insert(
            pair_key("cik:2", "holder:B"),
            PairState::Linked {
                tier: 'B',
                rule_id: "registry.holder_name@1".into(),
            },
        );
        states.insert(
            pair_key("f144:1:JOHN SMITH", "cik:3"),
            PairState::Suggested {
                rule_id: "registry.f144_near_name@1".into(),
            },
        );
        states.insert(
            pair_key("f144:1:JANE DOE", "cik:4"),
            PairState::Suggested {
                rule_id: "registry.f144_near_name@1".into(),
            },
        );
        states.insert(pair_key("cik:5", "cik:6"), PairState::Unlinked);
        states.insert(
            pair_key("cik:7", "cik:8"),
            PairState::Linked {
                tier: 'R',
                rule_id: "registry.correction@1".into(),
            },
        );
        let mut corr = HashMap::new();
        corr.insert(pair_key("cik:7", "cik:8"), "link");
        // A failed `split` on a `different` pair still linked at tier B must
        // NOT hide the wrong automatic link.
        corr.insert(pair_key("cik:2", "holder:B"), "split");

        let rep = score_gold(&entries, &states, &corr);
        assert_eq!(
            (rep.total, rep.same, rep.different, rep.missing),
            (7, 5, 2, 1)
        );
        assert_eq!(rep.in_corrections, 2);
        assert_eq!(rep.wrong_auto_links.len(), 1);
        assert_eq!(rep.wrong_auto_links[0].identity_b, "holder:B");
        assert_eq!(rep.tier_c.len(), 1);
        assert_eq!((rep.tier_c[0].accepted, rep.tier_c[0].rejected), (1, 1));
        // 4 present `same` pairs: 2 linked (1 auto + 1 reviewed), 1 suggested, 1 unlinked.
        assert_eq!(
            (rep.same_evaluated, rep.same_linked, rep.same_suggested),
            (4, 2, 1)
        );
        assert_eq!((rep.same_auto_evaluated, rep.same_auto_linked), (3, 1));
        assert!((rep.recall_linked().unwrap() - 0.5).abs() < 1e-9);
        assert!((rep.recall_with_review().unwrap() - 0.75).abs() < 1e-9);
    }

    #[test]
    fn repository_corrections_and_gold_files_parse_cleanly() {
        let corr_path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/corrections.tsv"
        );
        let corr_text = std::fs::read_to_string(corr_path)
            .unwrap_or_else(|e| panic!("could not read {corr_path}: {e}"));
        crate::registry::parse_correction_lines(&corr_text)
            .expect("registry/corrections.tsv invalid");

        let gold_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../registry/gold.tsv");
        let gold_text = std::fs::read_to_string(gold_path)
            .unwrap_or_else(|e| panic!("could not read {gold_path}: {e}"));
        parse_gold(&gold_text).expect("registry/gold.tsv invalid");
    }
}
