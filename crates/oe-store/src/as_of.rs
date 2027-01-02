//! Then vs. now: a company's insider ledger as the public could see it at the
//! end of one US Eastern day, set against what is known about that same day
//! today.
//!
//! The ledger is append-only and every row carries the moment it became
//! public (`known_at`, the SEC acceptance time) next to the date it happened
//! (`transaction_date`), and an amendment's rows point at the rows they
//! supersede (ADR 0002, ADR 0005). So the past can be replayed exactly:
//!
//! * **then**: rows dated in the year up to the day, accepted before the end of
//!   the day, and not superseded by a row accepted before the end of the day
//!   (the same rule as the SQL function `insider_transaction_as_of`);
//! * **now**: rows dated in the same year that no row supersedes today.
//!
//! [`compare`] (pure, tested without a database) says what hindsight changed:
//! rows filed after the day ([`Comparison::late`]), rows corrected by a later
//! amendment with each changed field ([`Comparison::corrections`]), and each
//! insider's reported holding on the day, then and now
//! ([`Comparison::holdings`]). Amendments filed after the day that were not
//! applied, with the linker's reason, come from `amendment_link`.
//!
//! Bulk-loaded filings know only their filing date (ADR 0008); their
//! acceptance is 23:59:59 US Eastern of that date, so they are never seen
//! too early, and a receipt marks them `filing_date_only`.

use crate::db::StoreError;
use crate::people::Receipt;
use oe_core::text::identity_tokens;
use postgres::Client;
use std::borrow::Cow;
use std::collections::HashMap;

/// The year of trades the view covers, ending on the chosen day.
pub const WINDOW_DAYS: i32 = 365;
/// Each list is cut to this many rows; its total is reported apart.
pub const LIST_CAP: usize = 200;
/// First day of structured XML Schedules 13D and 13G on EDGAR (ADR 0009).
pub const SCHEDULE13_XML_START: &str = "2024-12-23";
/// Numbers in bulk data sets have two decimals (ADR 0008): a smaller gap
/// between two versions of a row is rounding, not a correction.
const SAME_NUMBER: f64 = 0.006;

/// One ledger row with its receipt.
#[derive(Debug, Clone, PartialEq)]
pub struct AsOfRow {
    pub id: i64,
    pub accession: String,
    pub row_in_filing: i32,
    pub owner_cik: i64,
    /// As written in the row's own filing.
    pub owner_name: Option<String>,
    pub derivative: bool,
    pub transaction_date: String,
    pub code: String,
    pub shares: Option<f64>,
    pub price: Option<f64>,
    pub acquired_disposed: Option<String>,
    pub shares_after: Option<f64>,
    pub direct_indirect: Option<String>,
    pub form_type: String,
    /// The SEC acceptance time, UTC (`YYYY-MM-DDTHH:MM:SSZ`); compares as text.
    pub known_at: String,
    pub supersedes_id: Option<i64>,
    pub receipt: Receipt,
}

/// A row public on the day, and the version of it that stands today.
#[derive(Debug, Clone, PartialEq)]
pub struct Correction {
    pub before: AsOfRow,
    pub after: AsOfRow,
    /// Fields whose value changed: `transaction_date`, `code`, `shares`,
    /// `price`, `acquired_disposed`, `shares_after`, `direct_indirect`,
    /// `derivative`.
    pub changed: Vec<&'static str>,
}

/// An insider's latest reported holding on or before the day, from one row.
#[derive(Debug, Clone, PartialEq)]
pub struct HoldingPoint {
    pub shares: f64,
    pub transaction_date: String,
    pub receipt: Receipt,
}

/// One insider's holding (direct or indirect) on the day, then and now;
/// listed only when the two differ.
#[derive(Debug, Clone, PartialEq)]
pub struct HoldingChange {
    pub owner_cik: i64,
    pub owner_name: Option<String>,
    pub direct_indirect: Option<String>,
    pub then: Option<HoldingPoint>,
    pub now: Option<HoldingPoint>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Comparison {
    /// Rows dated on or before the day that became public after it (not
    /// corrections of rows public then).
    pub late: Vec<AsOfRow>,
    pub corrections: Vec<Correction>,
    /// Rows replaced by an amendment that repeated every value.
    pub restated_unchanged: usize,
    pub holdings: Vec<HoldingChange>,
    pub holdings_same: usize,
}

/// An amendment filed after the day that the ledger did not apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldBack {
    pub amendment: Receipt,
    pub original_accession: Option<String>,
    /// `held_back` (it does not restate the report) or `ambiguous` (more
    /// than one report could be the one it amends).
    pub outcome: String,
    pub reason: String,
}

/// One reporting person inside a Schedule 13D or 13G filing.
#[derive(Debug, Clone, PartialEq)]
pub struct StakePerson {
    pub name: String,
    /// 13D only; a 13G XML carries no reporting-person CIK.
    pub cik: Option<i64>,
    pub aggregate_shares: Option<f64>,
    pub percent_of_class: Option<f64>,
    pub person_type: Option<String>,
}

/// One Schedule 13D, 13D/A, 13G or 13G/A filing for an issuer, with its
/// reporting persons in document order.
#[derive(Debug, Clone, PartialEq)]
pub struct StakeFiling {
    pub accession: String,
    /// `SCHEDULE 13D`, `SCHEDULE 13D/A`, `SCHEDULE 13G` or `SCHEDULE 13G/A`.
    pub submission_type: String,
    /// `"D"` or `"G"`.
    pub schedule: String,
    pub amendment_no: Option<i32>,
    pub previous_accession: Option<String>,
    pub class_title: String,
    /// Date of event (`YYYY-MM-DD`), when stated in the XML.
    pub event_date: Option<String>,
    /// Submitting filer CIK (`filing.filer_cik`); equals `issuer_cik` only when
    /// the filing named no filer.
    pub filer_cik: i64,
    /// SEC acceptance time in UTC (`YYYY-MM-DDTHH:MM:SSZ`), or `None` when
    /// only the filing date (`receipt.known_on`) is known.
    pub known_at: Option<String>,
    pub receipt: Receipt,
    pub persons: Vec<StakePerson>,
}

/// One holder's (or joint filing group's) stake as stated by one 13D/G filing.
/// Joint filers report the same block of shares, so one filing produces one
/// point using the largest stated percentage and share count, not the sum.
#[derive(Debug, Clone, PartialEq)]
pub struct StakePoint {
    pub holder_name: String,
    pub holder_cik: Option<i64>,
    /// Number of reporting persons on the filing (> 1 for a joint filing).
    pub reporting_persons: usize,
    pub submission_type: String,
    pub schedule: String,
    pub class_title: String,
    pub event_date: Option<String>,
    pub shares: Option<f64>,
    pub percent: Option<f64>,
    /// Whole days from `event_date` to `receipt.known_on`, when `event_date` is stated.
    pub days_after_event: Option<i32>,
    pub receipt: Receipt,
}

/// One large-stake holder whose position on `as_of` reads differently with
/// filings accepted after `as_of` (an event dated on or before `as_of` that
/// became public later).
#[derive(Debug, Clone, PartialEq)]
pub struct StakeChange {
    pub holder_name: String,
    pub holder_cik: Option<i64>,
    /// What the public saw at the end of `as_of` (`None` if no prior filing was public).
    pub then: Option<StakePoint>,
    /// What is known about `as_of` today.
    pub now: StakePoint,
    /// `new` (crossed 5% on or before the day, filed later), `exited` (dropped
    /// below 5% on or before the day, filed later), or `changed` (updated by a
    /// later filing with an event on or before the day).
    pub kind: &'static str,
}

/// Pure result of comparing 13D/G stakes as known on `as_of` vs. today.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StakeComparison {
    /// Holders publicly known to hold 5% or more (or unstated percent) at the
    /// end of `as_of`, largest percent first.
    pub then: Vec<StakePoint>,
    /// Holders publicly known to have already dropped below 5% by the end of `as_of`.
    pub exited_then: usize,
    /// Holders whose stake on `as_of` reads differently with filings accepted
    /// after `as_of` whose event date is on or before `as_of`.
    pub changes: Vec<StakeChange>,
    /// Holders publicly known 5%+ on `as_of` whose latest statement for that
    /// day is unchanged today.
    pub unchanged: usize,
    /// Filings accepted after `as_of` with no `event_date` (left out rather
    /// than guessed).
    pub undated_after: usize,
}

