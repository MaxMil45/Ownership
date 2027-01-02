//! One holder view per company (roadmap Phase 3): who holds a company, from
//! every source that says so, in one list. A holder line gathers, for one
//! investor, the latest of each kind of filing:
//!
//! * **13F** (a manager's quarterly report): shares and percent of the company
//!   at the last quarter end;
//! * **13D / 13G** (a stake over 5%): shares and percent of the class, the
//!   latest filing of each reporting person (an amendment replaces the one
//!   before it; a latest filing under 5% is an exit and is counted, not listed);
//! * **Form 3/4/5** (insiders, including 10% owners): every non-derivative
//!   holding line (owner + share class + direct/indirect + nature of ownership)
//!   at its most recent balance from either a trade or a holding row. Lines are
//!   never added together. If a later filing by the same owner reports the same
//!   share class without repeating a line, the line is kept and marked
//!   `not_repeated_in`. For `loaded` amendments, trade rows use
//!   `supersedes_id`; holding rows are kept for both the original and the
//!   loaded amendment so a supplementing `3/A` or `4/A` never hides untouched
//!   holdings (the same line takes the amendment's number because it was
//!   accepted later; omitted lines of a repeated class get `not_repeated_in`;
//!   unrepeated classes stay unmarked; nothing is counted twice). Unlinked,
//!   held-back, and ambiguous amendments stay excluded. Filings loaded before
//!   migration 0049 (no row in `ownership_filing_detail`) keep the previous
//!   per-direct/indirect balance rule and are counted in
//!   `insider_details_missing`.
//!
//! Lines are joined only on evidence: the same SEC number, or, for a filing
//! that gives no number (every 13G), the same name when exactly one investor
//! in the list has it. Fund families (BlackRock's several 13F filers) are not
//! joined: that waits for the investor registry (Phase 2, relationships).

use crate::db::{check_schema, StoreError};
use crate::f13::{company_holders, Outstanding};
use oe_core::text::{collapse_key, identity_tokens, name_tokens};
use postgres::Client;
use std::collections::{HashMap, HashSet};

/// A 13F manager's report, a 13D/G filing or a Form 3/4/5 holding.
#[derive(Debug, Clone, PartialEq)]
pub struct HolderSource {
    /// `13f`, `13d`, `13g` or `form4`.
    pub kind: String,
    /// The date the number is as of: a quarter end (13F), the event date or
    /// filing date (13D/G), the trade date or period of report (Form 3/4/5).
    pub as_of: String,
    pub filed_on: String,
    pub shares: Option<f64>,
    /// Percent of the company (13F: of shares outstanding) or of the class (13D/G).
    pub percent: Option<f64>,
    /// Short facts: "13G/A", "Common Stock · owned indirectly · By Trust A", ...
    pub detail: String,
    pub receipt: String,
    /// Share class title for detailed Form 3/4/5 rows; `None` otherwise.
    pub security_title: Option<String>,
    /// Filing date (`YYYY-MM-DD`) of a later filing by the same owner that
    /// reported the same share class without repeating this line.
    pub not_repeated_in: Option<String>,
    /// True when the balance came from a holding-only row (`nonDerivativeHolding`).
    pub from_holding: bool,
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
    /// Loaded Form 3/4/5 filings including amendments, by Eastern acceptance date.
    pub insider_filings: usize,
    pub insider_latest_filed_on: Option<String>,
    /// Form 3/4/5 filings for this company in the last 3 years whose full
    /// details (holdings, security titles, nature of ownership) are not loaded yet.
    pub insider_details_missing: usize,
    /// Form 3/4/5 amendments for this company in the last 3 years excluded
    /// from holdings because they were held back, ambiguous, or not yet linked.
    pub insider_amendments_held_back: usize,
    pub insider_amendments_ambiguous: usize,
    pub insider_amendments_unlinked: usize,
}

/// One non-derivative trade or holding row for [`resolve_insider_holdings`].
#[derive(Debug, Clone, PartialEq)]
pub struct InsiderBalanceRow {
    pub owner_cik: i64,
    pub form_type: String,
    pub accession: String,
    pub filer_cik: i64,
    /// UTC timestamp formatted for chronological string comparison
    /// (`YYYY-MM-DDTHH:MM:SS.ffffffZ`).
    pub accepted_at: String,
    /// US Eastern filing date (`YYYY-MM-DD`).
    pub filed_on: String,
    /// Trade date or period of report (`YYYY-MM-DD`).
    pub as_of: String,
    pub row_in_filing: i32,
    pub from_holding: bool,
    /// True when the filing has a row in `ownership_filing_detail`.
    pub details_loaded: bool,
    pub security_title: String,
    pub shares: Option<f64>,
    pub direct_indirect: Option<String>,
    pub nature_of_ownership: Option<String>,
}

/// One surviving insider holding line after resolving balances and omissions.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedHolding {
    pub owner_cik: i64,
    pub as_of: String,
    pub filed_on: String,
    pub shares: f64,
    pub detail: String,
    pub accession: String,
    pub filer_cik: i64,
    pub security_title: Option<String>,
    pub not_repeated_in: Option<String>,
    pub from_holding: bool,
}

fn di_code(di: Option<&str>) -> &str {
    match di.map(str::trim) {
        Some("D") => "D",
        Some("I") => "I",
        _ => "",
    }
}

fn detailed_label(
    security_title: &str,
    direct_indirect: Option<&str>,
    nature: Option<&str>,
    from_holding: bool,
    form_type: &str,
    not_repeated_in: Option<&str>,
) -> String {
    let title = security_title.trim();
    let class_part = if title.is_empty() {
        "Share class not stated"
    } else {
        title
    };
    let nat = nature.map(str::trim).filter(|s| !s.is_empty());
    let how_part = match (di_code(direct_indirect), nat) {
        ("I", Some(n)) => format!("owned indirectly · {n}"),
        ("I", None) => "owned indirectly (nature not stated)".to_string(),
        ("D", _) => "owned directly".to_string(),
        (_, Some(n)) => format!("ownership not stated · {n}"),
        (_, None) => "ownership not stated".to_string(),
    };
    let mut out = format!("{class_part} · {how_part}");
    if from_holding {
        out.push_str(&format!(" · Form {form_type} holding"));
    }
    if let Some(d) = not_repeated_in {
        out.push_str(&format!("; not repeated in the later filing of {d}"));
    }
    out
}

