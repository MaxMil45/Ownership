//! The network of one investor or company (GET /v1/network): who sits on
//! whose board, who holds what, who files with whom, one or two hops out,
//! plus board interlocks (people who are directors or officers of several
//! companies).
//!
//! Every edge states one fact a filing states and carries a short reason and
//! the filing as evidence. People are joined only through the registry
//! (`identity`: SEC CIK, Form D / Form 144 links of tiers A, B and R); review-only
//! suggestions are never used. Rules:
//!
//! * Insider roles (`director`, `officer`, `ten_percent`, `other_insider`): the
//!   latest Form 3/4/5 of each owner at each company, within the last 3 years
//!   (`all_time` lifts the limit). The roles are the ones that latest filing ticks.
//! * `holds_13f`: the latest complete 13F quarter, shares of the company's
//!   common stock (no options), the manager's largest positions first.
//! * `holds_13dg`: the latest Schedule 13D/G of each reporting person at the
//!   company, of 5% or more; a filing under 5% (an exit) is left out unless
//!   `all_time`. Persons without a CIK join only through an exact name key
//!   the registry knows; individuals without a CIK are never listed.
//! * `form_d_related`: related persons of Form D filings within 5 years that
//!   the registry tied to an investor (`fd:` identities).
//! * `relationship:<kind>`: the registry's `investor_relationship` pairs.
//! * `congress_trade`: House members' periodic transaction reports that name
//!   the company's stock (spouse and dependent trades included, said so).
//!
//! Nothing here says one party controls another, or why a trade was made.

use crate::db::{check_schema, StoreError};
use crate::registry::{name_key, resolve_investor};
use postgres::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Years of filings counted as "current" (roles, 13D/G, House trades).
pub const ROLE_YEARS: i32 = 3;
/// Years of Form D filings counted as "current".
pub const FORM_D_YEARS: i32 = 5;
/// Months after which a director or officer role counts as "not current" for
/// interlocks (directors and officers file at least yearly).
pub const INTERLOCK_MONTHS: i32 = 18;
/// Edges kept in one answer, whatever the caps say.
pub const MAX_EDGES: usize = 400;

#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Neighbours kept for the centre.
    pub center: usize,
    /// New neighbours kept for each node of the second hop.
    pub hop: usize,
    /// Nodes in the answer.
    pub max_nodes: usize,
}