/// The whole answer for one company and day. Lists are cut to [`LIST_CAP`].
#[derive(Debug, Clone, PartialEq)]
pub struct CompanyAsOf {
    pub issuer_cik: i64,
    pub as_of: String,
    /// First trade date covered (the day minus [`WINDOW_DAYS`] plus one).
    pub window_from: String,
    /// The end of the day, US Eastern, as UTC: rows accepted before it were
    /// public then.
    pub cutoff: String,
    pub then_total: usize,
    pub then_rows: Vec<AsOfRow>,
    pub late_total: usize,
    pub corrections_total: usize,
    pub holdings_total: usize,
    pub comparison: Comparison,
    pub held_back_total: usize,
    pub held_back: Vec<HeldBack>,
    pub stakes_then_total: usize,
    pub stakes_changes_total: usize,
    pub stakes: StakeComparison,
}

fn differs(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => false,
        (Some(x), Some(y)) => (x - y).abs() > SAME_NUMBER,
        _ => true,
    }
}

/// The fields in which two versions of a row differ.
pub fn changed_fields(a: &AsOfRow, b: &AsOfRow) -> Vec<&'static str> {
    let mut out = Vec::new();
    if a.transaction_date != b.transaction_date {
        out.push("transaction_date");
    }
    if a.code != b.code {
        out.push("code");
    }
    if differs(a.shares, b.shares) {
        out.push("shares");
    }
    if differs(a.price, b.price) {
        out.push("price");
    }
    if a.acquired_disposed != b.acquired_disposed {
        out.push("acquired_disposed");
    }
    if differs(a.shares_after, b.shares_after) {
        out.push("shares_after");
    }
    if a.direct_indirect != b.direct_indirect {
        out.push("direct_indirect");
    }
    if a.derivative != b.derivative {
        out.push("derivative");
    }
    out
}

type HoldingKey = (i64, Option<String>);

/// Each insider's latest non-derivative holding dated on or before `as_of`.
fn holdings_of<'a>(
    rows: impl Iterator<Item = &'a AsOfRow>,
    as_of: &str,
) -> HashMap<HoldingKey, &'a AsOfRow> {
    let mut best: HashMap<HoldingKey, &AsOfRow> = HashMap::new();
    for r in rows {
        if r.derivative || r.shares_after.is_none() || r.transaction_date.as_str() > as_of {
            continue;
        }
        let key = (r.owner_cik, r.direct_indirect.clone());
        let order = |x: &AsOfRow| {
            (
                x.transaction_date.clone(),
                x.known_at.clone(),
                x.accession.clone(),
                x.row_in_filing,
            )
        };
        match best.get(&key) {
            Some(old) if order(old) >= order(r) => {}
            _ => {
                best.insert(key, r);
            }
        }
    }
    best
}

fn point(r: &AsOfRow) -> HoldingPoint {
    HoldingPoint {
        shares: r.shares_after.unwrap_or(0.0),
        transaction_date: r.transaction_date.clone(),
        receipt: r.receipt.clone(),
    }
}

/// What hindsight changed for the day `as_of`.
///
/// * `then`: the rows public at `cutoff` (UTC text, same format as
///   `known_at`);
/// * `finals`: for a row of `then` that a later row supersedes, the version
///   that stands today (keyed by the `then` row's id);
/// * `priors`: for a row of `now` accepted after `cutoff` that supersedes a
///   row public at `cutoff`, that public version (keyed by the `now` row's
///   id). It catches corrections whose old version lies outside the window,
///   such as a trade filed with the wrong year;
/// * `now`: the rows dated in the window that nothing supersedes today.
pub fn compare(
    then: &[AsOfRow],
    finals: &HashMap<i64, AsOfRow>,
    priors: &HashMap<i64, AsOfRow>,
    now: &[AsOfRow],
    as_of: &str,
    cutoff: &str,
) -> Comparison {
    let mut successors: std::collections::HashSet<i64> = finals.values().map(|r| r.id).collect();
    successors.extend(priors.keys().copied());
    let mut late: Vec<AsOfRow> = now
        .iter()
        .filter(|r| r.known_at.as_str() >= cutoff && !successors.contains(&r.id))
        .filter(|r| r.transaction_date.as_str() <= as_of)
        .cloned()
        .collect();
    // The longest wait between the trade and its filing first.
    let lag = |r: &AsOfRow| -> i32 {
        match (
            r.transaction_date.parse::<oe_core::Date>(),
            r.known_at.get(..10).unwrap_or("").parse::<oe_core::Date>(),
        ) {
            (Ok(t), Ok(k)) => t.days_until(k),
            _ => 0,
        }
    };
    late.sort_by(|a, b| {
        lag(b)
            .cmp(&lag(a))
            .then_with(|| a.accession.cmp(&b.accession))
            .then_with(|| a.row_in_filing.cmp(&b.row_in_filing))
    });
    let mut corrections = Vec::new();
    let mut restated_unchanged = 0usize;
    let mut pairs: Vec<(&AsOfRow, &AsOfRow)> = then
        .iter()
        .filter_map(|t| finals.get(&t.id).map(|f| (t, f)))
        .filter(|(t, f)| t.id != f.id)
        .collect();
    let paired: std::collections::HashSet<i64> = pairs.iter().map(|(t, _)| t.id).collect();
    let by_id: HashMap<i64, &AsOfRow> = now.iter().map(|r| (r.id, r)).collect();
    let mut extra: Vec<(&AsOfRow, &AsOfRow)> = priors
        .iter()
        .filter(|(_, p)| !paired.contains(&p.id))
        .filter_map(|(now_id, p)| by_id.get(now_id).map(|n| (p, *n)))
        .collect();
    extra.sort_by_key(|(p, _)| p.id);
    pairs.extend(extra);
    for (t, f) in pairs {
        let changed = changed_fields(t, f);
        if changed.is_empty() {
            restated_unchanged += 1;
        } else {
            corrections.push(Correction {
                before: t.clone(),
                after: f.clone(),
                changed,
            });
        }
    }
    corrections.sort_by(|a, b| {
        a.after
            .known_at
            .cmp(&b.after.known_at)
            .then_with(|| a.before.accession.cmp(&b.before.accession))
            .then_with(|| a.before.row_in_filing.cmp(&b.before.row_in_filing))
    });
    let then_h = holdings_of(then.iter(), as_of);
    let now_h = holdings_of(now.iter(), as_of);
    let mut keys: Vec<&HoldingKey> = then_h.keys().chain(now_h.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut holdings = Vec::new();
    let mut holdings_same = 0usize;
    for k in keys {
        let a = then_h.get(k).copied();
        let b = now_h.get(k).copied();
        if !differs(
            a.and_then(|r| r.shares_after),
            b.and_then(|r| r.shares_after),
        ) {
            holdings_same += 1;
            continue;
        }
        holdings.push(HoldingChange {
            owner_cik: k.0,
            owner_name: b.or(a).and_then(|r| r.owner_name.clone()),
            direct_indirect: k.1.clone(),
            then: a.map(point),
            now: b.map(point),
        });
    }
    let gap = |h: &HoldingChange| {
        let x = h.then.as_ref().map_or(0.0, |p| p.shares);
        let y = h.now.as_ref().map_or(0.0, |p| p.shares);
        (y - x).abs()
    };
    holdings.sort_by(|a, b| {
        gap(b)
            .total_cmp(&gap(a))
            .then(a.owner_cik.cmp(&b.owner_cik))
    });
    Comparison {
        late,
        corrections,
        restated_unchanged,
        holdings,
        holdings_same,
    }
}

/// Formats seconds since 1970 (UTC) as `YYYY-MM-DDTHH:MM:SSZ`.
fn unix_to_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400) as i32;
    let rem = secs.rem_euclid(86_400);
    let date = oe_core::Date::from_ymd(1970, 1, 1)
        .expect("epoch")
        .add_days(days);
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    format!("{date}T{h:02}:{m:02}:{s:02}Z")
}

/// The exclusive end of US Eastern calendar day `as_of` (`YYYY-MM-DD`),
/// expressed in UTC (`YYYY-MM-DDTHH:MM:SSZ`), following US daylight saving
/// rules: `05:00:00Z` the next day in EST and `04:00:00Z` in EDT.
pub fn eastern_cutoff_utc(as_of: &str) -> Option<String> {
    let day: oe_core::Date = as_of.parse().ok()?;
    let next = day.add_days(1);
    let secs = oe_core::eastern_to_unix(&format!("{next}T00:00:00"))?;
    Some(unix_to_utc(secs))
}