/// The share class a title names, whichever way the filer worded it this time:
/// "Common", "Common Stock" and "Common Stock, par value $0.01 per share" are
/// one class, as are "Class A Common" and "Common Class A". Any other word
/// ("Class B", "voting", "units") keeps the class apart.
fn class_key(title: &str) -> String {
    let lower = title.to_lowercase();
    let mut words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    // Drop a par value only when it is all that follows, never a class after it.
    let par_word = |w: &str| {
        matches!(w, "par" | "value" | "no" | "per" | "share" | "of")
            || w.trim_start_matches('$')
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '/')
    };
    if let Some(par) = words.iter().position(|w| *w == "par") {
        let start = words[..par]
            .iter()
            .rposition(|w| !par_word(w))
            .map_or(0, |i| i + 1);
        if start > 0 && words[start..].iter().all(|w| par_word(w)) {
            words.truncate(start);
        }
    }
    if words.contains(&"common") {
        words.retain(|w| !matches!(*w, "stock" | "stocks" | "share" | "shares"));
        // "Common Class A" is "Class A Common".
        if words.len() == 3 && words[..2] == ["common", "class"] {
            words.rotate_left(1);
        }
    }
    words.join(" ")
}

/// Puts ownership notes back on the indirect rows they were filed against.
///
/// The SEC's quarterly data sets close the gap a direct row leaves in the
/// nature-of-ownership column, so each note moves up one row and "By Trust"
/// lands on the direct holding. The order survives, and the filing's notes
/// still number the same as its indirect rows, so they can be handed back in
/// order. A filing where the two counts differ is left exactly as published.
fn restore_moved_notes(rows: &mut [InsiderBalanceRow]) {
    let has_note = |r: &InsiderBalanceRow| {
        r.nature_of_ownership
            .as_deref()
            .is_some_and(|n| !n.trim().is_empty())
    };
    let mut tables: HashMap<(String, bool), Vec<usize>> = HashMap::new();
    for (i, r) in rows.iter().enumerate().filter(|(_, r)| r.details_loaded) {
        tables
            .entry((r.accession.clone(), r.from_holding))
            .or_default()
            .push(i);
    }
    for mut idx in tables.into_values() {
        let is = |i: usize, code: &str| di_code(rows[i].direct_indirect.as_deref()) == code;
        if !idx.iter().any(|&i| is(i, "D") && has_note(&rows[i])) {
            continue;
        }
        idx.sort_by_key(|&i| rows[i].row_in_filing);
        let indirect: Vec<usize> = idx.iter().copied().filter(|&i| is(i, "I")).collect();
        let noted: Vec<usize> = idx.into_iter().filter(|&i| has_note(&rows[i])).collect();
        if noted.len() != indirect.len() {
            continue;
        }
        let notes: Vec<_> = noted
            .iter()
            .map(|&i| rows[i].nature_of_ownership.take())
            .collect();
        for (i, note) in indirect.into_iter().zip(notes) {
            rows[i].nature_of_ownership = note;
        }
    }
}