impl Limits {
    pub fn for_depth(depth: u8) -> Limits {
        Limits {
            center: if depth >= 2 { 25 } else { 40 },
            hop: 15,
            max_nodes: 120,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Center {
    /// An investor id, old id or identity key.
    Investor(String),
    Company(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetNode {
    /// `inv:...` for investors, `co:<cik>` for companies.
    pub id: String,
    /// person | fund | company | official
    pub kind: &'static str,
    pub label: String,
    pub ticker: Option<String>,
    pub cik: Option<i64>,
    /// A short line of what the edges shown say about the node.
    pub summary: String,
    /// 0 centre, 1 neighbour, 2 neighbour of a neighbour.
    pub depth: u8,
    /// Neighbours found but not shown (None: the node was not expanded).
    pub more: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetEdge {
    pub from: String,
    pub to: String,
    pub kind: String,
    pub label: String,
    /// Why the edge exists, in plain words.
    pub why: String,
    /// Latest date the filing evidence gives.
    pub on: Option<String>,
    /// Earliest date counted (roles: first filing in the window).
    pub since: Option<String>,
    pub accession: Option<String>,
    pub url: Option<String>,
    /// 0..1 for drawing.
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Network {
    pub center: String,
    pub depth: u8,
    pub all_time: bool,
    pub as_of: String,
    pub period_13f: Option<String>,
    pub nodes: Vec<NetNode>,
    pub edges: Vec<NetEdge>,
    /// Neighbours found at expanded nodes but not shown.
    pub truncated: usize,
    /// True if the node limit stopped the second hop.
    pub node_limit_hit: bool,
}

/// An edge found when asking about `from_node`, with what is needed to rank it.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub from_node: String,
    pub other: String,
    pub edge: NetEdge,
    pub class: u8,
    pub magnitude: f64,
}

pub const CLASS_ROLE: u8 = 0;
pub const CLASS_RELATIONSHIP: u8 = 1;
pub const CLASS_13DG: u8 = 2;
pub const CLASS_FORM_D: u8 = 3;
pub const CLASS_13F: u8 = 4;
pub const CLASS_CONGRESS: u8 = 5;
const CLASSES: u8 = 6;

/// Picks at most `cap` candidates, best first: every class takes turns
/// (insider roles take two per turn), each class best-ranked first, so a
/// company with fifty insiders still shows its largest holders. Returns the
/// kept candidates in rank order.
pub fn pick(cands: Vec<Candidate>, cap: usize) -> Vec<Candidate> {
    let mut by_class: Vec<Vec<Candidate>> = (0..CLASSES).map(|_| Vec::new()).collect();
    for c in cands {
        let i = (c.class as usize).min(by_class.len() - 1);
        by_class[i].push(c);
    }
    for v in &mut by_class {
        v.sort_by(|a, b| {
            b.magnitude
                .partial_cmp(&a.magnitude)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.edge.label.cmp(&b.edge.label))
                .then_with(|| a.other.cmp(&b.other))
        });
        v.reverse(); // pop() takes the best
    }
    let mut out = Vec::new();
    while out.len() < cap && by_class.iter().any(|v| !v.is_empty()) {
        for (class, v) in by_class.iter_mut().enumerate() {
            let take = if class == CLASS_ROLE as usize { 2 } else { 1 };
            for _ in 0..take {
                if out.len() >= cap {
                    break;
                }
                if let Some(c) = v.pop() {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Candidates grouped by the node at their other end, best group first.
pub type Groups = Vec<(String, Vec<Candidate>)>;

/// Groups candidates by the node at their other end, in the order of the best
/// candidate of each group (input must already be in rank order).
pub fn group_by_other(cands: Vec<Candidate>) -> Groups {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, Vec<Candidate>> = HashMap::new();
    for c in cands {
        if !map.contains_key(&c.other) {
            order.push(c.other.clone());
        }
        map.entry(c.other.clone()).or_default().push(c);
    }
    order
        .into_iter()
        .map(|o| {
            let v = map.remove(&o).unwrap_or_default();
            (o, v)
        })
        .collect()
}

/// The second hop: for each first-hop node (in order) its ranked groups; they
/// take turns adding new nodes until `room` nodes are added. A group whose
/// node is already in the graph adds only edges and costs no room. Returns
/// the chosen candidates and whether the room ran out.
pub fn spread(
    per_node: &[(String, Groups)],
    existing: &HashSet<String>,
    room: usize,
) -> (Vec<Candidate>, bool) {
    let mut chosen: Vec<Candidate> = Vec::new();
    let mut known: HashSet<String> = existing.clone();
    let mut added = 0usize;
    let mut full = false;
    // Edges to nodes already in the graph first.
    for (_, groups) in per_node {
        for (other, cands) in groups {
            if existing.contains(other) {
                chosen.extend(cands.iter().cloned());
            }
        }
    }
    let rounds = per_node.iter().map(|(_, g)| g.len()).max().unwrap_or(0);
    for round in 0..rounds {
        for (_, groups) in per_node {
            let Some((other, cands)) = groups.get(round) else {
                continue;
            };
            if existing.contains(other) {
                continue;
            }
            if known.contains(other) {
                chosen.extend(cands.iter().cloned());
                continue;
            }
            if added >= room {
                full = true;
                continue;
            }
            known.insert(other.clone());
            added += 1;
            chosen.extend(cands.iter().cloned());
        }
    }
    (chosen, full)
}

// ---------------------------------------------------------------------------
// Words

pub fn money(v: f64) -> String {
    let a = v.abs();
    let (n, s) = if a >= 1e12 {
        (v / 1e12, "T")
    } else if a >= 1e9 {
        (v / 1e9, "B")
    } else if a >= 1e6 {
        (v / 1e6, "M")
    } else if a >= 1e3 {
        (v / 1e3, "K")
    } else {
        (v, "")
    };
    if s.is_empty() {
        format!("${n:.0}")
    } else if n.abs() >= 100.0 {
        format!("${n:.0}{s}")
    } else {
        format!("${n:.1}{s}")
    }
}

/// The edge kind and label of one insider role (the boxes of the latest
/// Form 3/4/5 and the officer title as filed).
pub fn role_words(
    director: bool,
    officer: bool,
    ten: bool,
    other: bool,
    title: Option<&str>,
) -> (&'static str, String, f64) {
    let mut parts: Vec<String> = Vec::new();
    if officer {
        let t = title.map(str::trim).filter(|t| !t.is_empty());
        parts.push(t.unwrap_or("Officer").to_string());
    }
    if director {
        parts.push("Director".into());
    }
    if ten {
        parts.push("10% owner".into());
    }
    if other && parts.is_empty() {
        parts.push("Other insider".into());
    }
    if parts.is_empty() {
        parts.push("Insider".into());
    }
    let (kind, weight) = if officer {
        ("officer", 0.95)
    } else if director {
        ("director", 0.85)
    } else if ten {
        ("ten_percent", 0.65)
    } else {
        ("other_insider", 0.4)
    };
    (kind, parts.join(", "), weight)
}

/// Drawing weight (0..1) of a 13F position: the share of the company when
/// known (10% or more is full weight), else the value on a log scale.
pub fn weight_13f(percent: Option<f64>, value_usd: f64) -> f64 {
    match percent {
        Some(p) if p.is_finite() && p > 0.0 => (0.15 + 0.85 * (p / 10.0).min(1.0)).clamp(0.0, 1.0),
        _ => {
            let v = value_usd.max(1.0).log10();
            (0.1 + 0.6 * ((v - 6.0) / 5.0).clamp(0.0, 1.0)).clamp(0.0, 1.0)
        }
    }
}

fn dash_accession(a: &str) -> String {
    a.to_string()
}

fn folder_url(cik: i64, accession: &str) -> String {
    oe_edgar::filing_folder_url(cik as u64, &accession.replace('-', ""))
}

fn valid_day(s: &str) -> bool {
    s.len() == 10
        && s.char_indices().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        })
}

fn window_sql(col: &str, years: i32, all_time: bool, as_of: &str) -> String {
    if all_time {
        "TRUE".to_string()
    } else {
        format!("{col} >= (DATE '{as_of}' - interval '{years} years')")
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "joint_filer" => "Filed together",
        "group_member" => "13D/G group",
        "co_reporter" => "Co-reporter",
        "reports_for" => "13F parent of",
        _ => "Related",
    }
}

fn kind_why(kind: &str) -> &'static str {
    match kind {
        "joint_filer" => "Both are reporting owners of the same Form 3/4/5.",
        "group_member" => {
            "Both are persons of one Schedule 13D/G that ticks \"member of a group\" (box a)."
        }
        "co_reporter" => {
            "Both are persons of one Schedule 13D/G (a group or a parent and its subsidiaries)."
        }
        "reports_for" => {
            "The parent's 13F report includes the other manager's holdings, as the filing states."
        }
        _ => "The registry records a relationship between them.",
    }
}

// ---------------------------------------------------------------------------
// Fronts: the nodes whose neighbours are looked up

/// One `investor_relationship` row.
#[derive(Debug, Clone)]
pub struct RelRow {
    pub a: String,
    pub b: String,
    pub kind: String,
    pub accession: String,
    pub filings: i32,
    pub first: Option<String>,
    pub last: Option<String>,
    pub parent: Option<String>,
}

/// One pair and kind, the rows of all rules merged.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedRel {
    pub a: String,
    pub b: String,
    pub kind: String,
    /// The ends as drawn (parent first for `reports_for`).
    pub from: String,
    pub to: String,
    pub label: String,
    pub accession: String,
    pub filings: i32,
    pub first: Option<String>,
    pub last: Option<String>,
    pub parent: Option<String>,
    /// `reports_for` rows that name different parents.
    pub parent_conflict: bool,
}

/// Merges the rows of one pair and kind (several rules may state the same
/// relationship). For `reports_for`, the edge points from the parent to the
/// child only when every row names the same parent; otherwise it is drawn
/// without a parent ("13F family") rather than with a guessed one.
pub fn merge_relationships(rows: Vec<RelRow>) -> Vec<MergedRel> {
    let mut groups: BTreeMap<(String, String, String), Vec<RelRow>> = BTreeMap::new();
    for r in rows {
        groups
            .entry((r.a.clone(), r.b.clone(), r.kind.clone()))
            .or_default()
            .push(r);
    }
    groups
        .into_iter()
        .map(|((a, b, kind), rs)| {
            let parents: BTreeSet<&str> = rs.iter().filter_map(|r| r.parent.as_deref()).collect();
            let parent = if parents.len() == 1 {
                parents.iter().next().map(|p| p.to_string())
            } else {
                None
            };
            let conflict = kind == "reports_for" && parents.len() > 1;
            let best = rs
                .iter()
                .max_by(|x, y| {
                    x.last
                        .cmp(&y.last)
                        .then_with(|| x.accession.cmp(&y.accession))
                })
                .expect("a group has a row");
            let (from, to, label) = if kind == "reports_for" {
                match &parent {
                    Some(p) if *p == a => (a.clone(), b.clone(), "13F parent of".to_string()),
                    Some(_) => (b.clone(), a.clone(), "13F parent of".to_string()),
                    None => (a.clone(), b.clone(), "13F family".to_string()),
                }
            } else {
                (a.clone(), b.clone(), kind_label(&kind).to_string())
            };
            MergedRel {
                from,
                to,
                label,
                accession: best.accession.clone(),
                filings: rs.iter().map(|r| r.filings).max().unwrap_or(0),
                first: rs.iter().filter_map(|r| r.first.clone()).min(),
                last: rs.iter().filter_map(|r| r.last.clone()).max(),
                parent,
                parent_conflict: conflict,
                a,
                b,
                kind,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
struct InvFront {
    id: String,
    name: String,
    ciks: Vec<i64>,
    bioguides: Vec<String>,
    /// (company, name key) of the `fd:` identities.
    fd: Vec<(i64, String)>,
    holders: Vec<String>,
}

#[derive(Debug, Clone)]
enum Front {
    Investor(InvFront),
    Company(i64),
}

pub fn company_id(cik: i64) -> String {
    format!("co:{cik}")
}

fn load_inv_fronts(
    client: &mut Client,
    ids: &[String],
) -> Result<HashMap<String, InvFront>, StoreError> {
    let mut out: HashMap<String, InvFront> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    for r in client.query(
        "SELECT investor_id, display_name FROM investor WHERE investor_id = ANY($1)",
        &[&ids],
    )? {
        let id: String = r.get(0);
        out.insert(
            id.clone(),
            InvFront {
                id,
                name: r.get(1),
                ..InvFront::default()
            },
        );
    }
    for r in client.query(
        "SELECT investor_id, identity_key FROM identity WHERE investor_id = ANY($1)",
        &[&ids],
    )? {
        let id: String = r.get(0);
        let key: String = r.get(1);
        let Some(f) = out.get_mut(&id) else { continue };
        if let Some(c) = key.strip_prefix("cik:") {
            if let Ok(c) = c.parse() {
                f.ciks.push(c);
            }
        } else if let Some(b) = key.strip_prefix("bioguide:") {
            f.bioguides.push(b.to_string());
        } else if let Some(rest) = key.strip_prefix("fd:") {
            if let Some((c, nk)) = rest.split_once(':') {
                if let Ok(c) = c.parse() {
                    f.fd.push((c, nk.to_string()));
                }
            }
        } else if let Some(h) = key.strip_prefix("holder:") {
            f.holders.push(h.to_string());
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Sources

struct Ctx {
    all_time: bool,
    as_of: String,
    period: Option<String>,
    pool: usize,
}

/// An edge whose far end is not yet resolved to a node id.
struct Pending {
    from_node: String,
    other: Other,
    /// The edge with `from`/`to` set to the strings `"@front"` / `"@other"` for
    /// the ends to fill in (so the direction of the fact is kept).
    edge: NetEdge,
    class: u8,
    magnitude: f64,
}

enum Other {
    Company(i64),
    /// An identity key (`cik:N`, `holder:...`, `fd:C:NK`, `bioguide:X`).
    Identity(String),
    Investor(String),
}

const FRONT: &str = "@front";
const FAR: &str = "@other";

#[allow(clippy::too_many_arguments)]
fn edge(
    kind: &str,
    label: String,
    why: String,
    on: Option<String>,
    since: Option<String>,
    accession: Option<String>,
    url: Option<String>,
    weight: f64,
    front_is_from: bool,
) -> NetEdge {
    let (from, to) = if front_is_from {
        (FRONT.to_string(), FAR.to_string())
    } else {
        (FAR.to_string(), FRONT.to_string())
    };
    NetEdge {
        from,
        to,
        kind: kind.into(),
        label,
        why,
        on,
        since,
        accession,
        url,
        weight: weight.clamp(0.0, 1.0),
    }
}

struct RoleRow {
    owner_cik: i64,
    issuer_cik: i64,
    director: bool,
    officer: bool,
    ten: bool,
    other: bool,
    title: Option<String>,
    form: String,
    accession: String,
    filer_cik: i64,
    on: String,
    first_on: String,
    filings: i64,
}

fn role_rows(
    client: &mut Client,
    by_owner: bool,
    ids: &[i64],
    ctx: &Ctx,
) -> Result<Vec<RoleRow>, StoreError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let col = if by_owner {
        "r.owner_cik"
    } else {
        "i.issuer_cik"
    };
    let win = window_sql("f.accepted_at", ROLE_YEARS, ctx.all_time, &ctx.as_of);
    let sql = format!(
        "SELECT DISTINCT ON (r.owner_cik, i.issuer_cik)
                r.owner_cik, i.issuer_cik, r.is_director, r.is_officer, r.is_ten_percent_owner,
                r.is_other, r.officer_title, f.form_type, f.accession, f.filer_cik,
                (f.accepted_at AT TIME ZONE 'America/New_York')::date::text,
                (min(f.accepted_at) OVER (PARTITION BY r.owner_cik, i.issuer_cik)
                    AT TIME ZONE 'America/New_York')::date::text,
                count(*) OVER (PARTITION BY r.owner_cik, i.issuer_cik)
         FROM filing_owner_role r
         JOIN filing f USING (accession)
         JOIN ownership_issuer i USING (accession)
         WHERE {col} = ANY($1) AND {win}
         ORDER BY r.owner_cik, i.issuer_cik, f.accepted_at DESC"
    );
    Ok(client
        .query(&sql, &[&ids])?
        .iter()
        .map(|r| RoleRow {
            owner_cik: r.get(0),
            issuer_cik: r.get(1),
            director: r.get(2),
            officer: r.get(3),
            ten: r.get(4),
            other: r.get(5),
            title: r.get(6),
            form: r.get(7),
            accession: r.get(8),
            filer_cik: r.get(9),
            on: r.get(10),
            first_on: r.get(11),
            filings: r.get(12),
        })
        .collect())
}

/// `day` shifted back by `months` (`YYYY-MM-DD`, day clamped to 28).
pub fn months_before(day: &str, months: i32) -> String {
    let y: i32 = day[..4].parse().unwrap_or(0);
    let m: i32 = day[5..7].parse().unwrap_or(1);
    let d: i32 = day[8..10].parse().unwrap_or(1);
    let total = y * 12 + (m - 1) - months;
    format!(
        "{:04}-{:02}-{:02}",
        total.div_euclid(12),
        total.rem_euclid(12) + 1,
        d.min(28)
    )
}

fn role_edge(r: &RoleRow, front_is_person: bool, stale_before: &str) -> (NetEdge, f64) {
    let (kind, label, weight) =
        role_words(r.director, r.officer, r.ten, r.other, r.title.as_deref());
    let stale = r.on.as_str() < stale_before;
    let weight = if stale { weight * 0.5 } else { weight };
    let why = format!(
        "The latest Form {} ({}) ticks: {}. {} filing{} since {}.{}",
        r.form,
        r.on,
        label,
        r.filings,
        if r.filings == 1 { "" } else { "s" },
        r.first_on,
        if stale {
            " Nothing newer for this role in 18 months, so it may have ended."
        } else {
            ""
        }
    );
    (
        edge(
            kind,
            label,
            why,
            Some(r.on.clone()),
            Some(r.first_on.clone()),
            Some(dash_accession(&r.accession)),
            Some(folder_url(r.filer_cik, &r.accession)),
            weight,
            front_is_person,
        ),
        weight,
    )
}

fn pct_text(p: f64) -> String {
    if p >= 10.0 {
        format!("{p:.0}%")
    } else {
        format!("{p:.1}%")
    }
}

#[allow(clippy::type_complexity)]
fn f13_rows(
    client: &mut Client,
    by_manager: bool,
    ids: &[i64],
    ctx: &Ctx,
) -> Result<Vec<(i64, i64, f64, f64, String, String, i64, Option<f64>)>, StoreError> {
    let Some(period) = ctx.period.as_deref() else {
        return Ok(Vec::new());
    };
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let (filter, part) = if by_manager {
        ("p.filer_cik", "filer_cik")
    } else {
        ("p.issuer_cik", "issuer_cik")
    };
    let sql = format!(
        "WITH g AS (
            SELECT p.filer_cik, p.issuer_cik, sum(p.value_usd) AS v, sum(p.shares) AS s,
                   max(p.accession) AS acc, max(p.filed_on)::text AS fo
            FROM f13_position p
            WHERE {filter} = ANY($1) AND p.period = $2::text::date AND p.issuer_cik IS NOT NULL
              AND p.put_call IS NULL AND p.share_type = 'SH' AND NOT p.shares_suspect
            GROUP BY 1, 2),
         r AS (
            SELECT g.*, row_number() OVER (PARTITION BY {part} ORDER BY v DESC) AS rn,
                   count(*) OVER (PARTITION BY {part}) AS n
            FROM g)
         SELECT r.filer_cik, r.issuer_cik, r.v, r.s, r.acc, r.fo, r.n, sh.shares
         FROM r LEFT JOIN issuer_shares sh
           ON sh.issuer_cik = r.issuer_cik AND sh.period = $2::text::date
         WHERE r.rn <= $3
         ORDER BY r.v DESC"
    );
    let pool = ctx.pool as i64;
    Ok(client
        .query(&sql, &[&ids, &period, &pool])?
        .iter()
        .map(|r| {
            let shares: f64 = r.get(3);
            let outstanding: Option<f64> = r.get(7);
            let pct = outstanding
                .filter(|o| *o > 0.0)
                .map(|o| shares / o * 100.0)
                .filter(|p| *p <= 100.0);
            (
                r.get::<_, i64>(0),
                r.get::<_, i64>(1),
                r.get::<_, f64>(2),
                shares,
                r.get::<_, String>(4),
                r.get::<_, String>(5),
                r.get::<_, i64>(6),
                pct,
            )
        })
        .collect())
}

struct StakeRow {
    cik: Option<i64>,
    name: String,
    issuer_cik: i64,
    percent: Option<f64>,
    shares: Option<f64>,
    schedule: String,
    submission: String,
    event: Option<String>,
    accession: String,
    filer_cik: i64,
    filed_on: String,
    person_type: Option<String>,
}

/// The latest filing of each reporting person at each issuer, matching either
/// by person CIK / name (`who`) or by issuer.
fn stake_rows(
    client: &mut Client,
    condition: &str,
    params: &[&(dyn postgres::types::ToSql + Sync)],
    ctx: &Ctx,
) -> Result<Vec<StakeRow>, StoreError> {
    let win = window_sql("f.accepted_at", ROLE_YEARS, ctx.all_time, &ctx.as_of);
    let sql = format!(
        "SELECT DISTINCT ON (COALESCE(p.cik::text, 'n' || p.name), s.issuer_cik)
                p.cik, p.name, s.issuer_cik, p.percent_of_class::float8, p.aggregate_shares::float8,
                s.schedule::text, s.submission_type, s.event_date::text, f.accession, f.filer_cik,
                (f.accepted_at AT TIME ZONE 'America/New_York')::date::text, p.person_type
         FROM schedule13_person p
         JOIN schedule13_filing s USING (accession)
         JOIN filing f USING (accession)
         WHERE {condition} AND {win}
         ORDER BY COALESCE(p.cik::text, 'n' || p.name), s.issuer_cik, f.accepted_at DESC"
    );
    Ok(client
        .query(&sql, params)?
        .iter()
        .map(|r| StakeRow {
            cik: r.get(0),
            name: r.get(1),
            issuer_cik: r.get(2),
            percent: r.get(3),
            shares: r.get(4),
            schedule: r.get(5),
            submission: r.get(6),
            event: r.get(7),
            accession: r.get(8),
            filer_cik: r.get(9),
            filed_on: r.get(10),
            person_type: r.get(11),
        })
        .collect())
}

fn stake_edge(s: &StakeRow, front_is_holder: bool) -> Option<(NetEdge, f64)> {
    let exited = s.percent.is_some_and(|p| p < 5.0);
    let kind_word = if s.schedule == "D" { "13D" } else { "13G" };
    let mut label = match s.percent {
        Some(p) => format!("{} ({kind_word})", pct_text(p)),
        None => format!("stake ({kind_word})"),
    };
    if exited {
        label = format!("exited, {label}");
    }
    let on = s.event.clone().unwrap_or_else(|| s.filed_on.clone());
    let why = format!(
        "The latest Schedule {kind_word} of this reporting person for the company ({}, filed {}) {}.",
        s.submission,
        s.filed_on,
        match (s.percent, s.shares) {
            (Some(p), Some(sh)) => format!("reports {p:.1}% of the class ({sh:.0} shares)"),
            (Some(p), None) => format!("reports {p:.1}% of the class"),
            _ => "reports a stake".to_string(),
        }
    );
    let weight = if exited {
        0.2
    } else {
        0.35 + 0.65 * (s.percent.unwrap_or(5.0) / 25.0).min(1.0)
    };
    Some((
        edge(
            "holds_13dg",
            label,
            why,
            Some(on),
            None,
            Some(s.accession.clone()),
            Some(folder_url(s.filer_cik, &s.accession)),
            weight,
            front_is_holder,
        ),
        s.percent.unwrap_or(5.0),
    ))
}

struct FdRow {
    accession: String,
    issuer_cik: i64,
    filed_on: String,
    name: String,
    relationships: Vec<String>,
}

fn form_d_rows(
    client: &mut Client,
    companies: &[i64],
    ctx: &Ctx,
) -> Result<Vec<FdRow>, StoreError> {
    if companies.is_empty() {
        return Ok(Vec::new());
    }
    let win = window_sql("f.filed_on", FORM_D_YEARS, ctx.all_time, &ctx.as_of);
    let sql = format!(
        "SELECT f.accession, f.issuer_cik, f.filed_on::text, p.name, p.relationships
         FROM form_d_filing f JOIN form_d_related_person p USING (accession)
         WHERE f.issuer_cik = ANY($1) AND {win}
         ORDER BY f.filed_on DESC, f.accession DESC"
    );
    Ok(client
        .query(&sql, &[&companies])?
        .iter()
        .map(|r| FdRow {
            accession: r.get(0),
            issuer_cik: r.get(1),
            filed_on: r.get(2),
            name: r.get(3),
            relationships: r.get(4),
        })
        .collect())
}

fn form_d_edge(r: &FdRow, front_is_person: bool) -> NetEdge {
    let rel = if r.relationships.is_empty() {
        "related person".to_string()
    } else {
        r.relationships.join(", ")
    };
    edge(
        "form_d_related",
        format!("Form D: {rel}"),
        format!(
            "Named as {rel} in a Form D filed {} for a private offering by the company; the registry tied this name to the person through an exact name match at the company, which files Forms 3/4/5.",
            r.filed_on
        ),
        Some(r.filed_on.clone()),
        None,
        None,
        Some(folder_url(r.issuer_cik, &r.accession)),
        0.35,
        front_is_person,
    )
}

#[allow(clippy::type_complexity)]
fn congress_rows(
    client: &mut Client,
    by_member: bool,
    ids: &[String],
    companies: &[i64],
    ctx: &Ctx,
) -> Result<Vec<(String, i64, i64, i64, i64, i64, String, String, String)>, StoreError> {
    let win = window_sql("t.tx_date", ROLE_YEARS, ctx.all_time, &ctx.as_of);
    let cond = if by_member {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        "l.bioguide_id = ANY($1)"
    } else {
        if companies.is_empty() {
            return Ok(Vec::new());
        }
        "t.issuer_cik = ANY($1)"
    };
    let sql = format!(
        "SELECT l.bioguide_id, t.issuer_cik, count(*), count(*) FILTER (WHERE t.tx_type = 'P'),
                count(*) FILTER (WHERE t.tx_type LIKE 'S%'), count(*) FILTER (WHERE t.owner IS NOT NULL),
                count(*) FILTER (WHERE t.tx_type = 'E'),
                COALESCE(max(t.tx_date)::text, ''), COALESCE(min(t.tx_date)::text, ''),
                (array_agg(r.source_url ORDER BY t.tx_date DESC NULLS LAST))[1]
         FROM house_transaction t
         JOIN house_report_link l USING (doc_id)
         JOIN house_report r USING (doc_id)
         WHERE {cond} AND l.bioguide_id IS NOT NULL AND t.issuer_cik IS NOT NULL AND {win}
         GROUP BY l.bioguide_id, t.issuer_cik
         ORDER BY count(*) DESC
         LIMIT 400"
    );
    let rows = if by_member {
        client.query(&sql, &[&ids])?
    } else {
        client.query(&sql, &[&companies])?
    };
    Ok(rows
        .iter()
        .map(|r| {
            (
                r.get::<_, String>(0),
                r.get::<_, i64>(1),
                r.get::<_, i64>(2),
                r.get::<_, i64>(3),
                r.get::<_, i64>(4),
                r.get::<_, i64>(5),
                r.get::<_, String>(7),
                r.get::<_, String>(8),
                r.get::<_, String>(9),
            )
        })
        .collect())
}

/// Candidates (not yet resolved to node ids) for a batch of fronts.
fn fetch_pending(
    client: &mut Client,
    fronts: &[Front],
    ctx: &Ctx,
    totals: &mut HashMap<String, usize>,
) -> Result<Vec<Pending>, StoreError> {
    let mut out: Vec<Pending> = Vec::new();
    let inv: Vec<&InvFront> = fronts
        .iter()
        .filter_map(|f| match f {
            Front::Investor(i) => Some(i),
            _ => None,
        })
        .collect();
    let comps: Vec<i64> = fronts
        .iter()
        .filter_map(|f| match f {
            Front::Company(c) => Some(*c),
            _ => None,
        })
        .collect();
    let mut cik_owner: HashMap<i64, &str> = HashMap::new();
    for f in &inv {
        for c in &f.ciks {
            cik_owner.insert(*c, &f.id);
        }
    }
    let all_ciks: Vec<i64> = cik_owner.keys().copied().collect();
    let mut bump = |node: &str, n: usize| {
        *totals.entry(node.to_string()).or_default() += n;
    };

    let stale_before = months_before(&ctx.as_of, INTERLOCK_MONTHS);
    // Insider roles, person side.
    for r in role_rows(client, true, &all_ciks, ctx)? {
        let Some(front) = cik_owner.get(&r.owner_cik) else {
            continue;
        };
        let (e, mag) = role_edge(&r, true, &stale_before);
        bump(front, 1);
        out.push(Pending {
            from_node: (*front).to_string(),
            other: Other::Company(r.issuer_cik),
            edge: e,
            class: CLASS_ROLE,
            magnitude: mag + (r.filings as f64).min(100.0) / 1000.0,
        });
    }
    // Insider roles, company side.
    for r in role_rows(client, false, &comps, ctx)? {
        let (e, mag) = role_edge(&r, true, &stale_before);
        let node = company_id(r.issuer_cik);
        bump(&node, 1);
        out.push(Pending {
            from_node: node,
            other: Other::Identity(format!("cik:{}", r.owner_cik)),
            edge: NetEdge {
                // the person is the "from" end
                from: FAR.into(),
                to: FRONT.into(),
                ..e
            },
            class: CLASS_ROLE,
            magnitude: mag + (r.filings as f64).min(100.0) / 1000.0,
        });
    }

    // 13F: manager side then company side.
    let mk13f = |filer: i64,
                 _issuer: i64,
                 value: f64,
                 acc: &str,
                 filed: &str,
                 pct: Option<f64>,
                 period: &str,
                 front_is_manager: bool| {
        let mut label = money(value);
        if let Some(p) = pct {
            label = format!("{label} · {} of shares", pct_text(p));
        }
        label = format!("{label} (13F {})", &period[..period.len().min(7)]);
        let why = format!(
            "The manager's 13F for the quarter ended {period} (filed {filed}) lists {} of the company's common stock{}.",
            money(value),
            pct.map(|p| format!(", about {} of its shares outstanding", pct_text(p)))
                .unwrap_or_default()
        );
        edge(
            "holds_13f",
            label,
            why,
            Some(filed.to_string()),
            None,
            Some(acc.to_string()),
            Some(folder_url(filer, acc)),
            weight_13f(pct, value),
            front_is_manager,
        )
    };
    let period = ctx.period.clone().unwrap_or_default();
    let mgr_ciks: Vec<i64> = all_ciks.clone();
    let mut counted: HashSet<(String, i64)> = HashSet::new();
    for (filer, issuer, value, _shares, acc, filed, n, pct) in
        f13_rows(client, true, &mgr_ciks, ctx)?
    {
        let Some(front) = cik_owner.get(&filer) else {
            continue;
        };
        if counted.insert(((*front).to_string(), filer)) {
            bump(front, n as usize);
        }
        let e = mk13f(filer, issuer, value, &acc, &filed, pct, &period, true);
        let w = e.weight;
        out.push(Pending {
            from_node: (*front).to_string(),
            other: Other::Company(issuer),
            edge: e,
            class: CLASS_13F,
            magnitude: value + w,
        });
    }
    let mut counted_co: HashSet<i64> = HashSet::new();
    for (filer, issuer, value, _shares, acc, filed, n, pct) in f13_rows(client, false, &comps, ctx)?
    {
        let node = company_id(issuer);
        if counted_co.insert(issuer) {
            bump(&node, n as usize);
        }
        let e = mk13f(filer, issuer, value, &acc, &filed, pct, &period, false);
        let w = e.weight;
        out.push(Pending {
            from_node: node,
            other: Other::Identity(format!("cik:{filer}")),
            edge: NetEdge {
                from: FAR.into(),
                to: FRONT.into(),
                ..e
            },
            class: CLASS_13F,
            magnitude: value + w,
        });
    }

    // 13D/G, person side by CIK; by exact name for holders without CIK.
    if !all_ciks.is_empty() {
        let rows = stake_rows(client, "p.cik = ANY($1)", &[&all_ciks], ctx)?;
        for s in rows {
            let (Some(c), true) = (s.cik, true) else {
                continue;
            };
            let Some(front) = cik_owner.get(&c) else {
                continue;
            };
            if !ctx.all_time && s.percent.is_some_and(|p| p < 5.0) {
                continue;
            }
            let Some((e, mag)) = stake_edge(&s, true) else {
                continue;
            };
            bump(front, 1);
            out.push(Pending {
                from_node: (*front).to_string(),
                other: Other::Company(s.issuer_cik),
                edge: e,
                class: CLASS_13DG,
                magnitude: mag,
            });
        }
    }
    {
        let mut names: Vec<String> = Vec::new();
        let mut holder_owner: HashMap<String, &str> = HashMap::new();
        for f in &inv {
            for h in &f.holders {
                holder_owner.insert(h.clone(), &f.id);
            }
            if !f.holders.is_empty() {
                names.push(f.name.clone());
            }
        }
        if !names.is_empty() {
            // Names as filed that carry one of the investor's keys.
            let mut aliases: Vec<String> = client
                .query(
                    "SELECT DISTINCT name FROM investor_alias WHERE investor_id = ANY($1) LIMIT 400",
                    &[&inv.iter().filter(|f| !f.holders.is_empty()).map(|f| f.id.clone()).collect::<Vec<_>>()],
                )?
                .iter()
                .map(|r| r.get(0))
                .collect();
            aliases.extend(names);
            aliases.sort();
            aliases.dedup();
            let rows = stake_rows(
                client,
                "p.cik IS NULL AND p.name = ANY($1)",
                &[&aliases],
                ctx,
            )?;
            for s in rows {
                if s.person_type.as_deref() == Some("IN") {
                    continue;
                }
                let key = name_key(&s.name);
                let Some(front) = holder_owner.get(&key) else {
                    continue;
                };
                if !ctx.all_time && s.percent.is_some_and(|p| p < 5.0) {
                    continue;
                }
                let Some((e, mag)) = stake_edge(&s, true) else {
                    continue;
                };
                bump(front, 1);
                out.push(Pending {
                    from_node: (*front).to_string(),
                    other: Other::Company(s.issuer_cik),
                    edge: e,
                    class: CLASS_13DG,
                    magnitude: mag,
                });
            }
        }
    }
    // 13D/G, company side.
    if !comps.is_empty() {
        let rows = stake_rows(client, "s.issuer_cik = ANY($1)", &[&comps], ctx)?;
        for s in rows {
            if s.cik.is_none() && s.person_type.as_deref() == Some("IN") {
                continue;
            }
            if !ctx.all_time && s.percent.is_some_and(|p| p < 5.0) {
                continue;
            }
            let Some((e, mag)) = stake_edge(&s, true) else {
                continue;
            };
            let node = company_id(s.issuer_cik);
            let other = match s.cik {
                Some(c) => Other::Identity(format!("cik:{c}")),
                None => Other::Identity(format!("holder:{}", name_key(&s.name))),
            };
            bump(&node, 1);
            out.push(Pending {
                from_node: node,
                other,
                edge: NetEdge {
                    from: FAR.into(),
                    to: FRONT.into(),
                    ..e
                },
                class: CLASS_13DG,
                magnitude: mag,
            });
        }
    }

    // Form D, person side.
    {
        let companies: Vec<i64> = inv
            .iter()
            .flat_map(|f| f.fd.iter().map(|(c, _)| *c))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut by_key: HashMap<String, &str> = HashMap::new();
        for f in &inv {
            for (c, nk) in &f.fd {
                by_key.insert(format!("{c}:{nk}"), &f.id);
            }
        }
        let mut seen: HashSet<(String, i64)> = HashSet::new();
        for r in form_d_rows(client, &companies, ctx)? {
            let k = format!("{}:{}", r.issuer_cik, name_key(&r.name));
            let Some(front) = by_key.get(&k) else {
                continue;
            };
            if !seen.insert(((*front).to_string(), r.issuer_cik)) {
                continue;
            }
            bump(front, 1);
            out.push(Pending {
                from_node: (*front).to_string(),
                other: Other::Company(r.issuer_cik),
                edge: form_d_edge(&r, true),
                class: CLASS_FORM_D,
                magnitude: 0.35,
            });
        }
        // Company side.
        let mut seen: HashSet<(i64, String)> = HashSet::new();
        for r in form_d_rows(client, &comps, ctx)? {
            let nk = name_key(&r.name);
            if nk.is_empty() || !seen.insert((r.issuer_cik, nk.clone())) {
                continue;
            }
            let node = company_id(r.issuer_cik);
            bump(&node, 1);
            let e = form_d_edge(&r, true);
            out.push(Pending {
                from_node: node,
                other: Other::Identity(format!("fd:{}:{nk}", r.issuer_cik)),
                edge: NetEdge {
                    from: FAR.into(),
                    to: FRONT.into(),
                    ..e
                },
                class: CLASS_FORM_D,
                magnitude: 0.35,
            });
        }
    }

    // Registry relationships.
    if !inv.is_empty() {
        let ids: Vec<String> = inv.iter().map(|f| f.id.clone()).collect();
        let pool = ctx.pool as i64;
        let rows = client.query(
            "SELECT from_investor, to_investor, kind, evidence_accession, filings,
                    first_on::text, last_on::text, parent
             FROM investor_relationship
             WHERE from_investor = ANY($1) OR to_investor = ANY($1)
             ORDER BY filings DESC, last_on DESC NULLS LAST
             LIMIT $2",
            &[&ids, &(pool * ids.len() as i64)],
        )?;
        let raw: Vec<RelRow> = rows
            .iter()
            .map(|r| RelRow {
                a: r.get(0),
                b: r.get(1),
                kind: r.get(2),
                accession: r.get(3),
                filings: r.get(4),
                first: r.get(5),
                last: r.get(6),
                parent: r.get(7),
            })
            .collect();
        for m in merge_relationships(raw) {
            // A relationship between two fronts is found from both ends.
            for (front, far) in [(&m.a, &m.b), (&m.b, &m.a)] {
                if !ids.contains(front) {
                    continue;
                }
                let why = format!(
                    "{} {} filing{} between {} and {}; latest evidence accession {}.{}",
                    kind_why(&m.kind),
                    m.filings,
                    if m.filings == 1 { "" } else { "s" },
                    m.first.as_deref().unwrap_or("?"),
                    m.last.as_deref().unwrap_or("?"),
                    m.accession,
                    if m.parent_conflict {
                        " The filings do not agree on which of the two is the parent."
                    } else {
                        ""
                    }
                );
                bump(front, 1);
                out.push(Pending {
                    from_node: front.clone(),
                    other: Other::Investor(far.clone()),
                    edge: NetEdge {
                        from: m.from.clone(),
                        to: m.to.clone(),
                        kind: format!("relationship:{}", m.kind),
                        label: m.label.clone(),
                        why,
                        on: m.last.clone(),
                        since: m.first.clone(),
                        accession: Some(m.accession.clone()),
                        url: None,
                        weight: 0.3 + (m.filings as f64 / 20.0).min(0.6),
                    },
                    class: CLASS_RELATIONSHIP,
                    magnitude: m.filings as f64,
                });
            }
        }
    }

    // Congress: member side, company side.
    let mk_congress = |bio: &str,
                       _issuer: i64,
                       n: i64,
                       buys: i64,
                       sales: i64,
                       others: i64,
                       last: &str,
                       first: &str,
                       url: &str,
                       member_is_front: bool|
     -> (NetEdge, f64) {
        let _ = bio;
        let mut parts = Vec::new();
        if buys > 0 {
            parts.push(format!("{buys} buy{}", if buys == 1 { "" } else { "s" }));
        }
        if sales > 0 {
            parts.push(format!("{sales} sale{}", if sales == 1 { "" } else { "s" }));
        }
        let label = format!(
            "{n} trade{} ({}), last {last}",
            if n == 1 { "" } else { "s" },
            if parts.is_empty() {
                "exchanges".to_string()
            } else {
                parts.join(", ")
            }
        );
        let extra = if others > 0 {
            format!(" {others} of them by a spouse, joint account or dependent child, as the report marks.")
        } else {
            String::new()
        };
        let why = format!(
            "House periodic transaction reports name this company's stock {n} time{} between {first} and {last}.{extra} A report is not proof of why a trade was made.",
            if n == 1 { "" } else { "s" },
        );
        let e = edge(
            "congress_trade",
            label,
            why,
            Some(last.to_string()),
            Some(first.to_string()),
            None,
            (!url.is_empty()).then(|| url.to_string()),
            0.25 + 0.5 * ((n as f64).ln_1p() / 4.0).min(1.0),
            member_is_front,
        );
        (e, n as f64)
    };
    {
        let member_ids: Vec<String> = inv.iter().flat_map(|f| f.bioguides.clone()).collect();
        let mut by_bio: HashMap<String, &str> = HashMap::new();
        for f in &inv {
            for b in &f.bioguides {
                by_bio.insert(b.clone(), &f.id);
            }
        }
        for (bio, issuer, n, buys, sales, others, last, first, url) in
            congress_rows(client, true, &member_ids, &[], ctx)?
        {
            let Some(front) = by_bio.get(&bio) else {
                continue;
            };
            let (e, mag) = mk_congress(
                &bio, issuer, n, buys, sales, others, &last, &first, &url, true,
            );
            bump(front, 1);
            out.push(Pending {
                from_node: (*front).to_string(),
                other: Other::Company(issuer),
                edge: e,
                class: CLASS_CONGRESS,
                magnitude: mag,
            });
        }
        for (bio, issuer, n, buys, sales, others, last, first, url) in
            congress_rows(client, false, &[], &comps, ctx)?
        {
            let (e, mag) = mk_congress(
                &bio, issuer, n, buys, sales, others, &last, &first, &url, false,
            );
            let node = company_id(issuer);
            bump(&node, 1);
            out.push(Pending {
                from_node: node,
                other: Other::Identity(format!("bioguide:{bio}")),
                edge: e,
                class: CLASS_CONGRESS,
                magnitude: mag,
            });
        }
    }
    Ok(out)
}

/// Maps identity keys to investor ids (registry identities only).
fn resolve_identities(
    client: &mut Client,
    keys: &[String],
) -> Result<HashMap<String, String>, StoreError> {
    let mut m = HashMap::new();
    if keys.is_empty() {
        return Ok(m);
    }
    for r in client.query(
        "SELECT identity_key, investor_id FROM identity WHERE identity_key = ANY($1)",
        &[&keys],
    )? {
        m.insert(r.get::<_, String>(0), r.get::<_, String>(1));
    }
    Ok(m)
}

fn resolve_pending(
    client: &mut Client,
    pending: Vec<Pending>,
    totals: &mut HashMap<String, usize>,
) -> Result<Vec<Candidate>, StoreError> {
    let keys: Vec<String> = pending
        .iter()
        .filter_map(|p| match &p.other {
            Other::Identity(k) => Some(k.clone()),
            _ => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let map = resolve_identities(client, &keys)?;
    let mut out = Vec::new();
    for p in pending {
        let other = match &p.other {
            Other::Company(c) => company_id(*c),
            Other::Investor(i) => i.clone(),
            Other::Identity(k) => match map.get(k) {
                Some(i) => i.clone(),
                None => {
                    if let Some(t) = totals.get_mut(&p.from_node) {
                        *t = t.saturating_sub(1);
                    }
                    continue;
                }
            },
        };
        if other == p.from_node {
            if let Some(t) = totals.get_mut(&p.from_node) {
                *t = t.saturating_sub(1);
            }
            continue;
        }
        let mut e = p.edge;
        if e.from == FRONT {
            e.from = p.from_node.clone();
        } else if e.from == FAR {
            e.from = other.clone();
        }
        if e.to == FRONT {
            e.to = p.from_node.clone();
        } else if e.to == FAR {
            e.to = other.clone();
        }
        out.push(Candidate {
            from_node: p.from_node,
            other,
            edge: e,
            class: p.class,
            magnitude: p.magnitude,
        });
    }
    Ok(out)
}

fn fronts_for(client: &mut Client, ids: &[String]) -> Result<Vec<Front>, StoreError> {
    let inv_ids: Vec<String> = ids
        .iter()
        .filter(|i| !i.starts_with("co:"))
        .cloned()
        .collect();
    let mut inv = load_inv_fronts(client, &inv_ids)?;
    let mut out = Vec::new();
    for id in ids {
        if let Some(c) = id.strip_prefix("co:") {
            if let Ok(c) = c.parse() {
                out.push(Front::Company(c));
            }
        } else if let Some(f) = inv.remove(id) {
            out.push(Front::Investor(f));
        }
    }
    Ok(out)
}

/// The latest complete 13F quarter (the same rule as the holdings pages).
fn period_13f(client: &mut Client) -> Result<Option<String>, StoreError> {
    // The table may be empty (a database without 13F data).
    let has: bool = client
        .query_one("SELECT EXISTS (SELECT 1 FROM f13_period)", &[])?
        .get(0);
    if !has {
        return Ok(None);
    }
    crate::f13::latest_complete_period(client)
}

fn company_names(
    client: &mut Client,
    ciks: &[i64],
) -> Result<HashMap<i64, (String, Option<String>)>, StoreError> {
    let mut m = HashMap::new();
    if ciks.is_empty() {
        return Ok(m);
    }
    for r in client.query(
        "SELECT cik, name, ticker FROM issuer_directory WHERE cik = ANY($1)",
        &[&ciks],
    )? {
        m.insert(r.get::<_, i64>(0), (r.get::<_, String>(1), r.get(2)));
    }
    let missing: Vec<i64> = ciks
        .iter()
        .filter(|c| !m.contains_key(c))
        .copied()
        .collect();
    if !missing.is_empty() {
        for r in client.query(
            "SELECT DISTINCT ON (issuer_cik) issuer_cik, issuer_name, ticker
             FROM ownership_issuer WHERE issuer_cik = ANY($1)
             ORDER BY issuer_cik, accession DESC",
            &[&missing],
        )? {
            m.insert(r.get::<_, i64>(0), (r.get::<_, String>(1), r.get(2)));
        }
    }
    let missing: Vec<i64> = ciks
        .iter()
        .filter(|c| !m.contains_key(c))
        .copied()
        .collect();
    if !missing.is_empty() {
        for r in client.query(
            "SELECT cik, min(name), min(ticker) FROM sec_company WHERE cik = ANY($1) GROUP BY cik",
            &[&missing],
        )? {
            m.insert(r.get::<_, i64>(0), (r.get::<_, String>(1), r.get(2)));
        }
    }
    Ok(m)
}

struct InvestorInfo {
    name: String,
    kind: &'static str,
}

fn investor_infos(
    client: &mut Client,
    ids: &[String],
) -> Result<HashMap<String, InvestorInfo>, StoreError> {
    let mut m = HashMap::new();
    if ids.is_empty() {
        return Ok(m);
    }
    for r in client.query(
        "SELECT investor_id, display_name, kind, kind_by FROM investor WHERE investor_id = ANY($1)",
        &[&ids],
    )? {
        let kind: String = r.get(2);
        let kind_by: String = r.get(3);
        m.insert(
            r.get::<_, String>(0),
            InvestorInfo {
                name: r.get(1),
                kind: if kind_by == "official" {
                    "official"
                } else if kind == "person" {
                    "person"
                } else {
                    "fund"
                },
            },
        );
    }
    Ok(m)
}

/// Rewrites relationship and other evidence urls from an accession alone.
fn fill_urls(client: &mut Client, edges: &mut [NetEdge]) -> Result<(), StoreError> {
    let need: Vec<String> = edges
        .iter()
        .filter(|e| e.url.is_none() && e.accession.is_some())
        .filter_map(|e| e.accession.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if need.is_empty() {
        return Ok(());
    }
    let urls = crate::registry::filing_urls(client, &need)?;
    for e in edges.iter_mut() {
        if e.url.is_none() {
            if let Some(a) = &e.accession {
                e.url = urls.get(a).cloned();
            }
        }
    }
    Ok(())
}

/// The neighbourhood of `center` out to `depth` (1 or 2) hops. `as_of` is the
/// day the "last 3 years" are counted back from (`YYYY-MM-DD`).
pub fn neighbourhood(
    client: &mut Client,
    center: &Center,
    depth: u8,
    all_time: bool,
    as_of: &str,
    limits: &Limits,
) -> Result<Option<Network>, StoreError> {
    check_schema(client)?;
    if !valid_day(as_of) {
        return Err(StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "as_of must be YYYY-MM-DD",
        )));
    }
    let depth = depth.clamp(1, 2);
    let center_id = match center {
        Center::Investor(k) => match resolve_investor(client, k)? {
            Some((id, _)) => id,
            None => return Ok(None),
        },
        Center::Company(c) => {
            if company_names(client, &[*c])?.is_empty() {
                return Ok(None);
            }
            company_id(*c)
        }
    };
    let ctx = Ctx {
        all_time,
        as_of: as_of.to_string(),
        period: period_13f(client)?,
        pool: (limits.center * 3).max(60),
    };
    let mut totals: HashMap<String, usize> = HashMap::new();

    // First hop.
    let fronts = fronts_for(client, std::slice::from_ref(&center_id))?;
    let pending = fetch_pending(client, &fronts, &ctx, &mut totals)?;
    let cands = resolve_pending(client, pending, &mut totals)?;
    let kept = pick(cands, limits.center);
    let mut depth_of: BTreeMap<String, u8> = BTreeMap::new();
    depth_of.insert(center_id.clone(), 0);
    let mut edges: Vec<NetEdge> = Vec::new();
    let mut seen_edge: HashSet<(String, String, String)> = HashSet::new();
    let mut add_edge = |e: &NetEdge, edges: &mut Vec<NetEdge>| {
        if edges.len() < MAX_EDGES
            && seen_edge.insert((e.from.clone(), e.to.clone(), e.kind.clone()))
        {
            edges.push(e.clone());
        }
    };
    let mut kept_rows: HashMap<String, usize> = HashMap::new();
    *kept_rows.entry(center_id.clone()).or_default() += kept.len();
    let mut hop1: Vec<String> = Vec::new();
    for c in &kept {
        if !depth_of.contains_key(&c.other) {
            depth_of.insert(c.other.clone(), 1);
            hop1.push(c.other.clone());
        }
        add_edge(&c.edge, &mut edges);
    }

    let mut expanded: HashSet<String> = HashSet::new();
    expanded.insert(center_id.clone());
    let mut node_limit_hit = false;
    if depth >= 2 && !hop1.is_empty() {
        let fronts = fronts_for(client, &hop1)?;
        let mut totals2: HashMap<String, usize> = HashMap::new();
        let pending = fetch_pending(client, &fronts, &ctx, &mut totals2)?;
        let cands = resolve_pending(client, pending, &mut totals2)?;
        let mut per_node: Vec<(String, Groups)> = Vec::new();
        for id in &hop1 {
            let mine: Vec<Candidate> = cands
                .iter()
                .filter(|c| c.from_node == *id && c.other != center_id)
                .cloned()
                .collect();
            let ranked = pick(mine, limits.hop * 2);
            per_node.push((id.clone(), group_by_other(ranked)));
        }
        let existing: HashSet<String> = depth_of.keys().cloned().collect();
        let room = limits.max_nodes.saturating_sub(existing.len());
        // Keep per-node new-neighbour counts at the hop cap.
        let capped: Vec<(String, Groups)> = per_node
            .into_iter()
            .map(|(id, groups)| {
                let mut new_seen = 0usize;
                let groups: Vec<_> = groups
                    .into_iter()
                    .filter(|(o, _)| {
                        if existing.contains(o) {
                            true
                        } else {
                            new_seen += 1;
                            new_seen <= limits.hop
                        }
                    })
                    .collect();
                (id, groups)
            })
            .collect();
        let (chosen, full) = spread(&capped, &existing, room);
        node_limit_hit = full;
        for c in &chosen {
            depth_of.entry(c.other.clone()).or_insert(2);
            *kept_rows.entry(c.from_node.clone()).or_default() += 1;
            add_edge(&c.edge, &mut edges);
        }
        for (k, v) in totals2 {
            totals.insert(k.clone(), v);
            expanded.insert(k);
        }
        for id in &hop1 {
            expanded.insert(id.clone());
        }
    }

    // Nodes.
    let inv_ids: Vec<String> = depth_of
        .keys()
        .filter(|k| !k.starts_with("co:"))
        .cloned()
        .collect();
    let co_ids: Vec<i64> = depth_of
        .keys()
        .filter_map(|k| k.strip_prefix("co:").and_then(|c| c.parse().ok()))
        .collect();
    let infos = investor_infos(client, &inv_ids)?;
    let names = company_names(client, &co_ids)?;
    let mut nodes: Vec<NetNode> = Vec::new();
    for (id, d) in &depth_of {
        let more = if expanded.contains(id) {
            Some(
                totals
                    .get(id)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(kept_rows.get(id).copied().unwrap_or(0)),
            )
        } else {
            None
        };
        if let Some(c) = id.strip_prefix("co:") {
            let cik: i64 = c.parse().unwrap_or(0);
            let (name, ticker) = names
                .get(&cik)
                .cloned()
                .unwrap_or_else(|| (format!("Company {cik}"), None));
            nodes.push(NetNode {
                id: id.clone(),
                kind: "company",
                label: name,
                ticker,
                cik: Some(cik),
                summary: String::new(),
                depth: *d,
                more,
            });
        } else if let Some(i) = infos.get(id) {
            nodes.push(NetNode {
                id: id.clone(),
                kind: i.kind,
                label: i.name.clone(),
                ticker: None,
                cik: None,
                summary: String::new(),
                depth: *d,
                more,
            });
        }
    }
    // Drop edges whose end has no node (an investor that vanished).
    let have: HashSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    edges.retain(|e| have.contains(e.from.as_str()) && have.contains(e.to.as_str()));
    fill_urls(client, &mut edges)?;
    summarise(&mut nodes, &edges);
    nodes.sort_by(|a, b| a.depth.cmp(&b.depth).then_with(|| a.label.cmp(&b.label)));
    let truncated = nodes.iter().filter_map(|n| n.more).sum();
    Ok(Some(Network {
        center: center_id,
        depth,
        all_time,
        as_of: as_of.to_string(),
        period_13f: ctx.period,
        nodes,
        edges,
        truncated,
        node_limit_hit,
    }))
}

/// One line per node: its strongest edges in words.
pub fn summarise(nodes: &mut [NetNode], edges: &[NetEdge]) {
    let labels: HashMap<String, String> = nodes
        .iter()
        .map(|n| {
            (
                n.id.clone(),
                n.ticker.clone().unwrap_or_else(|| n.label.clone()),
            )
        })
        .collect();
    for n in nodes.iter_mut() {
        let mut mine: Vec<&NetEdge> = edges
            .iter()
            .filter(|e| e.from == n.id || e.to == n.id)
            .collect();
        mine.sort_by(|a, b| {
            b.weight
                .partial_cmp(&a.weight)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.label.cmp(&b.label))
        });
        let total = mine.len();
        let parts: Vec<String> = mine
            .iter()
            .take(3)
            .map(|e| {
                let far = if e.from == n.id { &e.to } else { &e.from };
                format!(
                    "{} · {}",
                    e.label,
                    labels.get(far).map(String::as_str).unwrap_or("?")
                )
            })
            .collect();
        n.summary = if total == 0 {
            String::new()
        } else if total > 3 {
            format!("{}; and {} more shown", parts.join("; "), total - 3)
        } else {
            parts.join("; ")
        };
    }
}

// ---------------------------------------------------------------------------
// Board interlocks

#[derive(Debug, Clone, PartialEq)]
pub struct SharedRole {
    pub investor_id: String,
    pub name: String,
    pub role_here: String,
    pub role_there: String,
    pub here_on: String,
    pub there_on: String,
    pub here_accession: String,
    pub here_url: String,
    pub there_accession: String,
    pub there_url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Interlock {
    pub cik: i64,
    pub name: String,
    pub ticker: Option<String>,
    pub people: Vec<SharedRole>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Interlocks {
    pub cik: i64,
    pub name: String,
    pub ticker: Option<String>,
    pub as_of: String,
    /// People who are directors or officers here (latest filing, last 3 years).
    pub board_people: usize,
    pub interlocks: Vec<Interlock>,
}

#[derive(Debug, Clone)]
pub struct BoardRow {
    pub investor_id: String,
    pub name: String,
    pub issuer_cik: i64,
    pub role: String,
    pub on: String,
    pub accession: String,
    pub url: String,
}

/// The latest Form 3/4/5 of every person (investor of kind person) at every
/// company, where it ticks director or officer, within 18 months. `company`
/// limits the people to those at that company (`None`: everyone, and with
/// `operating_only` funds and trusts, by name, are left out).
fn board_rows(
    client: &mut Client,
    company: Option<i64>,
    operating_only: bool,
    as_of: &str,
) -> Result<Vec<BoardRow>, StoreError> {
    let win = format!("f.accepted_at >= (DATE '{as_of}' - interval '{INTERLOCK_MONTHS} months')");
    let operating = if operating_only {
        "LEFT JOIN issuer_directory d ON d.cik = l.issuer_cik"
    } else {
        ""
    };
    let operating_where = if operating_only {
        "AND (d.name IS NULL OR d.name !~* '\\m(fund|funds|trust|portfolio|income|muni|municipal|bond|etf)\\M')"
    } else {
        ""
    };
    let people_filter = match company {
        Some(_) => {
            "r.owner_cik IN (SELECT r2.owner_cik FROM filing_owner_role r2
                 JOIN ownership_issuer i2 USING (accession) JOIN filing f2 USING (accession)
                 WHERE i2.issuer_cik = $1 AND f2.accepted_at >= (DATE '{D}' - interval '{M} months')
                   AND (r2.is_director OR r2.is_officer))"
        }
        None => "TRUE",
    }
    .replace("{D}", as_of)
    .replace("{M}", &INTERLOCK_MONTHS.to_string());
    let sql = format!(
        "WITH latest AS (
            SELECT DISTINCT ON (r.owner_cik, i.issuer_cik)
                   r.owner_cik, i.issuer_cik, r.is_director, r.is_officer, r.officer_title,
                   f.accession, f.filer_cik,
                   (f.accepted_at AT TIME ZONE 'America/New_York')::date::text AS on_day
            FROM filing_owner_role r
            JOIN filing f USING (accession)
            JOIN ownership_issuer i USING (accession)
            WHERE {people_filter} AND {win}
            ORDER BY r.owner_cik, i.issuer_cik, f.accepted_at DESC)
         SELECT inv.investor_id, inv.display_name, l.issuer_cik, l.is_director, l.is_officer,
                l.officer_title, l.accession, l.filer_cik, l.on_day
         FROM latest l
         JOIN identity id ON id.identity_key = 'cik:' || l.owner_cik
         JOIN investor inv ON inv.investor_id = id.investor_id
         {operating}
         WHERE (l.is_director OR l.is_officer) AND inv.kind = 'person' AND inv.kind_by <> 'official'
           {operating_where}"
    );
    let rows = match company {
        Some(c) => client.query(&sql, &[&c])?,
        None => client.query(&sql, &[])?,
    };
    Ok(rows
        .iter()
        .map(|r| {
            let (_, label, _) = role_words(
                r.get(3),
                r.get(4),
                false,
                false,
                r.get::<_, Option<String>>(5).as_deref(),
            );
            let accession: String = r.get(6);
            let filer: i64 = r.get(7);
            BoardRow {
                investor_id: r.get(0),
                name: r.get(1),
                issuer_cik: r.get(2),
                role: label,
                on: r.get(8),
                url: folder_url(filer, &accession),
                accession,
            }
        })
        .collect())
}

/// Pure: the interlocks of `cik` from board rows (people at `cik` and
/// everywhere else they sit).
pub fn interlocks_from_rows(
    cik: i64,
    rows: &[BoardRow],
) -> (usize, BTreeMap<i64, Vec<SharedRole>>) {
    // Keep each investor's latest row per company (several CIKs may map to one).
    // Partnerships that file as "director by deputization" (e.g. "667, L.P.")
    // are not people sitting on a board.
    let mut latest: HashMap<(String, i64), &BoardRow> = HashMap::new();
    for r in rows {
        if oe_core::text::is_organisation_name(&r.name) {
            continue;
        }
        let k = (r.investor_id.clone(), r.issuer_cik);
        match latest.get(&k) {
            Some(prev) if prev.on >= r.on => {}
            _ => {
                latest.insert(k, r);
            }
        }
    }
    let here: HashMap<&str, &BoardRow> = latest
        .iter()
        .filter(|((_, c), _)| *c == cik)
        .map(|((i, _), r)| (i.as_str(), *r))
        .collect();
    let mut out: BTreeMap<i64, Vec<SharedRole>> = BTreeMap::new();
    for ((inv, company), r) in &latest {
        if *company == cik {
            continue;
        }
        let Some(h) = here.get(inv.as_str()) else {
            continue;
        };
        out.entry(*company).or_default().push(SharedRole {
            investor_id: inv.clone(),
            name: h.name.clone(),
            role_here: h.role.clone(),
            role_there: r.role.clone(),
            here_on: h.on.clone(),
            there_on: r.on.clone(),
            here_accession: h.accession.clone(),
            here_url: h.url.clone(),
            there_accession: r.accession.clone(),
            there_url: r.url.clone(),
        });
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.name.cmp(&b.name));
    }
    (here.len(), out)
}

/// Other companies that share a current director or officer with `cik`.
pub fn board_interlocks(
    client: &mut Client,
    cik: i64,
    as_of: &str,
) -> Result<Option<Interlocks>, StoreError> {
    check_schema(client)?;
    if !valid_day(as_of) {
        return Err(StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "as_of must be YYYY-MM-DD",
        )));
    }
    let names = company_names(client, &[cik])?;
    let Some((name, ticker)) = names.get(&cik).cloned() else {
        return Ok(None);
    };
    let rows = board_rows(client, Some(cik), false, as_of)?;
    let (board_people, shared) = interlocks_from_rows(cik, &rows);
    let ciks: Vec<i64> = shared.keys().copied().collect();
    let other_names = company_names(client, &ciks)?;
    let mut interlocks: Vec<Interlock> = shared
        .into_iter()
        .map(|(c, people)| {
            let (n, t) = other_names
                .get(&c)
                .cloned()
                .unwrap_or_else(|| (format!("Company {c}"), None));
            Interlock {
                cik: c,
                name: n,
                ticker: t,
                people,
            }
        })
        .collect();
    interlocks.sort_by(|a, b| {
        b.people
            .len()
            .cmp(&a.people.len())
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Some(Interlocks {
        cik,
        name,
        ticker,
        as_of: as_of.to_string(),
        board_people,
        interlocks,
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub struct LeaderCompany {
    pub cik: i64,
    pub name: String,
    pub ticker: Option<String>,
    pub role: String,
    pub on: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LeaderPerson {
    pub investor_id: String,
    pub name: String,
    pub companies_total: usize,
    /// Up to 8, the most recently reported first.
    pub companies: Vec<LeaderCompany>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LeaderCompanyRow {
    pub cik: i64,
    pub name: String,
    pub ticker: Option<String>,
    /// Other companies sharing at least one person with it.
    pub connected: usize,
    /// People it shares with them.
    pub shared_people: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Leaders {
    pub as_of: String,
    pub people: Vec<LeaderPerson>,
    pub companies: Vec<LeaderCompanyRow>,
    /// People who sit at two or more companies.
    pub multi_board_people: usize,
}

/// People at two or more companies: (investor id, name, their rows).
pub type PeopleRows<'a> = Vec<(String, String, Vec<&'a BoardRow>)>;

/// Pure: people at two or more companies, and companies by connections.
pub fn leaders_from_rows(
    rows: &[BoardRow],
    limit: usize,
) -> (PeopleRows<'_>, Vec<(i64, usize, usize)>, usize) {
    let mut latest: HashMap<(String, i64), &BoardRow> = HashMap::new();
    for r in rows {
        if oe_core::text::is_organisation_name(&r.name) {
            continue;
        }
        let k = (r.investor_id.clone(), r.issuer_cik);
        match latest.get(&k) {
            Some(prev) if prev.on >= r.on => {}
            _ => {
                latest.insert(k, r);
            }
        }
    }
    let mut by_person: HashMap<&str, Vec<&BoardRow>> = HashMap::new();
    for ((inv, _), r) in &latest {
        by_person.entry(inv.as_str()).or_default().push(r);
    }
    let multi: Vec<(&str, Vec<&BoardRow>)> = by_person
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .collect();
    let multi_total = multi.len();
    let mut company_links: HashMap<i64, (BTreeSet<i64>, usize)> = HashMap::new();
    for (_, v) in &multi {
        for a in v {
            let e = company_links.entry(a.issuer_cik).or_default();
            e.1 += 1;
            for b in v {
                if a.issuer_cik != b.issuer_cik {
                    e.0.insert(b.issuer_cik);
                }
            }
        }
    }
    let mut people: PeopleRows<'_> = multi
        .into_iter()
        .map(|(inv, mut v)| {
            v.sort_by(|a, b| b.on.cmp(&a.on).then(a.issuer_cik.cmp(&b.issuer_cik)));
            (inv.to_string(), v[0].name.clone(), v)
        })
        .collect();
    people.sort_by(|a, b| b.2.len().cmp(&a.2.len()).then_with(|| a.1.cmp(&b.1)));
    people.truncate(limit);
    let mut companies: Vec<(i64, usize, usize)> = company_links
        .into_iter()
        .map(|(c, (set, n))| (c, set.len(), n))
        .collect();
    companies.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));
    companies.truncate(limit);
    (people, companies, multi_total)
}

/// People who are directors or officers of the most companies (two or more),
/// and the companies with the most interlocks.
pub fn interlock_leaders(
    client: &mut Client,
    limit: usize,
    as_of: &str,
) -> Result<Leaders, StoreError> {
    check_schema(client)?;
    if !valid_day(as_of) {
        return Err(StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "as_of must be YYYY-MM-DD",
        )));
    }
    let rows = board_rows(client, None, true, as_of)?;
    let (people, companies, multi_total) = leaders_from_rows(&rows, limit);
    let mut ciks: BTreeSet<i64> = companies.iter().map(|c| c.0).collect();
    for (_, _, v) in &people {
        for r in v.iter().take(8) {
            ciks.insert(r.issuer_cik);
        }
    }
    let ciks: Vec<i64> = ciks.into_iter().collect();
    let names = company_names(client, &ciks)?;
    let name_of = |c: i64| {
        names
            .get(&c)
            .cloned()
            .unwrap_or_else(|| (format!("Company {c}"), None))
    };
    Ok(Leaders {
        as_of: as_of.to_string(),
        multi_board_people: multi_total,
        people: people
            .into_iter()
            .map(|(id, name, v)| LeaderPerson {
                investor_id: id,
                name,
                companies_total: v.len(),
                companies: v
                    .iter()
                    .take(8)
                    .map(|r| {
                        let (n, t) = name_of(r.issuer_cik);
                        LeaderCompany {
                            cik: r.issuer_cik,
                            name: n,
                            ticker: t,
                            role: r.role.clone(),
                            on: r.on.clone(),
                        }
                    })
                    .collect(),
            })
            .collect(),
        companies: companies
            .into_iter()
            .map(|(c, connected, shared)| {
                let (n, t) = name_of(c);
                LeaderCompanyRow {
                    cik: c,
                    name: n,
                    ticker: t,
                    connected,
                    shared_people: shared,
                }
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(node: &str, other: &str, class: u8, mag: f64, label: &str) -> Candidate {
        Candidate {
            from_node: node.into(),
            other: other.into(),
            edge: NetEdge {
                from: node.into(),
                to: other.into(),
                kind: "x".into(),
                label: label.into(),
                why: String::new(),
                on: None,
                since: None,
                accession: None,
                url: None,
                weight: 0.5,
            },
            class,
            magnitude: mag,
        }
    }

    #[test]
    fn pick_takes_two_roles_then_one_of_each_class_best_first() {
        let c = vec![
            cand("n", "a", CLASS_ROLE, 0.4, "r1"),
            cand("n", "b", CLASS_ROLE, 0.9, "r2"),
            cand("n", "c", CLASS_ROLE, 0.5, "r3"),
            cand("n", "d", CLASS_13F, 10.0, "f1"),
            cand("n", "e", CLASS_13F, 90.0, "f2"),
            cand("n", "f", CLASS_CONGRESS, 3.0, "c1"),
        ];
        let kept = pick(c.clone(), 4);
        let labels: Vec<&str> = kept.iter().map(|c| c.edge.label.as_str()).collect();
        assert_eq!(labels, ["r2", "r3", "f2", "c1"]);
        assert_eq!(pick(c.clone(), 100).len(), 6);
        assert!(pick(c, 0).is_empty());
    }

    #[test]
    fn pick_is_stable_on_ties() {
        let c = vec![
            cand("n", "b", CLASS_13F, 1.0, "same"),
            cand("n", "a", CLASS_13F, 1.0, "same"),
        ];
        let a = pick(c.clone(), 2);
        let mut r = c;
        r.reverse();
        let b = pick(r, 2);
        assert_eq!(a, b);
    }

    #[test]
    fn spread_shares_room_between_nodes_and_keeps_edges_to_known_nodes() {
        let g = |node: &str, others: &[&str]| -> (String, Vec<(String, Vec<Candidate>)>) {
            (
                node.to_string(),
                others
                    .iter()
                    .map(|o| (o.to_string(), vec![cand(node, o, CLASS_ROLE, 1.0, "r")]))
                    .collect(),
            )
        };
        let per = vec![g("a", &["x1", "x2", "x3"]), g("b", &["y1", "y2", "a"])];
        let existing: HashSet<String> = ["c", "a", "b"].iter().map(|s| s.to_string()).collect();
        let (chosen, full) = spread(&per, &existing, 2);
        let others: Vec<&str> = chosen.iter().map(|c| c.other.as_str()).collect();
        // the edge to the known node "a" first, then one new node per node
        assert_eq!(others, ["a", "x1", "y1"]);
        assert!(full);
        let (all, full) = spread(&per, &existing, 10);
        assert_eq!(all.len(), 6);
        assert!(!full);
    }

    #[test]
    fn a_node_reached_from_two_neighbours_costs_one_place() {
        let mk = |from: &str| {
            (
                from.to_string(),
                vec![("z".to_string(), vec![cand(from, "z", CLASS_ROLE, 1.0, "r")])],
            )
        };
        let per = vec![mk("a"), mk("b")];
        let existing: HashSet<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        let (chosen, full) = spread(&per, &existing, 1);
        assert_eq!(chosen.len(), 2);
        assert!(!full);
    }

    #[test]
    fn role_words_put_the_officer_title_first_and_rank_officers_over_directors() {
        let (k, l, w) = role_words(true, true, false, false, Some("Chief Executive Officer"));
        assert_eq!(k, "officer");
        assert_eq!(l, "Chief Executive Officer, Director");
        assert!(w > 0.9);
        assert_eq!(role_words(true, false, false, false, None).0, "director");
        assert_eq!(role_words(false, false, true, false, None).1, "10% owner");
        assert_eq!(
            role_words(false, false, false, true, None).1,
            "Other insider"
        );
        assert_eq!(
            role_words(false, true, false, false, Some("  ")).1,
            "Officer"
        );
    }

    #[test]
    fn money_and_weights_read_sensibly() {
        assert_eq!(money(12_300_000_000.0), "$12.3B");
        assert_eq!(money(450_000.0), "$450K");
        assert_eq!(money(2.5e12), "$2.5T");
        assert!(weight_13f(Some(12.0), 1.0) > weight_13f(Some(1.0), 1e12));
        assert!(weight_13f(None, 1e10) > weight_13f(None, 1e7));
        assert!((0.0..=1.0).contains(&weight_13f(Some(500.0), 0.0)));
    }

    fn br(inv: &str, name: &str, co: i64, role: &str, on: &str) -> BoardRow {
        BoardRow {
            investor_id: inv.into(),
            name: name.into(),
            issuer_cik: co,
            role: role.into(),
            on: on.into(),
            accession: format!("0000000000-26-{co:06}"),
            url: String::new(),
        }
    }

    #[test]
    fn interlocks_need_the_same_person_at_both_companies() {
        let rows = vec![
            br("inv:a", "Ann", 1, "Director", "2026-01-01"),
            br("inv:a", "Ann", 2, "CFO", "2026-02-01"),
            br("inv:b", "Bob", 1, "Director", "2026-01-01"),
            br("inv:c", "Cy", 2, "Director", "2026-01-01"),
            // the same person twice at company 1 (two CIKs): the latest counts
            br("inv:a", "Ann", 1, "Officer", "2025-01-01"),
        ];
        let (here, shared) = interlocks_from_rows(1, &rows);
        assert_eq!(here, 2);
        assert_eq!(shared.len(), 1);
        let s = &shared[&2];
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "Ann");
        assert_eq!(s[0].role_here, "Director");
        assert_eq!(s[0].role_there, "CFO");
    }

    #[test]
    fn leaders_count_companies_per_person_and_links_between_companies() {
        let rows = vec![
            br("inv:a", "Ann", 1, "Director", "2026-01-01"),
            br("inv:a", "Ann", 2, "Director", "2026-02-01"),
            br("inv:a", "Ann", 3, "Director", "2026-03-01"),
            br("inv:b", "Bob", 1, "Director", "2026-01-01"),
            br("inv:b", "Bob", 2, "Director", "2026-01-01"),
            br("inv:c", "Cy", 4, "Director", "2026-01-01"),
            // A partnership filing as director by deputization is left out.
            br("inv:lp", "667, L.P.", 1, "Director", "2026-01-01"),
            br("inv:lp", "667, L.P.", 2, "Director", "2026-01-01"),
            br("inv:lp", "667, L.P.", 3, "Director", "2026-01-01"),
            br("inv:lp", "667, L.P.", 4, "Director", "2026-01-01"),
        ];
        let (people, companies, multi) = leaders_from_rows(&rows, 10);
        assert_eq!(multi, 2);
        assert_eq!(people[0].1, "Ann");
        assert_eq!(people[0].2.len(), 3);
        assert_eq!(people[0].2[0].issuer_cik, 3, "newest first");
        // company 1 and 2 are each linked to two others; 3 to two; 4 to none
        assert!(companies.iter().all(|c| c.0 != 4));
        let c1 = companies.iter().find(|c| c.0 == 1).unwrap();
        assert_eq!(c1.1, 2);
        assert_eq!(c1.2, 2);
    }

    fn rel(a: &str, b: &str, rule_parent: Option<&str>, filings: i32, last: &str) -> RelRow {
        RelRow {
            a: a.into(),
            b: b.into(),
            kind: "reports_for".into(),
            accession: format!("acc-{last}"),
            filings,
            first: Some("2020-01-01".into()),
            last: Some(last.into()),
            parent: rule_parent.map(str::to_string),
        }
    }

    #[test]
    fn a_13f_parent_is_named_only_when_every_row_agrees() {
        let m = merge_relationships(vec![
            rel("inv:a", "inv:b", Some("inv:b"), 3, "2026-01-01"),
            rel("inv:a", "inv:b", Some("inv:b"), 5, "2026-03-01"),
        ]);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].from.as_str(), m[0].to.as_str()), ("inv:b", "inv:a"));
        assert_eq!(m[0].label, "13F parent of");
        assert_eq!(m[0].filings, 5);
        assert_eq!(m[0].accession, "acc-2026-03-01");
        assert!(!m[0].parent_conflict);
        let c = merge_relationships(vec![
            rel("inv:a", "inv:b", Some("inv:a"), 3, "2026-01-01"),
            rel("inv:a", "inv:b", Some("inv:b"), 5, "2026-03-01"),
        ]);
        assert_eq!(c[0].label, "13F family");
        assert!(c[0].parent_conflict);
        assert_eq!((c[0].from.as_str(), c[0].to.as_str()), ("inv:a", "inv:b"));
    }

    #[test]
    fn months_before_counts_calendar_months() {
        assert_eq!(months_before("2026-12-20", 18), "2025-06-20");
        assert_eq!(months_before("2026-02-15", 3), "2025-11-15");
        assert_eq!(months_before("2026-03-31", 1), "2026-02-28");
    }

    #[test]
    fn as_of_days_are_checked() {
        assert!(valid_day("2026-12-20"));
        assert!(!valid_day("2026-12-2'"));
        assert!(!valid_day("26-12-2026"));
    }

    #[test]
    fn summaries_name_the_strongest_edges() {
        let mut nodes = vec![
            NetNode {
                id: "inv:a".into(),
                kind: "person",
                label: "Ann".into(),
                ticker: None,
                cik: None,
                summary: String::new(),
                depth: 0,
                more: None,
            },
            NetNode {
                id: "co:1".into(),
                kind: "company",
                label: "Acme".into(),
                ticker: Some("ACME".into()),
                cik: Some(1),
                summary: String::new(),
                depth: 1,
                more: None,
            },
        ];
        let e = NetEdge {
            from: "inv:a".into(),
            to: "co:1".into(),
            kind: "director".into(),
            label: "Director".into(),
            why: String::new(),
            on: None,
            since: None,
            accession: None,
            url: None,
            weight: 0.8,
        };
        summarise(&mut nodes, &[e]);
        assert_eq!(nodes[0].summary, "Director · ACME");
        assert_eq!(nodes[1].summary, "Director · Ann");
    }
}