/// `23:59:59` US Eastern on `day` (`YYYY-MM-DD`) in UTC, matching ADR 0008 for
/// filings whose acceptance time of day is not known.
fn eastern_day_end_inclusive_utc(day: &str) -> Option<String> {
    let secs = oe_core::eastern_to_unix(&format!("{day}T23:59:59"))?;
    Some(unix_to_utc(secs))
}

fn stake_name_key(name: &str) -> String {
    let mut t = identity_tokens(name);
    t.sort();
    t.join(" ")
}

/// The share class named in a filer's free-text class title: `class a`,
/// `series b`, `preferred`, or empty for plain common stock. One holder can
/// report two classes of one company, and those are two stakes; wording such
/// as par value must not split one stake in two.
pub(crate) fn stake_class_key(title: &str) -> String {
    let lower = title.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut key: Vec<&str> = Vec::new();
    for pair in words.windows(2) {
        let label = pair[1].len() == 1 || pair[1].chars().all(|c| c.is_ascii_digit());
        if matches!(pair[0], "class" | "series") && label {
            key.extend(pair);
            break;
        }
    }
    if words
        .iter()
        .any(|w| matches!(*w, "preferred" | "preference"))
    {
        key.push("preferred");
    }
    key.join(" ")
}

fn is_stake_public_then(f: &StakeFiling, as_of: &str, cutoff: &str) -> bool {
    if f.receipt.filing_date_only {
        f.receipt.known_on.as_str() <= as_of
    } else if let Some(ts) = f.known_at.as_deref() {
        ts < cutoff
    } else {
        f.receipt.known_on.as_str() <= as_of
    }
}

/// Representative person on a filing: largest percent, then largest shares,
/// then non-individual, then document order.
fn primary_person(persons: &[StakePerson]) -> Option<&StakePerson> {
    persons
        .iter()
        .enumerate()
        .fold(None, |best: Option<(usize, &StakePerson)>, (idx, p)| {
            let better = match best {
                None => true,
                Some((b_idx, b)) => {
                    let pct_cmp = match (p.percent_of_class, b.percent_of_class) {
                        (Some(x), Some(y)) => x.total_cmp(&y),
                        (Some(_), None) => std::cmp::Ordering::Greater,
                        (None, Some(_)) => std::cmp::Ordering::Less,
                        (None, None) => std::cmp::Ordering::Equal,
                    };
                    let sh_cmp = match (p.aggregate_shares, b.aggregate_shares) {
                        (Some(x), Some(y)) => x.total_cmp(&y),
                        (Some(_), None) => std::cmp::Ordering::Greater,
                        (None, Some(_)) => std::cmp::Ordering::Less,
                        (None, None) => std::cmp::Ordering::Equal,
                    };
                    let ent_p = p.person_type.as_deref() != Some("IN");
                    let ent_b = b.person_type.as_deref() != Some("IN");
                    pct_cmp
                        .then(sh_cmp)
                        .then(ent_p.cmp(&ent_b))
                        .then(b_idx.cmp(&idx))
                        .is_gt()
                }
            };
            if better {
                Some((idx, p))
            } else {
                best
            }
        })
        .map(|(_, p)| p)
}

fn to_stake_point(f: &StakeFiling, issuer_cik: i64) -> StakePoint {
    let rep = primary_person(&f.persons);
    let percent = f
        .persons
        .iter()
        .filter_map(|p| p.percent_of_class)
        .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |x| x.max(v))));
    let shares = rep.and_then(|p| p.aggregate_shares).or_else(|| {
        f.persons
            .iter()
            .filter_map(|p| p.aggregate_shares)
            .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |x| x.max(v))))
    });
    let holder_cik = (f.filer_cik > 0 && f.filer_cik != issuer_cik)
        .then_some(f.filer_cik)
        .or_else(|| {
            rep.and_then(|p| p.cik)
                .filter(|&c| c > 0 && c != issuer_cik)
        });
    let holder_name = rep
        .map(|p| p.name.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            holder_cik.map_or_else(|| "Unknown holder".into(), |c| format!("CIK {c}"))
        });
    let days_after_event = f.event_date.as_deref().and_then(|e| {
        let ev: oe_core::Date = e.parse().ok()?;
        let kn: oe_core::Date = f.receipt.known_on.parse().ok()?;
        Some(ev.days_until(kn))
    });
    StakePoint {
        holder_name,
        holder_cik,
        reporting_persons: f.persons.len(),
        submission_type: f.submission_type.clone(),
        schedule: f.schedule.clone(),
        class_title: f.class_title.clone(),
        event_date: f.event_date.clone(),
        shares,
        percent,
        days_after_event,
        receipt: f.receipt.clone(),
    }
}

pub(crate) fn is_stake_below_five(percent: Option<f64>, shares: Option<f64>) -> bool {
    percent.is_some_and(|pct| pct < 5.0) || (percent.is_none() && shares.is_some_and(|s| s <= 0.0))
}

fn is_below_five(p: &StakePoint) -> bool {
    is_stake_below_five(p.percent, p.shares)
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            if ra < rb {
                self.parent[rb] = ra;
            } else {
                self.parent[ra] = rb;
            }
        }
    }
}