/// Resolves non-derivative Form 3/4/5 trade and holding rows into holding lines:
///
/// * Detailed filings (`details_loaded = true`): one line per
///   `(owner_cik, class_key, direct_indirect, nature_key)`. Joins only titles
///   that word the same class differently ([`class_key`]), never sums lines.
///   Several holding rows of one filing that share a key are separate holdings
///   and all stay; trade rows are one running balance. Picks the most recent non-null balance
///   by `(as_of, accepted_at, accession, is_trade, row_in_filing)`. A latest
///   balance of `0` (or negative) removes that line only. A value-only row
///   (`shares = None`) never becomes `0` and never removes a prior balance,
///   but still counts as mentioning that line/class.
/// * If a later detailed filing by the same owner reports the same share class
///   without repeating a line, the line is kept with `not_repeated_in` set to
///   that later filing's `filed_on`.
/// * Legacy filings (`details_loaded = false`): keeps the existing
///   `(owner_cik, direct_indirect)` fallback when no detailed row for that
///   `(owner_cik, direct_indirect)` is at least as recent.
pub fn resolve_insider_holdings(mut rows: Vec<InsiderBalanceRow>) -> Vec<ResolvedHolding> {
    restore_moved_notes(&mut rows);

    type LineKey = (i64, String, String, String);
    type ClassKey = (i64, String);
    type SubLineKey = (String, String);

    struct FilingMention {
        max_as_of: String,
        accepted_at: String,
        filed_on: String,
        lines: HashSet<SubLineKey>,
    }

    let mut detailed_best: HashMap<LineKey, InsiderBalanceRow> = HashMap::new();
    // Every balance each filing states for a line.
    let mut stated: HashMap<(LineKey, String), Vec<InsiderBalanceRow>> = HashMap::new();
    let mut detailed_mentions: HashMap<ClassKey, HashMap<String, FilingMention>> = HashMap::new();
    // Latest date seen across all rows of each filing (accession), so a holding
    // row dated at the filing's period_of_report (earliest trade date) is
    // compared using its own filing's date span, not falsely treated as older
    // than an earlier-accepted filing.
    let mut filing_max_date: HashMap<String, String> = HashMap::new();
    // Latest date seen in any detailed row (even 0 or NULL) for (owner_cik, di).
    let mut detailed_latest_di: HashMap<(i64, String), String> = HashMap::new();
    let mut legacy_best: HashMap<(i64, String), InsiderBalanceRow> = HashMap::new();

    for r in &rows {
        let entry = filing_max_date
            .entry(r.accession.clone())
            .or_insert_with(|| r.as_of.clone());
        if r.as_of > *entry {
            *entry = r.as_of.clone();
        }
    }

    let eff_date = |r: &InsiderBalanceRow| -> String {
        if r.from_holding {
            filing_max_date
                .get(&r.accession)
                .cloned()
                .unwrap_or_else(|| r.as_of.clone())
        } else {
            r.as_of.clone()
        }
    };
    let order_key = |r: &InsiderBalanceRow| {
        (
            eff_date(r),
            r.accepted_at.clone(),
            r.accession.clone(),
            !r.from_holding,
            r.row_in_filing,
        )
    };

    for r in rows {
        let di = di_code(r.direct_indirect.as_deref()).to_string();
        if r.details_loaded {
            let class_k = class_key(&r.security_title);
            let nat_k = collapse_key(r.nature_of_ownership.as_deref().unwrap_or(""));
            let fmax = filing_max_date
                .get(&r.accession)
                .cloned()
                .unwrap_or_else(|| r.as_of.clone());

            let entry = detailed_mentions
                .entry((r.owner_cik, class_k.clone()))
                .or_default()
                .entry(r.accession.clone())
                .or_insert_with(|| FilingMention {
                    max_as_of: fmax.clone(),
                    accepted_at: r.accepted_at.clone(),
                    filed_on: r.filed_on.clone(),
                    lines: HashSet::new(),
                });
            if fmax > entry.max_as_of {
                entry.max_as_of = fmax;
            }
            if r.accepted_at > entry.accepted_at {
                entry.accepted_at = r.accepted_at.clone();
                entry.filed_on = r.filed_on.clone();
            }
            entry.lines.insert((di.clone(), nat_k.clone()));

            let row_eff = eff_date(&r);
            let di_entry = detailed_latest_di
                .entry((r.owner_cik, di.clone()))
                .or_insert_with(|| row_eff.clone());
            if row_eff > *di_entry {
                *di_entry = row_eff;
            }

            if r.shares.is_some() {
                let key = (r.owner_cik, class_k, di, nat_k);
                stated
                    .entry((key.clone(), r.accession.clone()))
                    .or_default()
                    .push(r.clone());
                match detailed_best.get(&key) {
                    Some(prev) if order_key(prev) >= order_key(&r) => {}
                    _ => {
                        detailed_best.insert(key, r);
                    }
                }
            }
        } else if r.shares.is_some() {
            // Legacy fallback matches the prior rule: coalesce non-I to direct bucket.
            let legacy_di = if di == "I" {
                "I".to_string()
            } else {
                "D".to_string()
            };
            let key = (r.owner_cik, legacy_di);
            match legacy_best.get(&key) {
                Some(prev) if order_key(prev) >= order_key(&r) => {}
                _ => {
                    legacy_best.insert(key, r);
                }
            }
        }
    }

    // The filing holding the latest balance speaks for the whole line: its last
    // trade balance plus each holding row, less those repeating a trade balance.
    let mut lines: Vec<(LineKey, InsiderBalanceRow)> = Vec::new();
    for (key, best) in detailed_best {
        let mut rows = stated
            .remove(&(key.clone(), best.accession))
            .unwrap_or_default();
        rows.sort_by_key(&order_key);
        let (held, traded): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.from_holding);
        let mut seen: Vec<Option<f64>> = traded.iter().map(|r| r.shares).collect();
        lines.extend(traded.into_iter().last().map(|r| (key.clone(), r)));
        for r in held {
            if !seen.contains(&r.shares) {
                seen.push(r.shares);
                lines.push((key.clone(), r));
            }
        }
    }

    let mut out = Vec::new();
    for ((owner_cik, class_k, di_k, nat_k), r) in lines {
        let Some(shares) = r.shares else {
            continue;
        };
        if shares <= 0.0 {
            continue;
        }
        // Check whether a strictly later filing by the same owner reported the
        // same share class without repeating this line. Compare the line's own
        // filing (its latest date, then acceptance time, then accession) with
        // the other filing so a multi-day Form 4's holding row (dated at the
        // earliest trade) is not marked against an earlier-accepted filing.
        let own_max = filing_max_date
            .get(&r.accession)
            .map_or(r.as_of.as_str(), String::as_str);
        let not_repeated_in = detailed_mentions
            .get(&(owner_cik, class_k))
            .and_then(|filings| {
                let line_pos = (own_max, r.accepted_at.as_str(), r.accession.as_str());
                filings
                    .iter()
                    .filter(|(acc, fm)| {
                        acc.as_str() != r.accession.as_str()
                            && (fm.max_as_of.as_str(), fm.accepted_at.as_str(), acc.as_str())
                                > line_pos
                    })
                    .max_by(|(acc_a, a), (acc_b, b)| {
                        (a.max_as_of.as_str(), a.accepted_at.as_str(), acc_a.as_str()).cmp(&(
                            b.max_as_of.as_str(),
                            b.accepted_at.as_str(),
                            acc_b.as_str(),
                        ))
                    })
                    .and_then(|(_, fm)| {
                        (!fm.lines.contains(&(di_k, nat_k))).then(|| fm.filed_on.clone())
                    })
            });
        let title_trimmed = r.security_title.trim();
        let security_title = (!title_trimmed.is_empty()).then(|| title_trimmed.to_string());
        let detail = detailed_label(
            title_trimmed,
            r.direct_indirect.as_deref(),
            r.nature_of_ownership.as_deref(),
            r.from_holding,
            &r.form_type,
            not_repeated_in.as_deref(),
        );
        out.push(ResolvedHolding {
            owner_cik,
            as_of: r.as_of,
            filed_on: r.filed_on,
            shares,
            detail,
            accession: r.accession,
            filer_cik: r.filer_cik,
            security_title,
            not_repeated_in,
            from_holding: r.from_holding,
        });
    }

    for ((owner_cik, legacy_di), r) in legacy_best {
        let Some(shares) = r.shares else {
            continue;
        };
        if shares <= 0.0 {
            continue;
        }
        if let Some(latest_det) = detailed_latest_di.get(&(owner_cik, legacy_di.clone())) {
            if latest_det >= &r.as_of {
                continue;
            }
        }
        out.push(ResolvedHolding {
            owner_cik,
            as_of: r.as_of,
            filed_on: r.filed_on,
            shares,
            detail: if legacy_di == "I" {
                "owned indirectly".into()
            } else {
                "owned directly".into()
            },
            accession: r.accession,
            filer_cik: r.filer_cik,
            security_title: None,
            not_repeated_in: None,
            from_holding: false,
        });
    }

    out.sort_by(|a, b| {
        a.owner_cik
            .cmp(&b.owner_cik)
            .then_with(|| b.as_of.cmp(&a.as_of))
            .then_with(|| {
                b.shares
                    .partial_cmp(&a.shares)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.detail.cmp(&b.detail))
    });
    out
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
        // Stale lines marked `not_repeated_in` must not set the headline figure
        // when the holder has any unmarked source. If every source is marked,
        // keep the largest and leave the marks visible.
        let unmarked_max = l
            .sources
            .iter()
            .filter(|s| s.not_repeated_in.is_none())
            .filter_map(|s| s.shares)
            .fold(None::<f64>, |acc, s| Some(acc.map_or(s, |a| a.max(s))));
        l.shares = unmarked_max.unwrap_or_else(|| {
            l.sources
                .iter()
                .filter_map(|s| s.shares)
                .fold(0.0_f64, f64::max)
        });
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
    if line.roles.is_none() {
        line.roles = r.roles;
    }
    line.sources.push(r.source);
}