/// Compares a company's Schedule 13D/G stakes as publicly known at the end of
/// US Eastern day `as_of` against what is known about `as_of` today.
///
/// * Each filing (even with multiple joint reporting persons) represents one
///   stake using the largest stated percentage and share count, so joint
///   filers are never counted twice.
/// * Filings of the same holder/group are linked by `previous_accession`,
///   non-issuer submitting `filer_cik`, shared non-individual reporting-person
///   CIK, or (when a filing carries no non-issuer CIK) unique normalized name.
///   Apart from `previous_accession`, a link needs the same share class.
/// * Filings accepted before the US Eastern end of `as_of` (or with
///   `known_on <= as_of` when `filing_date_only`) are public then.
/// * Filings accepted after `as_of` enter the "now" picture only when their
///   stated `event_date` is on or before `as_of`. Later filings with no
///   `event_date` are counted in `undated_after` rather than guessed.
pub fn compare_stakes(filings: &[StakeFiling], issuer_cik: i64, as_of: &str) -> StakeComparison {
    let Some(cutoff) = eastern_cutoff_utc(as_of) else {
        return StakeComparison::default();
    };
    if filings.is_empty() {
        return StakeComparison::default();
    }

    let mut uf = UnionFind::new(filings.len());
    let mut by_acc: HashMap<&str, usize> = HashMap::new();
    let mut by_cik: HashMap<(i64, String), usize> = HashMap::new();
    let mut name_ciks: HashMap<(String, String), Option<i64>> = HashMap::new();
    let mut by_name_cik: HashMap<(String, String), usize> = HashMap::new();
    let mut by_name_nocik: HashMap<(String, String), usize> = HashMap::new();

    for (i, f) in filings.iter().enumerate() {
        by_acc.insert(f.accession.as_str(), i);
    }
    for (i, f) in filings.iter().enumerate() {
        if let Some(prev) = f.previous_accession.as_deref() {
            if let Some(&j) = by_acc.get(prev) {
                uf.union(i, j);
            }
        }
        let class = stake_class_key(&f.class_title);
        let mut ciks: Vec<i64> = Vec::new();
        if f.filer_cik > 0 && f.filer_cik != issuer_cik {
            ciks.push(f.filer_cik);
        }
        for p in &f.persons {
            if let Some(c) = p.cik {
                if c > 0
                    && c != issuer_cik
                    && (p.person_type.as_deref() != Some("IN") || ciks.is_empty())
                {
                    ciks.push(c);
                }
            }
        }
        for c in &ciks {
            if let Some(&j) = by_cik.get(&(*c, class.clone())) {
                uf.union(i, j);
            } else {
                by_cik.insert((*c, class.clone()), i);
            }
        }
        if let Some(rep) = primary_person(&f.persons) {
            let key = (stake_name_key(&rep.name), class);
            if !key.0.is_empty() && !ciks.is_empty() {
                let first_cik = ciks[0];
                name_ciks
                    .entry(key.clone())
                    .and_modify(|v| {
                        if *v != Some(first_cik) {
                            *v = None;
                        }
                    })
                    .or_insert(Some(first_cik));
                by_name_cik.entry(key).or_insert(i);
            }
        }
    }
    // Filings that carry no non-issuer CIK match by normalized primary name
    // when unambiguous.
    for (i, f) in filings.iter().enumerate() {
        let has_cik = (f.filer_cik > 0 && f.filer_cik != issuer_cik)
            || f.persons
                .iter()
                .any(|p| p.cik.is_some_and(|c| c > 0 && c != issuer_cik));
        if has_cik {
            continue;
        }
        let Some(rep) = primary_person(&f.persons) else {
            continue;
        };
        let key = (stake_name_key(&rep.name), stake_class_key(&f.class_title));
        if key.0.is_empty() {
            continue;
        }
        if name_ciks.get(&key).copied().flatten().is_some() {
            if let Some(&j) = by_name_cik.get(&key) {
                uf.union(i, j);
            }
        } else if let Some(&j) = by_name_nocik.get(&key) {
            uf.union(i, j);
        } else {
            by_name_nocik.insert(key, i);
        }
    }

    let mut groups: HashMap<usize, Vec<&StakeFiling>> = HashMap::new();
    let mut undated_after = 0usize;
    for (i, f) in filings.iter().enumerate() {
        if !is_stake_public_then(f, as_of, &cutoff) && f.event_date.is_none() {
            undated_after += 1;
        }
        groups.entry(uf.find(i)).or_default().push(f);
    }

    let filing_order = |f: &StakeFiling| -> (String, String, i32, String) {
        // An event dated after its own filing is a typing slip; it must not
        // outrank every later amendment.
        let known_on = f.receipt.known_on.as_str();
        let eff_date = f.event_date.as_deref().unwrap_or(known_on);
        let eff_date = eff_date.min(known_on).to_string();
        let known_key: Cow<'_, str> = if f.receipt.filing_date_only || f.known_at.is_none() {
            eastern_day_end_inclusive_utc(&f.receipt.known_on)
                .map(Cow::Owned)
                .unwrap_or_else(|| Cow::Borrowed(f.receipt.known_on.as_str()))
        } else {
            Cow::Borrowed(f.known_at.as_deref().unwrap_or(""))
        };
        (
            eff_date,
            known_key.into_owned(),
            f.amendment_no.unwrap_or(0),
            f.accession.clone(),
        )
    };

    let mut out = StakeComparison {
        undated_after,
        ..StakeComparison::default()
    };

    let mut roots: Vec<usize> = groups.keys().copied().collect();
    roots.sort_unstable();
    for root in roots {
        let fs = &groups[&root];
        let best_then = fs
            .iter()
            .copied()
            .filter(|f| is_stake_public_then(f, as_of, &cutoff))
            .max_by(|a, b| filing_order(a).cmp(&filing_order(b)));
        let best_now = fs
            .iter()
            .copied()
            .filter(|f| {
                is_stake_public_then(f, as_of, &cutoff)
                    || f.event_date.as_deref().is_some_and(|d| d <= as_of)
            })
            .max_by(|a, b| filing_order(a).cmp(&filing_order(b)));

        let then_pt = best_then.map(|f| to_stake_point(f, issuer_cik));
        let now_pt = best_now.map(|f| to_stake_point(f, issuer_cik));
        let then_active = then_pt.as_ref().is_some_and(|p| !is_below_five(p));
        let now_active = now_pt.as_ref().is_some_and(|p| !is_below_five(p));

        if let Some(ref tp) = then_pt {
            if then_active {
                out.then.push(tp.clone());
            } else {
                out.exited_then += 1;
            }
        }

        if !then_active && !now_active {
            continue;
        }
        let same_filing =
            best_then.map(|f| f.accession.as_str()) == best_now.map(|f| f.accession.as_str());
        if same_filing {
            out.unchanged += 1;
            continue;
        }
        let Some(now) = now_pt else {
            continue;
        };
        let kind = match (then_active, now_active) {
            (false, true) => "new",
            (true, false) => "exited",
            (true, true) => "changed",
            (false, false) => unreachable!(),
        };
        let holder_cik = now
            .holder_cik
            .or_else(|| then_pt.as_ref().and_then(|t| t.holder_cik));
        out.changes.push(StakeChange {
            holder_name: now.holder_name.clone(),
            holder_cik,
            then: then_pt,
            now,
            kind,
        });
    }

    let pct_desc = |a: &StakePoint, b: &StakePoint| {
        match (b.percent, a.percent) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| match (b.shares, a.shares) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => std::cmp::Ordering::Equal,
        })
        .then_with(|| a.holder_name.cmp(&b.holder_name))
        .then_with(|| a.receipt.accession.cmp(&b.receipt.accession))
    };
    out.then.sort_by(pct_desc);
    out.changes.sort_by(|a, b| {
        match (b.now.days_after_event, a.now.days_after_event) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| pct_desc(&a.now, &b.now))
    });
    out
}

const UTC_FORMAT: &str = "'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'";

pub(crate) fn row_select() -> String {
    format!(
        "t.id, t.accession, t.row_in_filing, t.owner_cik,
         (SELECT r.owner_name FROM filing_owner_role r
           WHERE r.accession = t.accession AND r.owner_cik = t.owner_cik
           ORDER BY r.position LIMIT 1),
         t.is_derivative, t.transaction_date::text, t.code,
         t.shares::float8, t.price_per_share::float8, t.acquired_disposed::text,
         t.shares_after::float8, t.direct_indirect::text,
         f.form_type, f.filer_cik,
         (f.accepted_at AT TIME ZONE 'America/New_York')::date::text, f.source,
         to_char(t.known_at AT TIME ZONE 'UTC', {UTC_FORMAT}), t.supersedes_id"
    )
}

pub(crate) fn read_row(r: &postgres::Row, at: usize) -> AsOfRow {
    let accession: String = r.get(at + 1);
    let filer_cik: i64 = r.get(at + 14);
    let source: String = r.get(at + 16);
    AsOfRow {
        id: r.get(at),
        receipt: Receipt {
            url: oe_edgar::filing_folder_url(filer_cik as u64, &accession.replace('-', "")),
            accession: accession.clone(),
            known_on: r.get(at + 15),
            filing_date_only: source == "bulk",
        },
        accession,
        row_in_filing: r.get(at + 2),
        owner_cik: r.get(at + 3),
        owner_name: r.get(at + 4),
        derivative: r.get(at + 5),
        transaction_date: r.get(at + 6),
        code: r.get(at + 7),
        shares: r.get(at + 8),
        price: r.get(at + 9),
        acquired_disposed: r.get(at + 10),
        shares_after: r.get(at + 11),
        direct_indirect: r.get(at + 12),
        form_type: r.get(at + 13),
        known_at: r.get(at + 17),
        supersedes_id: r.get(at + 18),
    }
}

/// Then vs. now for one company and US Eastern day (`YYYY-MM-DD`). `None`
/// when the day is after today (US Eastern): nothing about it can be
/// "then" yet.
pub fn company_as_of(
    client: &mut Client,
    issuer_cik: i64,
    as_of: &str,
) -> Result<Option<CompanyAsOf>, StoreError> {
    let head = client.query_one(
        &format!(
            "SELECT $1::text::date > (now() AT TIME ZONE 'America/New_York')::date,
                    ($1::text::date - {} + 1)::text,
                    to_char((($1::text::date + 1)::timestamp AT TIME ZONE 'America/New_York')
                            AT TIME ZONE 'UTC', {UTC_FORMAT}),
                    (($1::text::date + 1)::timestamp AT TIME ZONE 'America/New_York')",
            WINDOW_DAYS
        ),
        &[&as_of],
    )?;
    let future: bool = head.get(0);
    if future {
        return Ok(None);
    }
    let window_from: String = head.get(1);
    let cutoff: String = head.get(2);
    let cutoff_ts: std::time::SystemTime = head.get(3);
    let window = "t.issuer_cik = $1
                  AND t.transaction_date >= $2::text::date
                  AND t.transaction_date <= $3::text::date";
    let then: Vec<AsOfRow> = client
        .query(
            &format!(
                "SELECT {} FROM insider_transaction t JOIN filing f ON f.accession = t.accession
                 WHERE {window} AND t.known_at < $4
                   AND NOT EXISTS (SELECT 1 FROM insider_transaction n
                                   WHERE n.supersedes_id = t.id AND n.known_at < $4)
                 ORDER BY t.known_at DESC, t.accession, t.row_in_filing",
                row_select()
            ),
            &[&issuer_cik, &window_from, &as_of, &cutoff_ts],
        )?
        .iter()
        .map(|r| read_row(r, 0))
        .collect();
    let now: Vec<AsOfRow> = client
        .query(
            &format!(
                "SELECT {} FROM insider_transaction t JOIN filing f ON f.accession = t.accession
                 WHERE {window}
                   AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)",
                row_select()
            ),
            &[&issuer_cik, &window_from, &as_of],
        )?
        .iter()
        .map(|r| read_row(r, 0))
        .collect();
    let then_ids: Vec<i64> = then.iter().map(|r| r.id).collect();
    let mut finals: HashMap<i64, AsOfRow> = HashMap::new();
    for r in client.query(
        &format!(
            "WITH RECURSIVE chain(start_id, id) AS (
                 SELECT id, id FROM insider_transaction WHERE id = ANY($1)
                 UNION ALL
                 SELECT c.start_id, n.id FROM chain c
                 JOIN insider_transaction n ON n.supersedes_id = c.id
             )
             SELECT c.start_id, {} FROM chain c
             JOIN insider_transaction t ON t.id = c.id
             JOIN filing f ON f.accession = t.accession
             WHERE c.start_id <> c.id
               AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)",
            row_select()
        ),
        &[&then_ids],
    )? {
        let start: i64 = r.get(0);
        let row = read_row(&r, 1);
        // A row superseded twice over keeps the version accepted last.
        match finals.get(&start) {
            Some(old) if old.known_at >= row.known_at => {}
            _ => {
                finals.insert(start, row);
            }
        }
    }
    // Rows accepted after the day that supersede a row public on the day,
    // and that public version, wherever its date fell.
    let mut priors: HashMap<i64, AsOfRow> = HashMap::new();
    let late_ids: Vec<i64> = now
        .iter()
        .filter(|r| r.supersedes_id.is_some() && r.known_at >= cutoff)
        .map(|r| r.id)
        .collect();
    for r in client.query(
        &format!(
            "WITH RECURSIVE back(start_id, id, prev) AS (
                 SELECT t.id, t.id, t.supersedes_id FROM insider_transaction t WHERE t.id = ANY($1)
                 UNION ALL
                 SELECT b.start_id, p.id, p.supersedes_id FROM back b
                 JOIN insider_transaction p ON p.id = b.prev
             )
             SELECT DISTINCT ON (b.start_id) b.start_id, {} FROM back b
             JOIN insider_transaction t ON t.id = b.id
             JOIN filing f ON f.accession = t.accession
             WHERE b.start_id <> b.id AND t.known_at < $2
             ORDER BY b.start_id, t.known_at DESC",
            row_select()
        ),
        &[&late_ids, &cutoff_ts],
    )? {
        priors.insert(r.get(0), read_row(&r, 1));
    }
    let then_accessions: Vec<String> = {
        let mut v: Vec<String> = then.iter().map(|r| r.accession.clone()).collect();
        v.sort();
        v.dedup();
        v
    };
    // Links name the first report, so an applied amendment also stands for it.
    let mut held_back: Vec<HeldBack> = client
        .query(
            "SELECT l.amendment_accession, fa.filer_cik,
                    (fa.accepted_at AT TIME ZONE 'America/New_York')::date::text, fa.source,
                    l.original_accession, l.outcome, l.reason
             FROM amendment_link l
             JOIN filing fa ON fa.accession = l.amendment_accession
             WHERE fa.accepted_at >= $3
               AND ((l.outcome = 'held_back' AND (l.original_accession = ANY($4)
                        OR l.original_accession IN (
                            SELECT a.original_accession FROM amendment_link a
                            WHERE a.outcome = 'loaded' AND a.amendment_accession = ANY($4))))
                 OR (l.outcome = 'ambiguous' AND EXISTS (
                        SELECT 1 FROM ownership_filing o
                        WHERE o.accession = l.amendment_accession AND o.issuer_cik = $1
                          AND o.date_of_original_submission >= $2::text::date
                          AND o.date_of_original_submission <= $5::text::date)))
             ORDER BY fa.accepted_at, l.amendment_accession",
            &[
                &issuer_cik,
                &window_from,
                &cutoff_ts,
                &then_accessions,
                &as_of,
            ],
        )?
        .iter()
        .map(|r| {
            let accession: String = r.get(0);
            let filer: i64 = r.get(1);
            let source: String = r.get(3);
            HeldBack {
                amendment: Receipt {
                    url: oe_edgar::filing_folder_url(filer as u64, &accession.replace('-', "")),
                    accession,
                    known_on: r.get(2),
                    filing_date_only: source == "bulk",
                },
                original_accession: r.get(4),
                outcome: r.get(5),
                reason: r.get(6),
            }
        })
        .collect();
    let stake_rows = client.query(
        &format!(
            "SELECT s.accession, s.submission_type, s.schedule::text, s.amendment_no,
                    s.previous_accession, s.class_title, s.event_date::text,
                    f.filer_cik,
                    (f.accepted_at AT TIME ZONE 'America/New_York')::date::text,
                    f.source,
                    to_char(f.accepted_at AT TIME ZONE 'UTC', {UTC_FORMAT})
             FROM schedule13_filing s
             JOIN filing f ON f.accession = s.accession
             WHERE s.issuer_cik = $1
             ORDER BY f.accepted_at, s.accession"
        ),
        &[&issuer_cik],
    )?;
    let stake_accessions: Vec<String> = stake_rows.iter().map(|r| r.get(0)).collect();
    let mut persons_by_acc: HashMap<String, Vec<StakePerson>> = HashMap::new();
    if !stake_accessions.is_empty() {
        for r in client.query(
            "SELECT p.accession, p.name, p.cik, p.aggregate_shares::float8,
                    p.percent_of_class::float8, p.person_type
             FROM schedule13_person p
             WHERE p.accession = ANY($1)
             ORDER BY p.accession, p.position",
            &[&stake_accessions],
        )? {
            let acc: String = r.get(0);
            persons_by_acc.entry(acc).or_default().push(StakePerson {
                name: r.get(1),
                cik: r.get(2),
                aggregate_shares: r.get(3),
                percent_of_class: r.get(4),
                person_type: r.get(5),
            });
        }
    }
    let stake_filings: Vec<StakeFiling> = stake_rows
        .iter()
        .map(|r| {
            let accession: String = r.get(0);
            let filer_cik: i64 = r.get(7);
            let source: String = r.get(9);
            let known_utc: String = r.get(10);
            let date_only = source == "bulk";
            let persons = persons_by_acc.remove(&accession).unwrap_or_default();
            StakeFiling {
                receipt: Receipt {
                    url: oe_edgar::filing_folder_url(filer_cik as u64, &accession.replace('-', "")),
                    accession: accession.clone(),
                    known_on: r.get(8),
                    filing_date_only: date_only,
                },
                accession,
                submission_type: r.get(1),
                schedule: r.get(2),
                amendment_no: r.get(3),
                previous_accession: r.get(4),
                class_title: r.get(5),
                event_date: r.get(6),
                filer_cik,
                known_at: (!date_only).then_some(known_utc),
                persons,
            }
        })
        .collect();
    let mut stakes = compare_stakes(&stake_filings, issuer_cik, as_of);
    let stakes_then_total = stakes.then.len();
    let stakes_changes_total = stakes.changes.len();
    stakes.then.truncate(LIST_CAP);
    stakes.changes.truncate(LIST_CAP);

    let mut comparison = compare(&then, &finals, &priors, &now, as_of, &cutoff);
    let late_total = comparison.late.len();
    let corrections_total = comparison.corrections.len();
    let holdings_total = comparison.holdings.len();
    let held_back_total = held_back.len();
    comparison.late.truncate(LIST_CAP);
    comparison.corrections.truncate(LIST_CAP);
    comparison.holdings.truncate(LIST_CAP);
    held_back.truncate(LIST_CAP);
    let then_total = then.len();
    let mut then_rows = then;
    then_rows.truncate(LIST_CAP);
    Ok(Some(CompanyAsOf {
        issuer_cik,
        as_of: as_of.to_string(),
        window_from,
        cutoff,
        then_total,
        then_rows,
        late_total,
        corrections_total,
        holdings_total,
        comparison,
        held_back_total,
        held_back,
        stakes_then_total,
        stakes_changes_total,
        stakes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, owner: i64, date: &str, known: &str) -> AsOfRow {
        AsOfRow {
            id,
            accession: format!("0000000000-26-{id:06}"),
            row_in_filing: 0,
            owner_cik: owner,
            owner_name: Some(format!("Owner {owner}")),
            derivative: false,
            transaction_date: date.into(),
            code: "P".into(),
            shares: Some(100.0),
            price: Some(10.0),
            acquired_disposed: Some("A".into()),
            shares_after: Some(1000.0),
            direct_indirect: Some("D".into()),
            form_type: "4".into(),
            known_at: known.into(),
            supersedes_id: None,
            receipt: Receipt {
                accession: format!("0000000000-26-{id:06}"),
                url: String::new(),
                known_on: known[..10].into(),
                filing_date_only: false,
            },
        }
    }

    const DAY: &str = "2026-03-02";
    const CUTOFF: &str = "2026-03-03T05:00:00Z";

    #[test]
    fn nothing_changed_when_today_knows_the_same_rows() {
        let a = row(1, 10, "2026-02-27", "2026-03-02T21:00:00Z");
        let c = compare(
            std::slice::from_ref(&a),
            &HashMap::new(),
            &HashMap::new(),
            std::slice::from_ref(&a),
            DAY,
            CUTOFF,
        );
        assert!(c.late.is_empty() && c.corrections.is_empty() && c.holdings.is_empty());
        assert_eq!(c.holdings_same, 1);
    }

    #[test]
    fn a_trade_filed_after_the_day_is_late_and_moves_the_holding() {
        let a = row(1, 10, "2026-02-10", "2026-02-11T21:00:00Z");
        let mut b = row(2, 10, "2026-02-27", "2026-03-20T21:00:00Z");
        b.shares_after = Some(1500.0);
        // Dated after the day: never part of "on that day", even today.
        let mut after = row(3, 10, "2026-03-05", "2026-03-06T21:00:00Z");
        after.shares_after = Some(9.0);
        let c = compare(
            std::slice::from_ref(&a),
            &HashMap::new(),
            &HashMap::new(),
            &[a.clone(), b.clone(), after],
            DAY,
            CUTOFF,
        );
        assert_eq!(c.late, vec![b]);
        assert_eq!(c.holdings.len(), 1);
        let h = &c.holdings[0];
        assert_eq!(h.then.as_ref().unwrap().shares, 1000.0);
        assert_eq!(h.now.as_ref().unwrap().shares, 1500.0);
    }

    #[test]
    fn the_end_of_the_day_is_exclusive() {
        let on_time = row(1, 10, "2026-03-02", "2026-03-03T04:59:59Z");
        let next_day = row(2, 11, "2026-03-02", "2026-03-03T05:00:00Z");
        let c = compare(
            std::slice::from_ref(&on_time),
            &HashMap::new(),
            &HashMap::new(),
            &[on_time.clone(), next_day.clone()],
            DAY,
            CUTOFF,
        );
        assert_eq!(c.late, vec![next_day]);
    }

    #[test]
    fn a_correction_lists_each_changed_field_and_is_not_late() {
        let a = row(1, 10, "2026-02-20", "2026-02-21T21:00:00Z");
        let mut fixed = row(2, 10, "2026-02-20", "2026-03-10T21:00:00Z");
        fixed.supersedes_id = Some(1);
        fixed.shares = Some(1000.0);
        fixed.shares_after = Some(1900.0);
        fixed.code = "S".into();
        let finals = HashMap::from([(1, fixed.clone())]);
        let c = compare(&[a], &finals, &HashMap::new(), &[fixed], DAY, CUTOFF);
        assert!(c.late.is_empty());
        assert_eq!(c.corrections.len(), 1);
        assert_eq!(
            c.corrections[0].changed,
            vec!["code", "shares", "shares_after"]
        );
        assert_eq!(c.holdings.len(), 1);
    }

    #[test]
    fn a_restatement_with_the_same_values_is_counted_not_listed() {
        let a = row(1, 10, "2026-02-20", "2026-02-21T21:00:00Z");
        let mut same = row(2, 10, "2026-02-20", "2026-03-10T21:00:00Z");
        same.supersedes_id = Some(1);
        // Two-decimal rounding of a bulk data set is not a change.
        same.price = Some(10.004);
        let finals = HashMap::from([(1, same.clone())]);
        let c = compare(&[a], &finals, &HashMap::new(), &[same], DAY, CUTOFF);
        assert!(c.corrections.is_empty());
        assert_eq!(c.restated_unchanged, 1);
        assert!(c.holdings.is_empty());
    }

    #[test]
    fn holdings_use_the_latest_row_and_skip_derivatives() {
        let older = row(1, 10, "2026-01-05", "2026-01-06T21:00:00Z");
        let mut newer = row(2, 10, "2026-02-05", "2026-02-06T21:00:00Z");
        newer.shares_after = Some(700.0);
        let mut option = row(3, 10, "2026-02-25", "2026-03-20T21:00:00Z");
        option.derivative = true;
        option.shares_after = Some(5.0);
        let then = vec![older.clone(), newer.clone()];
        let now = vec![older, newer, option.clone()];
        let c = compare(&then, &HashMap::new(), &HashMap::new(), &now, DAY, CUTOFF);
        // The late option grant is listed, but holdings count only shares.
        assert_eq!(c.late, vec![option]);
        assert!(c.holdings.is_empty());
        assert_eq!(c.holdings_same, 1);
    }

    #[test]
    fn an_insider_known_only_today_has_no_holding_then() {
        let late = row(5, 20, "2026-02-27", "2026-04-01T21:00:00Z");
        let c = compare(&[], &HashMap::new(), &HashMap::new(), &[late], DAY, CUTOFF);
        assert_eq!(c.holdings.len(), 1);
        assert!(c.holdings[0].then.is_none());
        assert_eq!(c.holdings[0].now.as_ref().unwrap().shares, 1000.0);
    }

    #[test]
    fn a_wrong_year_fixed_later_is_a_correction_not_a_late_filing() {
        // Public on time but dated a year early, so outside the window then.
        let typo = row(1, 10, "2025-01-31", "2026-02-02T21:00:00Z");
        let mut fixed = row(2, 10, "2026-01-31", "2026-03-20T21:00:00Z");
        fixed.supersedes_id = Some(1);
        let priors = HashMap::from([(2, typo)]);
        let c = compare(&[], &HashMap::new(), &priors, &[fixed], DAY, CUTOFF);
        assert!(c.late.is_empty());
        assert_eq!(c.corrections.len(), 1);
        assert_eq!(c.corrections[0].changed, vec!["transaction_date"]);
    }

    fn person(name: &str, cik: Option<i64>, shares: Option<f64>, pct: Option<f64>) -> StakePerson {
        StakePerson {
            name: name.into(),
            cik,
            aggregate_shares: shares,
            percent_of_class: pct,
            person_type: Some("IA".into()),
        }
    }

    fn stake_filing(
        acc: &str,
        sub: &str,
        event: Option<&str>,
        filer: i64,
        known_at: Option<&str>,
        known_on: &str,
        persons: Vec<StakePerson>,
    ) -> StakeFiling {
        StakeFiling {
            accession: acc.into(),
            submission_type: sub.into(),
            schedule: if sub.contains("13D") { "D" } else { "G" }.into(),
            amendment_no: None,
            previous_accession: None,
            class_title: "Common Stock".into(),
            event_date: event.map(str::to_string),
            filer_cik: filer,
            known_at: known_at.map(str::to_string),
            receipt: Receipt {
                accession: acc.into(),
                url: String::new(),
                known_on: known_on.into(),
                filing_date_only: known_at.is_none(),
            },
            persons,
        }
    }

    #[test]
    fn stake_amendment_accepted_the_day_after_changes_the_day() {
        let initial = stake_filing(
            "0000000010-26-000001",
            "SCHEDULE 13D",
            Some("2026-01-20"),
            10,
            Some("2026-01-23T20:00:00Z"),
            "2026-01-23",
            vec![person(
                "Alpha Fund LP",
                Some(10),
                Some(600_000.0),
                Some(6.0),
            )],
        );
        let mut amend = stake_filing(
            "0000000010-26-000002",
            "SCHEDULE 13D/A",
            Some("2026-02-09"),
            10,
            Some("2026-02-11T15:00:00Z"),
            "2026-02-11",
            vec![person(
                "Alpha Fund LP",
                Some(10),
                Some(920_000.0),
                Some(9.2),
            )],
        );
        amend.amendment_no = Some(1);
        let c = compare_stakes(&[initial, amend], 99, "2026-02-10");
        assert_eq!(c.then.len(), 1);
        assert_eq!(c.then[0].percent, Some(6.0));
        assert_eq!(c.then[0].shares, Some(600_000.0));
        assert_eq!(c.changes.len(), 1);
        let ch = &c.changes[0];
        assert_eq!(ch.kind, "changed");
        assert_eq!(ch.then.as_ref().unwrap().percent, Some(6.0));
        assert_eq!(ch.now.percent, Some(9.2));
        assert_eq!(ch.now.days_after_event, Some(2));
        assert_eq!(c.unchanged, 0);
    }

    #[test]
    fn stake_event_before_the_day_filed_later_is_shown_with_days_passed() {
        let filed_after = stake_filing(
            "0000000020-26-000001",
            "SCHEDULE 13D",
            Some("2026-02-05"),
            20,
            Some("2026-02-17T21:00:00Z"),
            "2026-02-17",
            vec![person(
                "Beta Capital LLC",
                Some(20),
                Some(840_000.0),
                Some(8.4),
            )],
        );
        // Event after the chosen day: excluded from both then and now.
        let future_event = stake_filing(
            "0000000030-26-000001",
            "SCHEDULE 13G",
            Some("2026-02-15"),
            30,
            Some("2026-02-20T21:00:00Z"),
            "2026-02-20",
            vec![person("Gamma Advisers", None, Some(700_000.0), Some(7.0))],
        );
        // Later filing with no event date: counted, never guessed.
        let undated = stake_filing(
            "0000000040-26-000001",
            "SCHEDULE 13G",
            None,
            40,
            Some("2026-02-18T21:00:00Z"),
            "2026-02-18",
            vec![person("Delta Trust", None, Some(550_000.0), Some(5.5))],
        );
        let c = compare_stakes(&[filed_after, future_event, undated], 99, "2026-02-10");
        assert!(c.then.is_empty());
        assert_eq!(c.changes.len(), 1);
        let ch = &c.changes[0];
        assert_eq!(ch.kind, "new");
        assert!(ch.then.is_none());
        assert_eq!(ch.now.holder_name, "Beta Capital LLC");
        assert_eq!(ch.now.percent, Some(8.4));
        assert_eq!(ch.now.days_after_event, Some(12));
        assert_eq!(c.undated_after, 1);
    }

    #[test]
    fn joint_filers_are_not_counted_twice_within_or_across_filings() {
        // One joint filing with four persons (like a fund + manager + parent).
        let joint = stake_filing(
            "0000000050-26-000001",
            "SCHEDULE 13G",
            Some("2025-12-31"),
            50,
            Some("2026-02-01T18:00:00Z"),
            "2026-02-01",
            vec![
                person("Fund Trust", None, Some(1_600_000.0), Some(5.5)),
                person("Parent Advisers Inc.", None, Some(1_760_000.0), Some(5.8)),
                person("Parent Holdings Inc.", None, Some(1_760_000.0), Some(5.8)),
                person("Ultimate Parent", None, Some(1_760_000.0), Some(5.8)),
            ],
        );
        // Amendment submitted by the other entity CIK in a 13D group.
        let d_orig = stake_filing(
            "0000000060-26-000001",
            "SCHEDULE 13D",
            Some("2026-01-10"),
            60,
            Some("2026-01-15T18:00:00Z"),
            "2026-01-15",
            vec![
                person("Opp Fund LP", Some(60), Some(1_000_000.0), Some(7.0)),
                person("Opp Manager LLC", Some(61), Some(1_000_000.0), Some(7.0)),
            ],
        );
        let d_amend = stake_filing(
            "0000000061-26-000002",
            "SCHEDULE 13D/A",
            Some("2026-02-08"),
            61,
            Some("2026-02-12T18:00:00Z"),
            "2026-02-12",
            vec![
                person("Opp Manager LLC", Some(61), Some(1_200_000.0), Some(8.4)),
                person("Opp Fund LP", Some(60), Some(1_200_000.0), Some(8.4)),
            ],
        );
        let c = compare_stakes(&[joint, d_orig, d_amend], 99, "2026-02-10");
        // Two stakes, never six.
        assert_eq!(c.then.len(), 2);
        assert_eq!(c.then[0].holder_name, "Opp Fund LP");
        assert_eq!(c.then[0].percent, Some(7.0));
        assert_eq!(c.then[0].reporting_persons, 2);
        assert_eq!(c.then[1].holder_name, "Parent Advisers Inc.");
        assert_eq!(c.then[1].percent, Some(5.8));
        assert_eq!(c.then[1].shares, Some(1_760_000.0));
        assert_eq!(c.then[1].reporting_persons, 4);
        assert_eq!(c.unchanged, 1);
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes[0].kind, "changed");
        assert_eq!(c.changes[0].then.as_ref().unwrap().percent, Some(7.0));
        assert_eq!(c.changes[0].now.percent, Some(8.4));
    }

    #[test]
    fn two_share_classes_of_one_holder_stay_two_stakes() {
        let filing = |acc: &str, class: &str, day: &str, pct: f64| {
            let mut f = stake_filing(
                acc,
                "SCHEDULE 13G",
                Some(day),
                10,
                None,
                day,
                vec![person("Alpha Fund LP", None, None, Some(pct))],
            );
            f.class_title = class.into();
            f
        };
        let all = [
            filing(
                "1",
                "Class A Common Stock, $0.01 par value",
                "2026-01-05",
                6.0,
            ),
            filing("2", "CLASS B COMMON STOCK", "2026-01-06", 8.0),
            filing("3", "Class A common shares", "2026-01-20", 7.0),
        ];
        let c = compare_stakes(&all, 99, "2026-02-10");
        let pcts: Vec<_> = c.then.iter().map(|p| p.percent).collect();
        assert_eq!(pcts, [Some(8.0), Some(7.0)]);
        assert_eq!(stake_class_key("Common Stock, par value $0.01"), "");
        assert_eq!(
            stake_class_key("Series 1 Preferred Stock"),
            "series 1 preferred"
        );
    }

    #[test]
    fn an_event_dated_after_its_filing_does_not_outrank_a_later_amendment() {
        let filing = |acc: &str, event: &str, known: &str, pct: f64| {
            let who = vec![person("Alpha Fund LP", None, None, Some(pct))];
            stake_filing(acc, "SCHEDULE 13G", Some(event), 10, None, known, who)
        };
        let all = [
            filing("1", "2062-01-05", "2026-01-07", 6.0),
            filing("2", "2026-01-20", "2026-01-22", 7.0),
        ];
        let c = compare_stakes(&all, 99, "2026-02-10");
        assert_eq!(c.then[0].percent, Some(7.0));
    }

    #[test]
    fn stake_exits_before_and_after_public_cutoff() {
        // Exited before the day and already public then: counted as exited_then, not listed.
        let old_in = stake_filing(
            "0000000070-25-000001",
            "SCHEDULE 13G",
            Some("2025-09-30"),
            70,
            Some("2025-11-10T18:00:00Z"),
            "2025-11-10",
            vec![person("Early Exit LLC", None, Some(600_000.0), Some(6.0))],
        );
        let old_out = stake_filing(
            "0000000070-26-000002",
            "SCHEDULE 13G/A",
            Some("2025-12-31"),
            70,
            Some("2026-01-20T18:00:00Z"),
            "2026-01-20",
            vec![person("Early Exit LLC", None, Some(0.0), Some(0.0))],
        );
        // Publicly over 5% on 2026-02-10, but dropped below 5% on 2026-02-08 (filed 2026-02-13).
        let hidden_in = stake_filing(
            "0000000080-25-000001",
            "SCHEDULE 13D",
            Some("2025-11-01"),
            80,
            Some("2025-11-05T18:00:00Z"),
            "2025-11-05",
            vec![person(
                "Quiet Seller LP",
                Some(80),
                Some(750_000.0),
                Some(7.5),
            )],
        );
        let hidden_out = stake_filing(
            "0000000080-26-000002",
            "SCHEDULE 13D/A",
            Some("2026-02-08"),
            80,
            Some("2026-02-13T18:00:00Z"),
            "2026-02-13",
            vec![person(
                "Quiet Seller LP",
                Some(80),
                Some(210_000.0),
                Some(2.1),
            )],
        );
        let c = compare_stakes(&[old_in, old_out, hidden_in, hidden_out], 99, "2026-02-10");
        assert_eq!(c.exited_then, 1);
        assert_eq!(c.then.len(), 1);
        assert_eq!(c.then[0].holder_name, "Quiet Seller LP");
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes[0].kind, "exited");
        assert_eq!(c.changes[0].then.as_ref().unwrap().percent, Some(7.5));
        assert_eq!(c.changes[0].now.percent, Some(2.1));
        assert_eq!(c.changes[0].now.days_after_event, Some(5));
    }

    #[test]
    fn eastern_day_end_respects_standard_and_daylight_saving_time() {
        // Winter (EST, UTC-5): end of 2026-02-10 is 2026-02-11T05:00:00Z.
        assert_eq!(
            eastern_cutoff_utc("2026-02-10").as_deref(),
            Some("2026-02-11T05:00:00Z")
        );
        // Spring forward on 2026-03-08: day ends in EDT (UTC-4), 2026-03-09T04:00:00Z.
        assert_eq!(
            eastern_cutoff_utc("2026-03-07").as_deref(),
            Some("2026-03-08T05:00:00Z")
        );
        assert_eq!(
            eastern_cutoff_utc("2026-03-08").as_deref(),
            Some("2026-03-09T04:00:00Z")
        );
        // Summer (EDT, UTC-4): end of 2026-07-10 is 2026-07-11T04:00:00Z.
        assert_eq!(
            eastern_cutoff_utc("2026-07-10").as_deref(),
            Some("2026-07-11T04:00:00Z")
        );
        // Fall back on 2026-11-01: day ends in EST (UTC-5), 2026-11-02T05:00:00Z.
        assert_eq!(
            eastern_cutoff_utc("2026-10-31").as_deref(),
            Some("2026-11-01T04:00:00Z")
        );
        assert_eq!(
            eastern_cutoff_utc("2026-11-01").as_deref(),
            Some("2026-11-02T05:00:00Z")
        );

        // Summer test: 23:30 EDT = 03:30Z (public then); 00:30 EDT = 04:30Z (next day, not public!).
        let before_midnight_edt = stake_filing(
            "0000000090-26-000001",
            "SCHEDULE 13D",
            Some("2026-07-08"),
            90,
            Some("2026-07-11T03:30:00Z"),
            "2026-07-10",
            vec![person(
                "Summer Before LLC",
                Some(90),
                Some(600_000.0),
                Some(6.0),
            )],
        );
        let after_midnight_edt = stake_filing(
            "0000000091-26-000001",
            "SCHEDULE 13D",
            Some("2026-07-08"),
            91,
            Some("2026-07-11T04:30:00Z"),
            "2026-07-11",
            vec![person(
                "Summer After LLC",
                Some(91),
                Some(650_000.0),
                Some(6.5),
            )],
        );
        let summer = compare_stakes(&[before_midnight_edt, after_midnight_edt], 99, "2026-07-10");
        assert_eq!(summer.then.len(), 1);
        assert_eq!(summer.then[0].holder_name, "Summer Before LLC");
        assert_eq!(summer.changes.len(), 1);
        assert_eq!(summer.changes[0].holder_name, "Summer After LLC");
        assert_eq!(summer.changes[0].kind, "new");

        // Winter test: 23:30 EST = 04:30Z (public then); 00:30 EST = 05:30Z (next day).
        let before_midnight_est = stake_filing(
            "0000000092-26-000001",
            "SCHEDULE 13D",
            Some("2026-02-08"),
            92,
            Some("2026-02-11T04:30:00Z"),
            "2026-02-10",
            vec![person(
                "Winter Before LLC",
                Some(92),
                Some(600_000.0),
                Some(6.0),
            )],
        );
        let after_midnight_est = stake_filing(
            "0000000093-26-000001",
            "SCHEDULE 13D",
            Some("2026-02-08"),
            93,
            Some("2026-02-11T05:30:00Z"),
            "2026-02-11",
            vec![person(
                "Winter After LLC",
                Some(93),
                Some(650_000.0),
                Some(6.5),
            )],
        );
        let winter = compare_stakes(&[before_midnight_est, after_midnight_est], 99, "2026-02-10");
        assert_eq!(winter.then.len(), 1);
        assert_eq!(winter.then[0].holder_name, "Winter Before LLC");
        assert_eq!(winter.changes.len(), 1);
        assert_eq!(winter.changes[0].holder_name, "Winter After LLC");
    }

    #[test]
    fn filing_with_only_a_filing_date_counts_on_that_day_and_not_before() {
        let f = stake_filing(
            "0000000095-26-000001",
            "SCHEDULE 13G",
            Some("2026-02-01"),
            95,
            None,
            "2026-02-10",
            vec![person("Date Only Fund", None, Some(520_000.0), Some(5.2))],
        );
        // Day before the filing date: not public yet, appears in hindsight changes.
        let before = compare_stakes(std::slice::from_ref(&f), 99, "2026-02-09");
        assert!(before.then.is_empty());
        assert_eq!(before.changes.len(), 1);
        assert_eq!(before.changes[0].kind, "new");
        assert!(before.changes[0].now.receipt.filing_date_only);
        assert_eq!(before.changes[0].now.days_after_event, Some(9));

        // On the filing date itself: public by end of day, receipt keeps filing_date_only.
        let on_day = compare_stakes(std::slice::from_ref(&f), 99, "2026-02-10");
        assert_eq!(on_day.then.len(), 1);
        assert!(on_day.then[0].receipt.filing_date_only);
        assert!(on_day.changes.is_empty());
        assert_eq!(on_day.unchanged, 1);
    }

    #[test]
    fn missing_percent_stays_none_and_sub_five_filing_is_not_listed() {
        // Sub-5% original filing (like a 0.51% 13D) is neither active then nor now.
        let small = stake_filing(
            "0000000096-26-000001",
            "SCHEDULE 13D",
            Some("2026-02-01"),
            96,
            Some("2026-02-12T18:00:00Z"),
            "2026-02-12",
            vec![person("Small Holder", Some(96), Some(50_000.0), Some(0.51))],
        );
        // Filing with missing percent_of_class keeps percent as None (no guess).
        let no_pct = stake_filing(
            "0000000097-26-000001",
            "SCHEDULE 13G",
            Some("2026-02-01"),
            97,
            Some("2026-02-05T18:00:00Z"),
            "2026-02-05",
            vec![person("Unstated Pct LP", None, Some(900_000.0), None)],
        );
        // Two filings with issuer_cik fallback (no filer CIK) match by normalized name.
        let fb1 = stake_filing(
            "0000000099-26-000001",
            "SCHEDULE 13G",
            Some("2025-12-31"),
            99,
            Some("2026-02-01T18:00:00Z"),
            "2026-02-01",
            vec![person(
                "Fallback Fund, LLC",
                None,
                Some(500_000.0),
                Some(5.1),
            )],
        );
        let fb2 = stake_filing(
            "0000000099-26-000002",
            "SCHEDULE 13G/A",
            Some("2026-02-08"),
            99,
            Some("2026-02-12T18:00:00Z"),
            "2026-02-12",
            vec![person(
                "FALLBACK FUND LLC",
                None,
                Some(700_000.0),
                Some(7.1),
            )],
        );
        let c = compare_stakes(&[small, no_pct, fb1, fb2], 99, "2026-02-10");
        assert_eq!(c.then.len(), 2);
        assert_eq!(c.then[0].holder_name, "Fallback Fund, LLC");
        assert_eq!(c.then[0].holder_cik, None);
        assert_eq!(c.then[1].holder_name, "Unstated Pct LP");
        assert_eq!(c.then[1].percent, None);
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes[0].kind, "changed");
        assert_eq!(c.changes[0].then.as_ref().unwrap().percent, Some(5.1));
        assert_eq!(c.changes[0].now.percent, Some(7.1));
    }
}