/// One row from `schedule13_filing JOIN schedule13_person JOIN filing`, ordered
/// newest first (`accepted_at DESC, accession DESC, position`).
#[derive(Debug, Clone, PartialEq)]
struct RawStakeRow {
    name: String,
    cik: Option<i64>,
    shares: Option<f64>,
    percent: Option<f64>,
    person_type: Option<String>,
    submission: String,
    schedule: String,
    event: Option<String>,
    accession: String,
    filer: i64,
    filed: String,
    class_title: String,
}

/// Picks the latest active stake per `(holder, share class)`. Individuals
/// without a CIK inside a group filing are skipped. Zero-share filings with no
/// stated percentage count as exited, matching [`crate::as_of::compare_stakes`].
fn select_stake_rows(rows: Vec<RawStakeRow>) -> (Vec<RawHolder>, usize, usize) {
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let (mut stakes_listed, mut stakes_exited) = (0usize, 0usize);
    let mut out = Vec::new();
    for r in rows {
        // An individual inside a group filing is not listed on their own
        // (the same rule as the name index).
        if r.cik.is_none() && r.person_type.as_deref() == Some("IN") {
            continue;
        }
        let class_k = crate::as_of::stake_class_key(&r.class_title);
        let holder_k = match r.cik {
            Some(c) => format!("c{c}"),
            None => format!("n{}", name_key(&r.name)),
        };
        if !seen.insert((holder_k, class_k.clone())) {
            continue;
        }
        if crate::as_of::is_stake_below_five(r.percent, r.shares) {
            stakes_exited += 1;
            continue;
        }
        stakes_listed += 1;
        let class_trimmed = r.class_title.trim();
        let detail = if !class_k.is_empty() && !class_trimmed.is_empty() {
            format!("{} · {}", r.submission, class_trimmed)
        } else {
            r.submission
        };
        out.push(RawHolder {
            cik: r.cik,
            name: r.name,
            roles: None,
            source: HolderSource {
                kind: if r.schedule == "D" {
                    "13d".into()
                } else {
                    "13g".into()
                },
                as_of: r.event.unwrap_or_else(|| r.filed.clone()),
                filed_on: r.filed,
                shares: r.shares,
                percent: r.percent,
                detail,
                receipt: receipt(r.filer, &r.accession),
                security_title: (!class_trimmed.is_empty()).then(|| class_trimmed.to_string()),
                not_repeated_in: None,
                from_holding: false,
            },
        });
    }
    (out, stakes_listed, stakes_exited)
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
                    security_title: None,
                    not_repeated_in: None,
                    from_holding: false,
                },
            });
        }
    }

    // 13D/G: the latest filing of each reporting person per share class.
    let stake_rows: Vec<RawStakeRow> = client
        .query(
            "SELECT p.name, p.cik, p.aggregate_shares::float8, p.percent_of_class::float8, p.person_type,
                    s.submission_type, s.schedule::text, s.event_date::text,
                    f.accession, f.filer_cik,
                    (f.accepted_at AT TIME ZONE 'America/New_York')::date::text,
                    s.class_title
             FROM schedule13_filing s
             JOIN schedule13_person p USING (accession)
             JOIN filing f USING (accession)
             WHERE s.issuer_cik = $1
             ORDER BY f.accepted_at DESC, f.accession DESC, p.position",
            &[&issuer_cik],
        )?
        .into_iter()
        .map(|row| RawStakeRow {
            name: row.get(0),
            cik: row.get(1),
            shares: row.get(2),
            percent: row.get(3),
            person_type: row.get(4),
            submission: row.get(5),
            schedule: row.get(6),
            event: row.get(7),
            accession: row.get(8),
            filer: row.get(9),
            filed: row.get(10),
            class_title: row.get(11),
        })
        .collect();
    let (stake_holders, stakes_listed, stakes_exited) = select_stake_rows(stake_rows);
    raw.extend(stake_holders);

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
    // ownership_issuer_issuer selects the company's Forms 3/4/5, one row per accession.
    let coverage = client.query_one(
            "SELECT count(*), count(*) FILTER (WHERE od.accession IS NULL),
                    (max(f.accepted_at) AT TIME ZONE 'America/New_York')::date::text,
                    count(*) FILTER (WHERE f.form_type LIKE '%/A' AND l.outcome = 'held_back'),
                    count(*) FILTER (WHERE f.form_type LIKE '%/A' AND l.outcome = 'ambiguous'),
                    count(*) FILTER (WHERE f.form_type LIKE '%/A' AND l.outcome IS NULL)
             FROM ownership_issuer i
             JOIN filing f USING (accession)
             LEFT JOIN ownership_filing_detail od USING (accession)
             LEFT JOIN amendment_link l ON l.amendment_accession = f.accession
             WHERE i.issuer_cik = $1
               AND (f.accepted_at AT TIME ZONE 'America/New_York')::date >= (now() - interval '3 years')::date",
            &[&issuer_cik],
        )?;

    // Gather non-derivative trade rows (both detailed and legacy) and holding rows.
    let mut balance_rows: Vec<InsiderBalanceRow> = Vec::new();
    for row in client.query(
        "SELECT t.owner_cik, f.form_type, f.accession, f.filer_cik,
                to_char(f.accepted_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                (f.accepted_at AT TIME ZONE 'America/New_York')::date::text,
                t.transaction_date::text, t.row_in_filing,
                od.accession IS NOT NULL,
                coalesce(td.security_title, ''),
                t.shares_after::float8,
                t.direct_indirect::text,
                td.nature_of_ownership
         FROM insider_transaction t
         JOIN filing f ON f.accession = t.accession
         LEFT JOIN ownership_filing_detail od ON od.accession = t.accession
         LEFT JOIN insider_transaction_detail td
                ON td.accession = t.accession AND td.row_in_filing = t.row_in_filing
         WHERE t.issuer_cik = $1 AND NOT t.is_derivative
           AND t.transaction_date >= (now() - interval '3 years')::date
           AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
           AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)",
        &[&issuer_cik],
    )? {
        balance_rows.push(InsiderBalanceRow {
            owner_cik: row.get(0),
            form_type: row.get(1),
            accession: row.get(2),
            filer_cik: row.get(3),
            accepted_at: row.get(4),
            filed_on: row.get(5),
            as_of: row.get(6),
            row_in_filing: row.get(7),
            from_holding: false,
            details_loaded: row.get(8),
            security_title: row.get(9),
            shares: row.get(10),
            direct_indirect: row.get(11),
            nature_of_ownership: row.get(12),
        });
    }
    for row in client.query(
        "SELECT h.owner_cik, f.form_type, f.accession, f.filer_cik,
                to_char(f.accepted_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                (f.accepted_at AT TIME ZONE 'America/New_York')::date::text,
                coalesce(h.period_of_report, (f.accepted_at AT TIME ZONE 'America/New_York')::date)::text,
                h.row_in_filing,
                h.security_title,
                h.shares::float8,
                h.direct_indirect::text,
                h.nature_of_ownership
         FROM ownership_holding h
         JOIN filing f ON f.accession = h.accession
         LEFT JOIN amendment_link l ON l.amendment_accession = h.accession
         WHERE h.issuer_cik = $1 AND NOT h.is_derivative
           AND coalesce(h.period_of_report, (f.accepted_at AT TIME ZONE 'America/New_York')::date) >= (now() - interval '3 years')::date
           AND coalesce(h.period_of_report, (f.accepted_at AT TIME ZONE 'America/New_York')::date) <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
           AND (f.form_type NOT LIKE '%/A' OR l.outcome = 'loaded')",
        &[&issuer_cik],
    )? {
        balance_rows.push(InsiderBalanceRow {
            owner_cik: row.get(0),
            form_type: row.get(1),
            accession: row.get(2),
            filer_cik: row.get(3),
            accepted_at: row.get(4),
            filed_on: row.get(5),
            as_of: row.get(6),
            row_in_filing: row.get(7),
            from_holding: true,
            details_loaded: true,
            security_title: row.get(8),
            shares: row.get(9),
            direct_indirect: row.get(10),
            nature_of_ownership: row.get(11),
        });
    }

    let resolved = resolve_insider_holdings(balance_rows);
    let mut insiders_seen: HashSet<i64> = HashSet::new();
    for h in resolved {
        let (name, role) = roles.get(&h.owner_cik).cloned().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        insiders_seen.insert(h.owner_cik);
        raw.push(RawHolder {
            cik: Some(h.owner_cik),
            name,
            roles: (!role.is_empty()).then_some(role),
            source: HolderSource {
                kind: "form4".into(),
                as_of: h.as_of,
                filed_on: h.filed_on,
                shares: Some(h.shares),
                percent: None,
                detail: h.detail,
                receipt: receipt(h.filer_cik, &h.accession),
                security_title: h.security_title,
                not_repeated_in: h.not_repeated_in,
                from_holding: h.from_holding,
            },
        });
    }
    let insiders_listed = insiders_seen.len();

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
        insider_filings: coverage.get::<_, i64>(0) as usize,
        insider_details_missing: coverage.get::<_, i64>(1) as usize,
        insider_latest_filed_on: coverage.get(2),
        insider_amendments_held_back: coverage.get::<_, i64>(3) as usize,
        insider_amendments_ambiguous: coverage.get::<_, i64>(4) as usize,
        insider_amendments_unlinked: coverage.get::<_, i64>(5) as usize,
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
                security_title: None,
                not_repeated_in: None,
                from_holding: false,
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

    #[allow(clippy::too_many_arguments)]
    fn bal(
        owner: i64,
        form: &str,
        acc: &str,
        as_of: &str,
        filed_on: &str,
        row: i32,
        from_holding: bool,
        details_loaded: bool,
        title: &str,
        shares: Option<f64>,
        di: Option<&str>,
        nature: Option<&str>,
    ) -> InsiderBalanceRow {
        InsiderBalanceRow {
            owner_cik: owner,
            form_type: form.into(),
            accession: acc.into(),
            filer_cik: owner,
            accepted_at: format!("{filed_on}T16:00:00.000000Z"),
            filed_on: filed_on.into(),
            as_of: as_of.into(),
            row_in_filing: row,
            from_holding,
            details_loaded,
            security_title: title.into(),
            shares,
            direct_indirect: di.map(str::to_string),
            nature_of_ownership: nature.map(str::to_string),
        }
    }

    #[test]
    fn notes_moved_up_by_the_quarterly_data_go_back_to_the_indirect_rows() {
        let row = |acc: &str, day: &str, n: i32, shares: f64, di: &str, note: Option<&str>| {
            bal(
                10,
                "4",
                acc,
                day,
                day,
                n,
                true,
                true,
                "Common",
                Some(shares),
                Some(di),
                note,
            )
        };
        let out = resolve_insider_holdings(vec![
            // As published: the direct row's gap was closed, so notes moved up.
            row("a1", "2026-03-02", 0, 9000.0, "D", Some("By LLC")),
            row("a1", "2026-03-02", 1, 500.0, "I", Some("By Trust")),
            row("a1", "2026-03-02", 2, 300.0, "I", None),
            // The next filing, read from the original document.
            row("a2", "2026-06-02", 0, 1000.0, "D", None),
            row("a2", "2026-06-02", 1, 400.0, "I", Some("By LLC")),
            row("a2", "2026-06-02", 2, 200.0, "I", Some("By Trust")),
        ]);
        let got: Vec<(f64, &str, Option<&str>)> = out
            .iter()
            .map(|h| (h.shares, h.detail.as_str(), h.not_repeated_in.as_deref()))
            .collect();
        // Without the repair the sold-down 9,000 would survive as its own line.
        assert_eq!(
            got,
            [
                (1000.0, "Common · owned directly · Form 4 holding", None),
                (
                    400.0,
                    "Common · owned indirectly · By LLC · Form 4 holding",
                    None
                ),
                (
                    200.0,
                    "Common · owned indirectly · By Trust · Form 4 holding",
                    None
                ),
            ]
        );
    }

    #[test]
    fn separate_direct_holdings_of_one_filing_all_stay_until_the_next_filing() {
        let row = |acc: &str, day: &str, n: i32, held: bool, shares: f64| {
            bal(
                10,
                "4",
                acc,
                day,
                day,
                n,
                held,
                true,
                "Common",
                Some(shares),
                Some("D"),
                None,
            )
        };
        let shares = |rows| -> Vec<f64> {
            resolve_insider_holdings(rows)
                .iter()
                .map(|h| h.shares)
                .collect()
        };
        let first = vec![
            // Two trades are one running balance; the holding rows are others.
            row("a1", "2026-03-02", 0, false, 120.0),
            row("a1", "2026-03-02", 1, false, 100.0),
            row("a1", "2026-03-02", 0, true, 9000.0),
            row("a1", "2026-03-02", 1, true, 700.0),
            // Repeats of a balance already stated are not another holding.
            row("a1", "2026-03-02", 2, true, 120.0),
            row("a1", "2026-03-02", 3, true, 700.0),
        ];
        assert_eq!(shares(first.clone()), [9000.0, 700.0, 100.0]);
        let mut later = first;
        later.push(row("a2", "2026-06-02", 0, false, 50.0));
        assert_eq!(shares(later), [50.0]);
    }

    #[test]
    fn one_class_worded_differently_is_one_class() {
        let same = |a: &str, b: &str| assert_eq!(class_key(a), class_key(b), "{a} / {b}");
        let apart = |a: &str, b: &str| assert_ne!(class_key(a), class_key(b), "{a} / {b}");
        same("Common", "Common Stock");
        same("COMMON  STOCK", "common shares");
        same("Common Stock", "Common Stock, par value $0.01 per share");
        same("Common Stock", "Common Stock $.01 par value");
        same("Common Stock", "Common Stock, $1 2/3 par value");
        same("Common Stock", "Common Stock, no par value");
        same("Class A Common Stock", "Common Class A");
        same("Class A Common Stock, $0.001 par value", "Class A Common");
        apart("Class A Common Stock", "Class B Common Stock");
        apart("Common Stock", "Class A Common Stock");
        apart("Common Stock", "Voting Common Stock");
        apart("Common Stock", "Common Units");
        apart("Common Stock", "Preferred Stock");
        apart("Common Stock", "Common Stock, par value $0.01, Series B");
        apart("Series 1", "Series 2");
        apart("Common Stock", "");
    }

    #[test]
    fn notes_stay_as_published_when_they_cannot_be_matched_to_indirect_rows() {
        let mut rows = vec![
            bal(
                10,
                "4",
                "a1",
                "2026-03-02",
                "2026-03-02",
                0,
                true,
                true,
                "Common",
                Some(9.0),
                Some("D"),
                Some("By LLC"),
            ),
            bal(
                10,
                "4",
                "a1",
                "2026-03-02",
                "2026-03-02",
                1,
                true,
                true,
                "Common",
                Some(5.0),
                Some("I"),
                None,
            ),
            bal(
                10,
                "4",
                "a1",
                "2026-03-02",
                "2026-03-02",
                2,
                true,
                true,
                "Common",
                Some(3.0),
                Some("I"),
                None,
            ),
        ];
        let before = rows.clone();
        restore_moved_notes(&mut rows);
        assert_eq!(rows, before);
    }

    #[test]
    fn direct_and_two_trusts_of_one_class_stay_separate_and_never_sum() {
        let rows = vec![
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                false,
                true,
                "Common Stock",
                Some(1000.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                true,
                true,
                "  common   stock ",
                Some(500.0),
                Some("I"),
                Some("By Trust A"),
            ),
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                1,
                true,
                true,
                "COMMON STOCK",
                Some(300.0),
                Some("I"),
                Some("By Trust B"),
            ),
        ];
        let out = resolve_insider_holdings(rows);
        assert_eq!(out.len(), 3);
        let got: Vec<(f64, bool, Option<&str>)> = out
            .iter()
            .map(|h| (h.shares, h.from_holding, h.not_repeated_in.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                (1000.0, false, None),
                (500.0, true, None),
                (300.0, true, None)
            ]
        );
        // join_holders never adds them together: largest single line (1000) wins.
        let joined = join_holders(
            out.into_iter()
                .map(|h| RawHolder {
                    cik: Some(h.owner_cik),
                    name: "Owner Example".into(),
                    roles: None,
                    source: HolderSource {
                        kind: "form4".into(),
                        as_of: h.as_of,
                        filed_on: h.filed_on,
                        shares: Some(h.shares),
                        percent: None,
                        detail: h.detail,
                        receipt: String::new(),
                        security_title: h.security_title,
                        not_repeated_in: h.not_repeated_in,
                        from_holding: h.from_holding,
                    },
                })
                .collect(),
        );
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].shares, 1000.0);
        assert_eq!(joined[0].sources.len(), 3);
    }

    #[test]
    fn two_share_classes_never_merge_and_omission_is_per_class() {
        let rows = vec![
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                false,
                true,
                "Class A Common Stock",
                Some(100.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                true,
                true,
                "Class A Common Stock",
                Some(200.0),
                Some("I"),
                Some("By Trust A"),
            ),
            bal(
                10,
                "4",
                "a2",
                "2026-04-01",
                "2026-04-02",
                0,
                false,
                true,
                "Class B Common Stock",
                Some(50.0),
                Some("D"),
                None,
            ),
        ];
        let out = resolve_insider_holdings(rows);
        assert_eq!(out.len(), 3);
        // Class B filing must NOT mark Class A lines as not repeated.
        assert!(out.iter().all(|h| h.not_repeated_in.is_none()));
    }

    #[test]
    fn omitted_line_in_later_filing_of_same_class_is_kept_and_marked() {
        let rows = vec![
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                false,
                true,
                "Common Stock",
                Some(100.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                true,
                true,
                "Common Stock",
                Some(200.0),
                Some("I"),
                Some("By Trust A"),
            ),
            // Later filing reports Common Stock directly, omits Trust A.
            bal(
                10,
                "4",
                "a2",
                "2026-04-01",
                "2026-04-03",
                0,
                false,
                true,
                "common stock",
                Some(150.0),
                Some("D"),
                None,
            ),
        ];
        let out = resolve_insider_holdings(rows);
        assert_eq!(out.len(), 2);
        let direct = out.iter().find(|h| h.shares == 150.0).unwrap();
        let trust = out.iter().find(|h| h.shares == 200.0).unwrap();
        assert_eq!(direct.not_repeated_in, None);
        assert_eq!(trust.not_repeated_in.as_deref(), Some("2026-04-03"));
        assert!(trust
            .detail
            .contains("not repeated in the later filing of 2026-04-03"));
    }

    #[test]
    fn balance_falling_to_zero_removes_only_that_line() {
        let rows = vec![
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                false,
                true,
                "Common Stock",
                Some(100.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                true,
                true,
                "Common Stock",
                Some(50.0),
                Some("I"),
                Some("By Trust A"),
            ),
            // Sells direct down to 0, keeps Trust A.
            bal(
                10,
                "4",
                "a2",
                "2026-04-01",
                "2026-04-02",
                0,
                false,
                true,
                "Common Stock",
                Some(0.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "4",
                "a2",
                "2026-04-01",
                "2026-04-02",
                0,
                true,
                true,
                "Common Stock",
                Some(50.0),
                Some("I"),
                Some("By Trust A"),
            ),
        ];
        let out = resolve_insider_holdings(rows);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].shares, 50.0);
        assert_eq!(out[0].not_repeated_in, None);
    }

    #[test]
    fn late_older_filing_does_not_beat_newer_balance_or_mark_omission() {
        let rows = vec![
            // Newer balance for 2026-04-01, filed 2026-04-02.
            bal(
                10,
                "4",
                "a1",
                "2026-04-01",
                "2026-04-02",
                0,
                false,
                true,
                "Common Stock",
                Some(900.0),
                Some("D"),
                None,
            ),
            // Late filing filed 2026-05-01 about an older trade on 2026-02-01.
            bal(
                10,
                "4",
                "a2",
                "2026-02-01",
                "2026-05-01",
                0,
                false,
                true,
                "Common Stock",
                Some(100.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "4",
                "a2",
                "2026-02-01",
                "2026-05-01",
                0,
                true,
                true,
                "Common Stock",
                Some(50.0),
                Some("I"),
                Some("By Old Trust"),
            ),
        ];
        let out = resolve_insider_holdings(rows);
        assert_eq!(out.len(), 2);
        let direct = out.iter().find(|h| h.shares == 900.0).unwrap();
        let old_trust = out.iter().find(|h| h.shares == 50.0).unwrap();
        assert_eq!(direct.as_of, "2026-04-01");
        assert_eq!(direct.not_repeated_in, None);
        // Old Trust WAS omitted from the newer-dated filing of 2026-04-02.
        assert_eq!(old_trust.not_repeated_in.as_deref(), Some("2026-04-02"));
    }

    #[test]
    fn missing_title_missing_nature_and_value_only_holding() {
        let rows = vec![
            bal(
                10,
                "3",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                true,
                true,
                "",
                Some(40.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "3",
                "a1",
                "2026-03-01",
                "2026-03-02",
                1,
                true,
                true,
                "Common Stock",
                Some(60.0),
                Some("I"),
                None,
            ),
            // Value-only holding (shares = None): must not show as 0 or hide prior Trust A balance.
            bal(
                10,
                "4",
                "a2",
                "2026-03-10",
                "2026-03-11",
                0,
                true,
                true,
                "Common Stock",
                Some(75.0),
                Some("I"),
                Some("By Trust A"),
            ),
            bal(
                10,
                "4",
                "a3",
                "2026-04-10",
                "2026-04-11",
                0,
                true,
                true,
                "Common Stock",
                None,
                Some("I"),
                Some("By Trust A"),
            ),
        ];
        let out = resolve_insider_holdings(rows);
        assert_eq!(out.len(), 3);
        let no_title = out.iter().find(|h| h.shares == 40.0).unwrap();
        assert_eq!(no_title.security_title, None);
        assert!(no_title.detail.contains("Share class not stated"));
        assert!(no_title.detail.contains("Form 3 holding"));
        let no_nature = out.iter().find(|h| h.shares == 60.0).unwrap();
        assert!(no_nature.detail.contains("nature not stated"));
        let trust = out.iter().find(|h| h.shares == 75.0).unwrap();
        // Trust A was mentioned in a3 (value-only), so it is NOT falsely marked omitted.
        assert_eq!(trust.not_repeated_in, None);
    }

    #[test]
    fn legacy_unloaded_filing_uses_prior_rule_until_reloaded_with_details() {
        // Before reload: details_loaded = false keeps latest per direct/indirect.
        let legacy = vec![
            bal(
                10,
                "4",
                "a1",
                "2026-03-01",
                "2026-03-02",
                0,
                false,
                false,
                "",
                Some(100.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "4",
                "a2",
                "2026-03-05",
                "2026-03-06",
                0,
                false,
                false,
                "",
                Some(250.0),
                Some("D"),
                None,
            ),
        ];
        let out_old = resolve_insider_holdings(legacy);
        assert_eq!(out_old.len(), 1);
        assert_eq!(out_old[0].shares, 250.0);
        assert_eq!(out_old[0].detail, "owned directly");
        assert_eq!(out_old[0].security_title, None);

        // Mix: legacy direct row on 03-05 + detailed direct row on 03-05 -> no double count.
        let mixed = vec![
            bal(
                10,
                "4",
                "a1",
                "2026-03-05",
                "2026-03-06",
                0,
                false,
                false,
                "",
                Some(250.0),
                Some("D"),
                None,
            ),
            bal(
                10,
                "4",
                "a1",
                "2026-03-05",
                "2026-03-06",
                0,
                false,
                true,
                "Common Stock",
                Some(250.0),
                Some("D"),
                None,
            ),
        ];
        let out_mix = resolve_insider_holdings(mixed);
        assert_eq!(out_mix.len(), 1);
        assert_eq!(out_mix[0].security_title.as_deref(), Some("Common Stock"));
    }

    #[test]
    fn stale_not_repeated_line_does_not_set_headline_when_unmarked_exists() {
        let mut stale = raw("form4", Some(10), "Owner", 5_000.0, "2026-03-01");
        stale.source.not_repeated_in = Some("2026-04-01".into());
        let current = raw("form4", Some(10), "Owner", 1_200.0, "2026-04-01");
        let lines = join_holders(vec![stale, current]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].shares, 1_200.0);

        let mut all_stale_a = raw("form4", Some(11), "Owner B", 300.0, "2026-02-01");
        all_stale_a.source.not_repeated_in = Some("2026-03-01".into());
        let mut all_stale_b = raw("form4", Some(11), "Owner B", 900.0, "2026-02-15");
        all_stale_b.source.not_repeated_in = Some("2026-03-01".into());
        let lines_b = join_holders(vec![all_stale_a, all_stale_b]);
        assert_eq!(lines_b[0].shares, 900.0);
        assert!(lines_b[0]
            .sources
            .iter()
            .all(|s| s.not_repeated_in.as_deref() == Some("2026-03-01")));
    }

    #[test]
    fn multi_day_filing_holding_row_uses_filing_latest_date_for_ordering_and_omission() {
        // Filing 1 (accepted Dec 1): trade on Dec 2 for Trust A (1000).
        let mut f1 = bal(
            10,
            "4",
            "f1",
            "2026-12-02",
            "2026-12-01",
            0,
            false,
            true,
            "Common Stock",
            Some(1_000.0),
            Some("I"),
            Some("By Trust A"),
        );
        f1.accepted_at = "2026-12-01T18:00:00.000000Z".into();
        // Filing 2 (accepted Dec 3): trades Dec 1..Dec 3 (direct), plus Trust A
        // holding dated period_of_report Dec 1 (1500). It is strictly later than f1.
        let mut f2_t1 = bal(
            10,
            "4",
            "f2",
            "2026-12-01",
            "2026-12-03",
            0,
            false,
            true,
            "Common Stock",
            Some(100.0),
            Some("D"),
            None,
        );
        f2_t1.accepted_at = "2026-12-03T18:00:00.000000Z".into();
        let mut f2_t2 = bal(
            10,
            "4",
            "f2",
            "2026-12-03",
            "2026-12-03",
            1,
            false,
            true,
            "Common Stock",
            Some(120.0),
            Some("D"),
            None,
        );
        f2_t2.accepted_at = "2026-12-03T18:00:00.000000Z".into();
        let mut f2_h = bal(
            10,
            "4",
            "f2",
            "2026-12-01",
            "2026-12-03",
            0,
            true,
            true,
            "Common Stock",
            Some(1_500.0),
            Some("I"),
            Some("By Trust A"),
        );
        f2_h.accepted_at = "2026-12-03T18:00:00.000000Z".into();
        // Filing 3 (late, accepted Dec 10): older period Nov 10 for Trust A (500).
        let mut f3_late = bal(
            10,
            "4",
            "f3",
            "2026-11-10",
            "2026-12-10",
            0,
            true,
            true,
            "Common Stock",
            Some(500.0),
            Some("I"),
            Some("By Trust A"),
        );
        f3_late.accepted_at = "2026-12-10T18:00:00.000000Z".into();

        let out = resolve_insider_holdings(vec![f1, f2_t1, f2_t2, f2_h, f3_late]);
        assert_eq!(out.len(), 2);
        let trust = out
            .iter()
            .find(|h| h.detail.contains("By Trust A"))
            .unwrap();
        // f2's holding (period Dec 1, filing max Dec 3) beats f1 (Dec 2) AND beats late f3 (Nov 10),
        // and is NOT marked as not repeated in f1.
        assert_eq!(trust.shares, 1_500.0);
        assert_eq!(trust.accession, "f2");
        assert_eq!(trust.not_repeated_in, None);
    }

    #[test]
    fn loaded_3a_correcting_one_line_keeps_original_other_holdings() {
        // Original 3: Class A direct (100), Class A Trust 1 (200), Class B Trust 2 (300).
        // 3/A (same date, accepted later) corrects only Class A direct (150).
        let mut o1 = bal(
            10,
            "3",
            "orig",
            "2026-03-01",
            "2026-03-01",
            0,
            true,
            true,
            "Class A Common",
            Some(100.0),
            Some("D"),
            None,
        );
        o1.accepted_at = "2026-03-01T14:00:00.000000Z".into();
        let mut o2 = bal(
            10,
            "3",
            "orig",
            "2026-03-01",
            "2026-03-01",
            1,
            true,
            true,
            "Class A Common",
            Some(200.0),
            Some("I"),
            Some("By Trust 1"),
        );
        o2.accepted_at = "2026-03-01T14:00:00.000000Z".into();
        let mut o3 = bal(
            10,
            "3",
            "orig",
            "2026-03-01",
            "2026-03-01",
            2,
            true,
            true,
            "Class B Common",
            Some(300.0),
            Some("I"),
            Some("By Trust 2"),
        );
        o3.accepted_at = "2026-03-01T14:00:00.000000Z".into();
        let mut a1 = bal(
            10,
            "3/A",
            "amend",
            "2026-03-01",
            "2026-03-05",
            0,
            true,
            true,
            "Class A Common",
            Some(150.0),
            Some("D"),
            None,
        );
        a1.accepted_at = "2026-03-05T14:00:00.000000Z".into();

        let out = resolve_insider_holdings(vec![o1, o2, o3, a1]);
        assert_eq!(out.len(), 3);
        let d = out
            .iter()
            .find(|h| h.detail.contains("owned directly"))
            .unwrap();
        let t1 = out
            .iter()
            .find(|h| h.detail.contains("By Trust 1"))
            .unwrap();
        let t2 = out
            .iter()
            .find(|h| h.detail.contains("By Trust 2"))
            .unwrap();
        assert_eq!(
            (d.shares, d.accession.as_str(), d.not_repeated_in.as_deref()),
            (150.0, "amend", None)
        );
        assert_eq!(
            (
                t1.shares,
                t1.accession.as_str(),
                t1.not_repeated_in.as_deref()
            ),
            (200.0, "orig", Some("2026-03-05"))
        );
        assert_eq!(
            (
                t2.shares,
                t2.accession.as_str(),
                t2.not_repeated_in.as_deref()
            ),
            (300.0, "orig", None)
        );
    }

    #[test]
    fn schedule13_keeps_distinct_share_classes_and_exits_zero_shares() {
        let srow = |cik: Option<i64>,
                    name: &str,
                    class: &str,
                    shares: Option<f64>,
                    pct: Option<f64>,
                    sub: &str,
                    acc: &str,
                    filed: &str| RawStakeRow {
            name: name.into(),
            cik,
            shares,
            percent: pct,
            person_type: None,
            submission: sub.into(),
            schedule: "D".into(),
            event: None,
            accession: acc.into(),
            filer: cik.unwrap_or(1),
            filed: filed.into(),
            class_title: class.into(),
        };
        let (out, listed, exited) = select_stake_rows(vec![
            // Same holder reports Class A and Class B separately: both survive.
            srow(
                Some(10),
                "Fund X",
                "Class A Common Stock",
                Some(500.0),
                Some(6.2),
                "SCHEDULE 13D",
                "0000000010-26-000002",
                "2026-05-02",
            ),
            srow(
                Some(10),
                "Fund X",
                "Class B Common Stock",
                Some(300.0),
                Some(5.1),
                "SCHEDULE 13D",
                "0000000010-26-000001",
                "2026-05-01",
            ),
            // Older filing of Class A (reworded par value) is superseded.
            srow(
                Some(10),
                "Fund X",
                "Class A Common Stock, $0.001 par value",
                Some(400.0),
                Some(5.0),
                "SCHEDULE 13D",
                "0000000010-26-000000",
                "2026-04-01",
            ),
            // Zero shares with no percent counts as exited, not active.
            srow(
                Some(20),
                "Fund Y",
                "Common Stock",
                Some(0.0),
                None,
                "SCHEDULE 13D/A",
                "0000000020-26-000001",
                "2026-05-03",
            ),
            // Same-holder plain common stock keeps the simple submission label.
            srow(
                Some(30),
                "Fund Z",
                "Common Stock",
                Some(100.0),
                Some(7.0),
                "SCHEDULE 13D",
                "0000000030-26-000001",
                "2026-05-04",
            ),
        ]);
        assert_eq!(listed, 3);
        assert_eq!(exited, 1);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].source.detail, "SCHEDULE 13D · Class A Common Stock");
        assert_eq!(out[1].source.detail, "SCHEDULE 13D · Class B Common Stock");
        assert_eq!(out[2].source.detail, "SCHEDULE 13D");
    }
}
