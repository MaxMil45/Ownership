//! What 13F managers opened, added to, trimmed and closed between two quarter
//! ends (the Funds pages): one manager's two quarters side by side, every
//! company's counts across managers, and the managers themselves.
//!
//! What is counted, the same everywhere: shares only (no options, no bonds),
//! never a share count marked as wrong, and only managers that reported
//! holdings in both quarters. A position whose share count is wrong in either
//! quarter is not compared at all: leaving out one side would read as a new or
//! closed position.
//!
//! Facts only. A 13F shows what was held at a quarter end, filed up to 45
//! days later; it does not say when or why anything was traded.

use crate::db::{check_schema, StoreError};
use crate::market_trades::csv_cell;
use crate::rows::{escape_like, period_months};
use postgres::{Client, Transaction};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Share counts that differ by less than this share of the earlier count are
/// "unchanged" (the same rule as `changes` and `profile`).
pub const SAME_SHARES: f64 = 0.005;
/// How close the median share ratio must be to a split ratio.
pub const SPLIT_TOLERANCE: f64 = 0.02;
/// Fewest managers holding a security in both quarters for a split to be read.
pub const SPLIT_HOLDERS: i64 = 5;
/// Managers from which a usual split ratio is a split whatever the price did.
const SPLIT_HOLDERS_SURE: i64 = 50;
/// How many of the largest single positions are kept per quarter and kind.
pub const TOP_POSITIONS: i64 = 500;

/// New shares per old share that a split is read as. Ratios close to one
/// (stock dividends, 5 for 4) cannot be told apart from ordinary buying.
const SPLIT_RATIOS: &[f64] = &[
    1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0, 100.0,
];

// ---------------------------------------------------------------------------
// Classes and splits (no database)

/// A security's class without the way it was written: the kind (`P`
/// preferred, `W` warrant, `R` right, empty = common or unmarked) and the
/// class or series letter. `COM`, `COM SHS`, `Common Stock` give the same
/// (`""`, `""`); `CL A` and `CAP STK CL A` give (`""`, `"A"`).
pub fn class_signature(class_title: &str) -> (&'static str, String) {
    let upper = class_title.to_ascii_uppercase();
    let tokens: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let has = |words: &[&str]| tokens.iter().any(|t| words.contains(t));
    let kind = if has(&["PFD", "PREF", "PREFERRED", "PFDS", "PRF"]) {
        "P"
    } else if has(&["WT", "WTS", "WARRANT", "WARRANTS"]) {
        "W"
    } else if has(&["RT", "RTS", "RIGHT", "RIGHTS"]) {
        "R"
    } else {
        ""
    };
    let letter = |t: &str| {
        (t.len() == 1 || t.len() == 2)
            && t.chars().all(|c| c.is_ascii_alphabetic())
            && !matches!(t, "OF" | "IN")
    };
    let mut series = String::new();
    for pair in tokens.windows(2) {
        if matches!(pair[0], "CL" | "CLASS" | "SER" | "SERIES" | "S") && letter(pair[1]) {
            series = pair[1].to_string();
        }
    }
    if series.is_empty() && tokens.len() > 1 {
        if let Some(last @ (&"A" | &"B" | &"C")) = tokens.last() {
            series = (*last).to_string();
        }
    }
    (kind, series)
}

/// The security behind a `security_key` without its class spelling:
/// `c320193|A` (preferred series A: `c320193|PA`).
pub fn security_group(security_key: &str) -> String {
    let mut parts = security_key.split('|');
    let company = parts.next().unwrap_or("");
    let (kind, series) = class_signature(parts.next().unwrap_or(""));
    format!("{company}|{kind}{series}")
}

/// The split a quarter's holdings show, as new shares per old share: the
/// median manager's share count moved by `share_ratio`, which is within 2% of
/// a split ratio, and the median value per share moved by `price_ratio`, the
/// other way, so that the two together leave the value within 0.35 and 2.5
/// times what it was (a price can double or halve in a quarter). With many
/// `holders` the price does not matter: half of them do not halve their holding
/// together, but a spin-off can hide the price move (Honeywell, 2026).
pub fn split_factor(holders: i64, share_ratio: f64, price_ratio: f64) -> Option<f64> {
    if !(share_ratio.is_finite() && price_ratio.is_finite())
        || share_ratio <= 0.0
        || price_ratio <= 0.0
    {
        return None;
    }
    let near = |x: f64| {
        SPLIT_RATIOS
            .iter()
            .copied()
            .find(|r| (x / r - 1.0).abs() <= SPLIT_TOLERANCE)
    };
    let factor = if share_ratio > 1.0 {
        near(share_ratio)?
    } else {
        1.0 / near(1.0 / share_ratio)?
    };
    if holders >= SPLIT_HOLDERS_SURE {
        return Some(factor);
    }
    // The price must have moved the other way. The two need not cancel out: KLA's
    // price doubled in the quarter of its 10 for 1 split (10 x 0.205 = 2.05).
    let opposite = if factor > 1.0 {
        price_ratio <= 0.85
    } else {
        price_ratio >= 1.15
    };
    (opposite && (0.35..=2.5).contains(&(factor * price_ratio))).then_some(factor)
}

// ---------------------------------------------------------------------------
// One manager, two quarters (no database)

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MoveKind {
    New,
    Added,
    Trimmed,
    Closed,
    Unchanged,
    /// The share count of one of the two quarters cannot be right.
    NotComparable,
}

impl MoveKind {
    pub const ALL: [MoveKind; 6] = [
        MoveKind::New,
        MoveKind::Added,
        MoveKind::Trimmed,
        MoveKind::Closed,
        MoveKind::Unchanged,
        MoveKind::NotComparable,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MoveKind::New => "new",
            MoveKind::Added => "added",
            MoveKind::Trimmed => "trimmed",
            MoveKind::Closed => "closed",
            MoveKind::Unchanged => "unchanged",
            MoveKind::NotComparable => "not_comparable",
        }
    }

    pub fn parse(s: &str) -> Option<MoveKind> {
        MoveKind::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// One stock line of a manager's quarter.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuarterLine {
    pub security_key: String,
    pub issuer_cik: Option<i64>,
    pub issuer_name: String,
    pub class_title: String,
    pub shares: f64,
    pub value_usd: f64,
    pub suspect: bool,
    /// The company link was taken from the same name in the other quarter.
    pub by_name: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompareRow {
    /// `None`: the security is not linked to a company.
    pub issuer_cik: Option<i64>,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub class_title: String,
    /// The earlier quarter's class text, when it was written differently.
    pub class_before: Option<String>,
    /// One report's line carried no company link; it was matched by name.
    pub matched_by_name: bool,
    pub shares_from: Option<f64>,
    pub value_from: Option<f64>,
    pub shares_to: Option<f64>,
    pub value_to: Option<f64>,
    pub kind: MoveKind,
    /// New shares per old share, when a split was read between the quarters:
    /// the change is measured after it.
    pub split_factor: Option<f64>,
    /// Change in shares (after any split), in percent; only for added and
    /// trimmed positions and unchanged ones.
    pub share_change_pct: Option<f64>,
    /// Later value less earlier value: price moves included.
    pub value_change_usd: f64,
    /// The change in shares at the later quarter's price (a closed position
    /// at the earlier one): an estimate of what was bought or sold.
    pub traded_usd: Option<f64>,
}

/// The same name can be linked to a company in one quarter's data and not in
/// the other's; left alone, that reads as one position closed and another
/// opened. Where every line of a name is linked to one company in one quarter
/// and none is in the other, the unlinked ones take that link.
pub fn relink_by_name(from: &mut Vec<QuarterLine>, to: &mut Vec<QuarterLine>) {
    // Per name: the one company of the linked lines (`None` inside: several),
    // and whether there are unlinked ones.
    fn names(lines: &[QuarterLine]) -> HashMap<String, (Option<Option<i64>>, bool)> {
        let mut out: HashMap<String, (Option<Option<i64>>, bool)> = HashMap::new();
        for l in lines {
            let e = out.entry(name_key(l)).or_default();
            match l.issuer_cik {
                Some(c) if e.0.is_none() => e.0 = Some(Some(c)),
                Some(c) if e.0 != Some(Some(c)) => e.0 = Some(None),
                Some(_) => {}
                None => e.1 = true,
            }
        }
        out
    }
    let (a, b) = (names(from), names(to));
    for (lines, mine, other) in [(from, &a, &b), (to, &b, &a)] {
        let mut changed = false;
        for l in lines.iter_mut().filter(|l| l.issuer_cik.is_none()) {
            let key = name_key(l);
            let (Some((None, true)), Some((Some(Some(cik)), false))) =
                (mine.get(&key), other.get(&key))
            else {
                continue;
            };
            let rest = l
                .security_key
                .find('|')
                .map_or("", |i| &l.security_key[i..]);
            l.security_key = format!("c{cik}{rest}");
            l.issuer_cik = Some(*cik);
            l.by_name = true;
            changed = true;
        }
        if changed {
            merge_same_key(lines);
        }
    }
}

/// An unlinked line's key holds its name already; a linked one's is made from
/// the name as written.
fn name_key(l: &QuarterLine) -> String {
    match l.issuer_cik {
        None => l
            .security_key
            .split('|')
            .next()
            .and_then(|p| p.strip_prefix('n'))
            .unwrap_or("")
            .to_string(),
        Some(_) => crate::f13::issuer_key(&l.issuer_name),
    }
}

fn merge_same_key(lines: &mut Vec<QuarterLine>) {
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<QuarterLine> = Vec::with_capacity(lines.len());
    for l in lines.drain(..) {
        match at.get(&l.security_key) {
            Some(&i) => {
                out[i].shares += l.shares;
                out[i].value_usd += l.value_usd;
                out[i].suspect |= l.suspect;
                out[i].by_name |= l.by_name;
            }
            None => {
                at.insert(l.security_key.clone(), out.len());
                out.push(l);
            }
        }
    }
    *lines = out;
}

fn pair_up<'a>(
    from: &'a [QuarterLine],
    to: &'a [QuarterLine],
) -> Vec<(Option<&'a QuarterLine>, Option<&'a QuarterLine>)> {
    let earlier: HashMap<&str, &QuarterLine> =
        from.iter().map(|l| (l.security_key.as_str(), l)).collect();
    let later: HashSet<&str> = to.iter().map(|l| l.security_key.as_str()).collect();
    let mut pairs = Vec::new();
    // Lines with no line of the same key on the other side, per company.
    type Left<'a> = BTreeMap<&'a str, (Vec<&'a QuarterLine>, Vec<&'a QuarterLine>)>;
    let mut left: Left = BTreeMap::new();
    let company = |l: &'a QuarterLine| l.security_key.split('|').next().unwrap_or("");
    for l in to {
        match earlier.get(l.security_key.as_str()) {
            Some(e) => pairs.push((Some(*e), Some(l))),
            None => left.entry(company(l)).or_default().1.push(l),
        }
    }
    for l in from {
        if !later.contains(l.security_key.as_str()) {
            left.entry(company(l)).or_default().0.push(l);
        }
    }
    // The same security with its class written another way: the same kind and
    // letter, or (the only one left of the company on each side) one of them
    // without a letter.
    for (_, (mut before, mut after)) in left {
        let sig = |l: &QuarterLine| class_signature(&l.class_title);
        let mut i = 0;
        while i < after.len() {
            let s = sig(after[i]);
            let same: Vec<usize> = (0..before.len()).filter(|j| sig(before[*j]) == s).collect();
            let alone = after.iter().filter(|a| sig(a) == s).count() == 1;
            if same.len() == 1 && alone {
                pairs.push((Some(before.remove(same[0])), Some(after.remove(i))));
            } else {
                i += 1;
            }
        }
        if before.len() == 1 && after.len() == 1 {
            let (b, a) = (sig(before[0]), sig(after[0]));
            if b.0 == a.0 && (b.1.is_empty() || a.1.is_empty()) {
                pairs.push((Some(before.remove(0)), Some(after.remove(0))));
            }
        }
        pairs.extend(before.into_iter().map(|b| (Some(b), None)));
        pairs.extend(after.into_iter().map(|a| (None, Some(a))));
    }
    pairs
}

/// The two quarters' lines side by side. `splits` gives the split factor of a
/// [`security_group`] between the two quarters.
pub fn compare_lines(
    from: &[QuarterLine],
    to: &[QuarterLine],
    splits: &HashMap<String, f64>,
) -> Vec<CompareRow> {
    pair_up(from, to)
        .into_iter()
        .filter_map(|(before, after)| {
            let one = after.or(before)?;
            let factor = after
                .or(before)
                .and_then(|l| splits.get(&security_group(&l.security_key)))
                .copied()
                .filter(|_| before.is_some() && after.is_some());
            let suspect = before.is_some_and(|l| l.suspect) || after.is_some_and(|l| l.suspect);
            let adjusted = before.map(|b| b.shares * factor.unwrap_or(1.0));
            let kind = match (adjusted, after) {
                _ if suspect => MoveKind::NotComparable,
                (None, _) => MoveKind::New,
                (_, None) => MoveKind::Closed,
                (Some(b), Some(a)) if a.shares > b * (1.0 + SAME_SHARES) => MoveKind::Added,
                (Some(b), Some(a)) if a.shares < b * (1.0 - SAME_SHARES) => MoveKind::Trimmed,
                _ => MoveKind::Unchanged,
            };
            let share_change_pct = match (adjusted, after) {
                (Some(b), Some(a)) if !suspect && b > 0.0 => Some((a.shares / b - 1.0) * 100.0),
                _ => None,
            };
            let traded_usd = match (before, after) {
                _ if suspect => None,
                (None, Some(a)) => Some(a.value_usd),
                (Some(b), None) => Some(-b.value_usd),
                (Some(_), Some(a)) if a.shares > 0.0 => {
                    let delta = a.shares - adjusted.unwrap_or(0.0);
                    Some(if kind == MoveKind::Unchanged {
                        0.0
                    } else {
                        delta * a.value_usd / a.shares
                    })
                }
                _ => None,
            };
            Some(CompareRow {
                issuer_cik: one.issuer_cik,
                issuer_name: one.issuer_name.clone(),
                ticker: None,
                class_title: one.class_title.clone(),
                class_before: before
                    .zip(after)
                    .filter(|(b, a)| b.class_title != a.class_title)
                    .map(|(b, _)| b.class_title.clone()),
                shares_from: before.map(|l| l.shares),
                value_from: before.map(|l| l.value_usd),
                shares_to: after.map(|l| l.shares),
                value_to: after.map(|l| l.value_usd),
                matched_by_name: before.is_some_and(|l| l.by_name)
                    || after.is_some_and(|l| l.by_name),
                kind,
                split_factor: factor,
                share_change_pct,
                value_change_usd: after.map_or(0.0, |l| l.value_usd)
                    - before.map_or(0.0, |l| l.value_usd),
                traded_usd,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompareSort {
    /// The largest estimated trade, bought or sold.
    #[default]
    Size,
    /// Estimated bought first (or, ascending, sold first).
    Traded,
    ValueFrom,
    ValueTo,
    ValueChange,
    ShareChange,
    Company,
}

impl CompareSort {
    pub fn parse(s: &str) -> Option<CompareSort> {
        Some(match s {
            "size" => CompareSort::Size,
            "traded" => CompareSort::Traded,
            "value_from" => CompareSort::ValueFrom,
            "value_to" => CompareSort::ValueTo,
            "value_change" => CompareSort::ValueChange,
            "share_change" => CompareSort::ShareChange,
            "company" => CompareSort::Company,
            _ => return None,
        })
    }
}

/// What to list of a comparison: the kinds wanted (empty = all), a part of the
/// company's name, and the order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompareView {
    pub kinds: Vec<MoveKind>,
    pub text: Option<String>,
    pub sort: CompareSort,
    pub ascending: bool,
}

/// The rows of `view`, in its order. A row without the sorted figure goes
/// last, whichever the direction.
pub fn select_rows<'a>(rows: &'a [CompareRow], view: &CompareView) -> Vec<&'a CompareRow> {
    let text = view.text.as_ref().map(|t| t.to_lowercase());
    let mut out: Vec<&CompareRow> = rows
        .iter()
        .filter(|r| view.kinds.is_empty() || view.kinds.contains(&r.kind))
        .filter(|r| {
            text.as_ref()
                .is_none_or(|t| r.issuer_name.to_lowercase().contains(t))
        })
        .collect();
    let key = |r: &CompareRow| -> Option<f64> {
        match view.sort {
            CompareSort::Size => r.traded_usd.map(f64::abs),
            CompareSort::Traded => r.traded_usd,
            CompareSort::ValueFrom => r.value_from,
            CompareSort::ValueTo => r.value_to,
            CompareSort::ValueChange => Some(r.value_change_usd),
            CompareSort::ShareChange => r.share_change_pct,
            CompareSort::Company => None,
        }
    };
    let tie = |a: &CompareRow, b: &CompareRow| {
        a.issuer_name
            .cmp(&b.issuer_name)
            .then_with(|| a.class_title.cmp(&b.class_title))
    };
    let value = |r: &CompareRow| r.value_to.or(r.value_from).unwrap_or(0.0);
    out.sort_by(|a, b| {
        if view.sort == CompareSort::Company {
            let o = tie(a, b);
            return if view.ascending { o } else { o.reverse() };
        }
        match (key(a), key(b)) {
            (Some(x), Some(y)) => {
                let o = x.total_cmp(&y);
                let o = if view.ascending { o } else { o.reverse() };
                o.then_with(|| value(b).total_cmp(&value(a)))
                    .then_with(|| tie(a, b))
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => value(b).total_cmp(&value(a)).then_with(|| tie(a, b)),
        }
    });
    out
}

fn num(v: Option<f64>, decimals: usize) -> String {
    v.filter(|x| x.is_finite())
        .map(|x| format!("{x:.decimals$}"))
        .unwrap_or_default()
}

/// A comparison as CSV (header first).
pub fn compare_csv(c: &QuarterCompare, rows: &[&CompareRow]) -> String {
    let mut out = String::from(
        "manager,manager_cik,from_quarter,to_quarter,company,ticker,issuer_cik,class,class_before,change,shares_from,shares_to,share_change_pct,split_factor,value_from_usd,value_to_usd,value_change_usd,traded_estimate_usd,matched_by_name\n",
    );
    for r in rows {
        let cells = [
            csv_cell(&c.name),
            c.filer_cik.to_string(),
            csv_cell(c.from.as_deref().unwrap_or("")),
            csv_cell(c.to.as_deref().unwrap_or("")),
            csv_cell(&r.issuer_name),
            csv_cell(r.ticker.as_deref().unwrap_or("")),
            r.issuer_cik.map(|x| x.to_string()).unwrap_or_default(),
            csv_cell(&r.class_title),
            csv_cell(r.class_before.as_deref().unwrap_or("")),
            r.kind.name().to_string(),
            num(r.shares_from, 0),
            num(r.shares_to, 0),
            num(r.share_change_pct, 2),
            num(r.split_factor, 4),
            num(r.value_from, 0),
            num(r.value_to, 0),
            num(Some(r.value_change_usd), 0),
            num(r.traded_usd, 0),
            r.matched_by_name.to_string(),
        ];
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------------------
// Building the derived tables

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MovesReport {
    pub manager_quarters: u64,
    /// Quarters (re)compared with the one before.
    pub quarters: u64,
    pub companies: u64,
    pub splits: u64,
}

/// Fills the Funds pages' tables again from the positions already loaded
/// (`oe f13-moves`). Readers see the old figures until it is done.
pub fn build_moves(client: &mut Client) -> Result<MovesReport, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    let report = refresh(&mut tx, false)?;
    tx.commit()?;
    Ok(report)
}

/// The quarter end `months` (a [`period_months`] number) stands for.
fn quarter_end(months: i32) -> String {
    let year = (months - 1) / 12;
    let month = months - year * 12;
    let day = if month == 6 || month == 9 { 30 } else { 31 };
    format!("{year:04}-{month:02}-{day:02}")
}

/// Brings the tables up to date inside a rebuild of the positions. With
/// `touched`, only what the temporary table `f13_touched` (filer, period)
/// changed, plus any quarter not compared yet.
pub(crate) fn refresh(tx: &mut Transaction, touched: bool) -> Result<MovesReport, StoreError> {
    tx.batch_execute("SET LOCAL work_mem = '256MB'")?;
    // Never filled: an incremental pass would leave the other quarters out.
    let touched = touched
        && tx
            .query_one("SELECT EXISTS (SELECT 1 FROM f13_manager_quarter)", &[])?
            .get::<_, bool>(0);
    let mut report = MovesReport::default();

    let join = if touched {
        tx.batch_execute(
            "DELETE FROM f13_manager_quarter q USING f13_touched t
             WHERE q.filer_cik = t.filer_cik AND q.period = t.period",
        )?;
        "JOIN f13_touched t USING (filer_cik, period)"
    } else {
        tx.batch_execute("DELETE FROM f13_manager_quarter")?;
        ""
    };
    report.manager_quarters = tx.execute(
        &format!(
            "INSERT INTO f13_manager_quarter (filer_cik, period, positions, value_usd, lines)
             SELECT filer_cik, period,
                    count(*) FILTER (WHERE put_call IS NULL AND share_type = 'SH'
                                     AND NOT shares_suspect AND shares > 0),
                    coalesce(sum(value_usd) FILTER (WHERE put_call IS NULL AND share_type = 'SH'
                                     AND NOT shares_suspect AND shares > 0), 0),
                    count(*)
             FROM f13_position {join}
             GROUP BY filer_cik, period"
        ),
        &[],
    )?;

    // Quarters that are complete, with a complete quarter before them.
    let pairs: Vec<(String, String)> = tx
        .query(
            "WITH complete AS (
                 SELECT period FROM f13_period
                 WHERE managers * 2 >= (SELECT max(managers) FROM f13_period)
             )
             SELECT a.period::text, b.period::text FROM complete a
             JOIN complete b ON b.period = (a.period + 1 - interval '3 months')::date - 1
             ORDER BY a.period",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let keep: Vec<&str> = pairs.iter().map(|p| p.0.as_str()).collect();
    tx.execute(
        "DELETE FROM f13_move_period WHERE NOT (period::text = ANY($1))",
        &[&keep],
    )?;
    tx.execute(
        "DELETE FROM f13_split WHERE NOT (period::text = ANY($1))",
        &[&keep],
    )?;

    let todo: Vec<&(String, String)> = if touched {
        let changed: HashSet<String> = tx
            .query("SELECT DISTINCT period::text FROM f13_touched", &[])?
            .iter()
            .map(|r| r.get(0))
            .collect();
        let built: HashSet<String> = tx
            .query("SELECT period::text FROM f13_move_period", &[])?
            .iter()
            .map(|r| r.get(0))
            .collect();
        pairs
            .iter()
            .filter(|(q, p)| changed.contains(q) || changed.contains(p) || !built.contains(q))
            .collect()
    } else {
        pairs.iter().collect()
    };
    for (period, prev) in todo {
        let (companies, splits) = build_quarter(tx, period, prev)?;
        report.quarters += 1;
        report.companies += companies;
        report.splits += splits;
    }
    tx.batch_execute(
        "ANALYZE f13_manager_quarter; ANALYZE f13_split; ANALYZE f13_move_period;
         ANALYZE f13_company_move; ANALYZE f13_top_move;",
    )?;
    Ok(report)
}

/// [`relink_by_name`] over all counted managers: a name that at least 4 in 5
/// lines of one quarter link to one company, while at least 4 in 5 of the
/// other quarter's carry no link, is that company in both. Companies lose
/// their link in a data set now and then, and would otherwise read as sold by
/// everyone. (A few lines filers linked elsewhere by mistake do not count.)
fn relink_quarter(tx: &mut Transaction) -> Result<(), StoreError> {
    /// Manager positions written with one name, in the earlier and later quarter.
    #[derive(Default)]
    struct Name {
        lines: [i64; 2],
        unlinked: [i64; 2],
        companies: HashMap<i64, [i64; 2]>,
    }
    let mut names: HashMap<String, Name> = HashMap::new();
    for r in tx.query(
        "SELECT CASE WHEN issuer_cik IS NULL
                     THEN substr(split_part(security_key, '|', 1), 2) END,
                issuer_name, issuer_cik, count(s0), count(s1)
         FROM mv_line GROUP BY 1, 2, 3",
        &[],
    )? {
        let cik: Option<i64> = r.get(2);
        let key: String = match cik {
            None => r.get(0),
            Some(_) => crate::f13::issuer_key(r.get(1)),
        };
        let held: [i64; 2] = [r.get(3), r.get(4)];
        let n = names.entry(key).or_default();
        for (q, count) in held.into_iter().enumerate() {
            n.lines[q] += count;
            match cik {
                Some(c) => n.companies.entry(c).or_default()[q] += count,
                None => n.unlinked[q] += count,
            }
        }
    }
    let most = |part: i64, all: i64| all > 0 && part * 5 >= all * 4;
    let (mut keys, mut ciks) = (Vec::new(), Vec::new());
    for (key, n) in names.iter().filter(|(k, _)| !k.is_empty()) {
        let company = n.companies.iter().find(|(_, linked)| {
            [(0, 1), (1, 0)]
                .into_iter()
                .any(|(a, b)| most(linked[a], n.lines[a]) && most(n.unlinked[b], n.lines[b]))
        });
        if let Some((c, _)) = company {
            keys.push(key.as_str());
            ciks.push(*c);
        }
    }
    if keys.is_empty() {
        return Ok(());
    }
    tx.batch_execute(
        "CREATE TEMP TABLE mv_relink (name_key text PRIMARY KEY, cik bigint NOT NULL) ON COMMIT DROP",
    )?;
    tx.execute(
        "INSERT INTO mv_relink SELECT * FROM unnest($1::text[], $2::bigint[])",
        &[&keys, &ciks],
    )?;
    tx.batch_execute(
        "CREATE TEMP TABLE mv_relined ON COMMIT DROP AS
         SELECT l.filer_cik,
                coalesce('c' || r.cik || substr(l.security_key, strpos(l.security_key, '|')),
                         l.security_key) AS security_key,
                max(coalesce(l.issuer_cik, r.cik)) AS issuer_cik,
                coalesce(max(l.issuer_name) FILTER (WHERE l.s1 IS NOT NULL),
                         max(l.issuer_name)) AS issuer_name,
                sum(l.s1) AS s1, sum(l.v1) AS v1, sum(l.s0) AS s0, sum(l.v0) AS v0,
                bool_or(l.suspect) AS suspect, bool_or(r.cik IS NOT NULL) AS by_name
         FROM mv_line l
         LEFT JOIN mv_relink r ON l.issuer_cik IS NULL
              AND r.name_key = substr(split_part(l.security_key, '|', 1), 2)
         GROUP BY 1, 2;
         DROP TABLE mv_line;
         DROP TABLE mv_relink;
         ALTER TABLE mv_relined RENAME TO mv_line;
         ANALYZE mv_line;",
    )?;
    Ok(())
}

/// One quarter against the one before: (companies, splits read).
fn build_quarter(tx: &mut Transaction, period: &str, prev: &str) -> Result<(u64, u64), StoreError> {
    let q: [&(dyn postgres::types::ToSql + Sync); 2] = [&period, &prev];
    tx.execute(
        "DELETE FROM f13_move_period WHERE period = $1::text::date",
        &[&period],
    )?;
    tx.execute(
        "DELETE FROM f13_split WHERE period = $1::text::date",
        &[&period],
    )?;
    tx.execute(
        "CREATE TEMP TABLE mv_both ON COMMIT DROP AS
         SELECT filer_cik FROM f13_manager_quarter WHERE period = $1::text::date
         INTERSECT
         SELECT filer_cik FROM f13_manager_quarter WHERE period = $2::text::date",
        &q,
    )?;
    tx.batch_execute("ANALYZE mv_both")?;
    tx.execute(
        "CREATE TEMP TABLE mv_line ON COMMIT DROP AS
         SELECT p.filer_cik, p.security_key, max(p.issuer_cik) AS issuer_cik,
                coalesce(max(p.issuer_name) FILTER (WHERE p.period = $1::text::date),
                         max(p.issuer_name)) AS issuer_name,
                max(p.shares) FILTER (WHERE p.period = $1::text::date) AS s1,
                max(p.value_usd) FILTER (WHERE p.period = $1::text::date) AS v1,
                max(p.shares) FILTER (WHERE p.period = $2::text::date) AS s0,
                max(p.value_usd) FILTER (WHERE p.period = $2::text::date) AS v0,
                bool_or(p.shares_suspect) AS suspect, false AS by_name
         FROM f13_position p JOIN mv_both b ON b.filer_cik = p.filer_cik
         WHERE p.period IN ($1::text::date, $2::text::date)
           AND p.put_call IS NULL AND p.share_type = 'SH' AND p.shares > 0
         GROUP BY p.filer_cik, p.security_key",
        &q,
    )?;
    tx.batch_execute("ANALYZE mv_line")?;
    relink_quarter(tx)?;

    // Splits: per security, the widest held spelling of it decides.
    let candidates = tx.query(
        "SELECT security_key, n, shares, price FROM (
             SELECT security_key, count(*) AS n,
                    percentile_cont(0.5) WITHIN GROUP (ORDER BY s1 / s0) AS shares,
                    percentile_cont(0.5) WITHIN GROUP (ORDER BY (v1 / s1) / (v0 / s0)) AS price
             FROM mv_line
             WHERE NOT suspect AND s0 > 0 AND s1 > 0 AND v0 > 0 AND v1 > 0
             GROUP BY security_key HAVING count(*) >= $1
         ) x
         WHERE (shares > 1.4 AND (price < 0.85 OR n >= $2))
            OR (shares < 0.71 AND (price > 1.15 OR n >= $2))",
        &[&SPLIT_HOLDERS, &SPLIT_HOLDERS_SURE],
    )?;
    let mut groups: BTreeMap<String, (i64, f64)> = BTreeMap::new();
    for r in &candidates {
        let key: String = r.get(0);
        let n: i64 = r.get(1);
        let Some(factor) = split_factor(n, r.get(2), r.get(3)) else {
            continue;
        };
        let best = groups.entry(security_group(&key)).or_insert((n, factor));
        if n > best.0 {
            *best = (n, factor);
        }
    }
    let (mut names, mut factors, mut holders) = (Vec::new(), Vec::new(), Vec::new());
    for (g, (n, f)) in &groups {
        names.push(g.as_str());
        factors.push(*f);
        holders.push(*n as i32);
    }
    tx.execute(
        "INSERT INTO f13_split (period, security_group, factor, holders)
         SELECT $1::text::date, * FROM unnest($2::text[], $3::float8[], $4::int[])",
        &[&period, &names, &factors, &holders],
    )?;
    // Every spelling of a split security takes its factor.
    let prefixes: Vec<&str> = names
        .iter()
        .filter_map(|g| g.split('|').next())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let keys: Vec<String> = tx
        .query(
            "SELECT DISTINCT security_key FROM mv_line WHERE split_part(security_key, '|', 1) = ANY($1)",
            &[&prefixes],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let (mut split_keys, mut split_factors) = (Vec::new(), Vec::new());
    for k in &keys {
        if let Some((_, f)) = groups.get(&security_group(k)) {
            split_keys.push(k.as_str());
            split_factors.push(*f);
        }
    }
    tx.batch_execute(
        "CREATE TEMP TABLE mv_factor (security_key text PRIMARY KEY, factor float8 NOT NULL) ON COMMIT DROP",
    )?;
    tx.execute(
        "INSERT INTO mv_factor SELECT * FROM unnest($1::text[], $2::float8[])",
        &[&split_keys, &split_factors],
    )?;

    // Each manager's holding of each company, both quarters valued at the same
    // (this quarter's median) price per share of each security, so a price move
    // is never read as buying or selling.
    tx.batch_execute(
        "CREATE TEMP TABLE mv_price_key ON COMMIT DROP AS
         SELECT security_key, percentile_cont(0.5) WITHIN GROUP (ORDER BY v1 / s1) AS price
         FROM mv_line WHERE NOT suspect AND s1 > 0 AND v1 > 0 GROUP BY security_key;
         CREATE TEMP TABLE mv_price_iss ON COMMIT DROP AS
         SELECT issuer_cik, percentile_cont(0.5) WITHIN GROUP (ORDER BY v1 / s1) AS price
         FROM mv_line WHERE issuer_cik IS NOT NULL AND NOT suspect AND s1 > 0 AND v1 > 0
         GROUP BY issuer_cik;
         ANALYZE mv_price_key; ANALYZE mv_price_iss;
         CREATE TEMP TABLE mv_name ON COMMIT DROP AS
         SELECT issuer_cik, mode() WITHIN GROUP (ORDER BY issuer_name) AS name
         FROM mv_line WHERE issuer_cik IS NOT NULL GROUP BY issuer_cik;
         CREATE TEMP TABLE mv_holding ON COMMIT DROP AS
         SELECT l.filer_cik, l.issuer_cik,
                coalesce(sum(l.s0 * coalesce(f.factor, 1)
                    * coalesce(k.price, i.price, l.v0 / (l.s0 * coalesce(f.factor, 1)))), 0) AS a0,
                coalesce(sum(l.s1 * coalesce(k.price, i.price, l.v1 / l.s1)), 0) AS a1,
                bool_or(l.s0 IS NOT NULL) AS held0, bool_or(l.s1 IS NOT NULL) AS held1,
                coalesce(sum(l.v0), 0) AS v0, coalesce(sum(l.v1), 0) AS v1,
                bool_or(l.suspect) AS suspect, bool_or(f.factor IS NOT NULL) AS split
         FROM mv_line l
         LEFT JOIN mv_factor f ON f.security_key = l.security_key
         LEFT JOIN mv_price_key k ON k.security_key = l.security_key
         LEFT JOIN mv_price_iss i ON i.issuer_cik = l.issuer_cik
         WHERE l.issuer_cik IS NOT NULL
         GROUP BY l.filer_cik, l.issuer_cik;",
    )?;
    // The 0.005 below is SAME_SHARES.
    tx.batch_execute(
        "CREATE TEMP TABLE mv_move ON COMMIT DROP AS
         SELECT *, CASE kind WHEN 'new' THEN v1 WHEN 'closed' THEN v0 WHEN 'added' THEN a1 - a0
                             WHEN 'trimmed' THEN a0 - a1 ELSE 0 END AS amount
         FROM (
             SELECT *, CASE WHEN NOT held0 THEN 'new' WHEN NOT held1 THEN 'closed'
                            WHEN a1 > a0 * 1.005 THEN 'added' WHEN a1 < a0 * 0.995 THEN 'trimmed'
                            ELSE 'same' END AS kind
             FROM mv_holding WHERE NOT suspect
         ) x;
         ANALYZE mv_move;",
    )?;

    tx.execute(
        "INSERT INTO f13_move_period (period, prev_period, managers_both, managers_only_now,
             managers_only_prev, companies, unlinked_positions, unlinked_value_usd,
             linked_value_usd, suspect_left_out, splits, matched_by_name)
         SELECT $1::text::date, $2::text::date,
             (SELECT count(*) FROM mv_both),
             (SELECT count(*) FROM f13_manager_quarter WHERE period = $1::text::date)
                 - (SELECT count(*) FROM mv_both),
             (SELECT count(*) FROM f13_manager_quarter WHERE period = $2::text::date)
                 - (SELECT count(*) FROM mv_both),
             (SELECT count(DISTINCT issuer_cik) FROM mv_move),
             (SELECT count(*) FROM mv_line WHERE issuer_cik IS NULL AND s1 IS NOT NULL AND NOT suspect),
             (SELECT coalesce(sum(v1), 0) FROM mv_line WHERE issuer_cik IS NULL AND NOT suspect),
             (SELECT coalesce(sum(v1), 0) FROM mv_line WHERE issuer_cik IS NOT NULL AND NOT suspect),
             (SELECT count(*) FROM mv_holding WHERE suspect),
             (SELECT count(*) FROM f13_split WHERE period = $1::text::date AND security_group LIKE 'c%'),
             (SELECT count(*) FROM mv_line WHERE by_name)",
        &q,
    )?;
    let companies = tx.execute(
        "INSERT INTO f13_company_move (period, issuer_cik, issuer_name, holders_prev, holders_now,
             new_n, added_n, trimmed_n, closed_n, new_value, added_value, trimmed_value,
             closed_value, value_now, top_new_filer, top_added_filer, top_trimmed_filer,
             top_closed_filer, split_adjusted)
         SELECT $1::text::date, m.issuer_cik, n.name,
             count(*) FILTER (WHERE m.held0), count(*) FILTER (WHERE m.held1),
             count(*) FILTER (WHERE kind = 'new'), count(*) FILTER (WHERE kind = 'added'),
             count(*) FILTER (WHERE kind = 'trimmed'), count(*) FILTER (WHERE kind = 'closed'),
             coalesce(sum(amount) FILTER (WHERE kind = 'new'), 0),
             coalesce(sum(amount) FILTER (WHERE kind = 'added'), 0),
             coalesce(sum(amount) FILTER (WHERE kind = 'trimmed'), 0),
             coalesce(sum(amount) FILTER (WHERE kind = 'closed'), 0),
             sum(m.v1),
             (array_agg(filer_cik ORDER BY amount DESC, filer_cik) FILTER (WHERE kind = 'new'))[1],
             (array_agg(filer_cik ORDER BY amount DESC, filer_cik) FILTER (WHERE kind = 'added'))[1],
             (array_agg(filer_cik ORDER BY amount DESC, filer_cik) FILTER (WHERE kind = 'trimmed'))[1],
             (array_agg(filer_cik ORDER BY amount DESC, filer_cik) FILTER (WHERE kind = 'closed'))[1],
             bool_or(m.split)
         FROM mv_move m JOIN mv_name n ON n.issuer_cik = m.issuer_cik
         GROUP BY m.issuer_cik, n.name",
        &[&period],
    )?;
    tx.execute(
        "INSERT INTO f13_top_move (period, kind, filer_cik, issuer_cik, issuer_name,
             value_prev, value_now, amount_usd, split_adjusted)
         SELECT $1::text::date, kind, filer_cik, issuer_cik, name, v0, v1, amount, split
         FROM (
             SELECT m.*, n.name,
                    row_number() OVER (PARTITION BY kind ORDER BY amount DESC, filer_cik, m.issuer_cik) AS rk
             FROM mv_move m JOIN mv_name n ON n.issuer_cik = m.issuer_cik
             WHERE kind IN ('new', 'added')
               -- at least five managers, so a value in the wrong unit was noticed
               AND EXISTS (SELECT 1 FROM f13_implied_price x
                           WHERE x.issuer_cik = m.issuer_cik AND x.period = $1::text::date)
         ) t WHERE rk <= $2",
        &[&period, &TOP_POSITIONS],
    )?;
    tx.batch_execute(
        "DROP TABLE mv_both, mv_line, mv_factor, mv_price_key, mv_price_iss, mv_name, mv_holding, mv_move",
    )?;
    Ok((companies, groups.len() as u64))
}

// ---------------------------------------------------------------------------
// Reading

/// The latest ticker of each of `ciks`, from their own Forms 3/4/5.
fn tickers_of(client: &mut Client, ciks: &[i64]) -> Result<HashMap<i64, String>, StoreError> {
    Ok(client
        .query(
            "SELECT DISTINCT ON (i.issuer_cik) i.issuer_cik, upper(i.ticker)
             FROM ownership_issuer i JOIN filing f USING (accession)
             WHERE i.issuer_cik = ANY($1) AND i.ticker IS NOT NULL
               AND upper(btrim(i.ticker)) NOT IN ('', 'NONE', 'N/A', 'NA', 'NULL', '-')
             ORDER BY i.issuer_cik, f.accepted_at DESC",
            &[&ciks],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// Fills in the tickers of comparison rows.
pub fn add_tickers(client: &mut Client, rows: &mut [CompareRow]) -> Result<(), StoreError> {
    let ciks: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.issuer_cik)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let tickers = tickers_of(client, &ciks)?;
    for r in rows {
        r.ticker = r.issuer_cik.and_then(|c| tickers.get(&c).cloned());
    }
    Ok(())
}

/// One manager's stock holdings in one quarter.
#[derive(Debug, Clone, PartialEq)]
pub struct ManagerQuarter {
    pub period: String,
    pub positions: i32,
    pub value_usd: f64,
}

/// Why two quarters cannot be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareProblem {
    /// Only one quarter is loaded for this manager.
    OneQuarter,
    /// No holdings report for the earlier quarter.
    NoEarlierReport,
    NoLaterReport,
    /// A quarter between the two has no holdings report.
    Gap,
    /// The "earlier" quarter is not before the later one.
    WrongOrder,
}

impl CompareProblem {
    pub fn name(self) -> &'static str {
        match self {
            CompareProblem::OneQuarter => "one_quarter",
            CompareProblem::NoEarlierReport => "no_earlier_report",
            CompareProblem::NoLaterReport => "no_later_report",
            CompareProblem::Gap => "gap",
            CompareProblem::WrongOrder => "wrong_order",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuarterCompare {
    pub filer_cik: i64,
    pub name: String,
    /// Every quarter loaded for the manager, newest first.
    pub quarters: Vec<ManagerQuarter>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub problem: Option<CompareProblem>,
    /// The quarters without a report that make the gap.
    pub missing: Vec<String>,
    /// Quarters in the range whose splits could not be read (too few managers
    /// reported them).
    pub splits_unchecked: Vec<String>,
    /// Option and bond lines left out, of both quarters together.
    pub other_lines: i64,
    pub rows: Vec<CompareRow>,
}

/// The two quarters to compare: the ones asked for, else the manager's latest
/// and the one before it.
fn choose(
    quarters: &[ManagerQuarter],
    from: Option<&str>,
    to: Option<&str>,
) -> (
    Option<String>,
    Option<String>,
    Option<CompareProblem>,
    Vec<String>,
) {
    let has: HashSet<&str> = quarters.iter().map(|q| q.period.as_str()).collect();
    let Some(to) = to
        .map(str::to_string)
        .or_else(|| quarters.first().map(|q| q.period.clone()))
    else {
        return (None, None, Some(CompareProblem::OneQuarter), Vec::new());
    };
    let from = match from {
        Some(f) => f.to_string(),
        None if quarters.len() < 2 => {
            return (None, Some(to), Some(CompareProblem::OneQuarter), Vec::new())
        }
        None => quarter_end(period_months(&to) - 3),
    };
    let (mut problem, mut missing) = (None, Vec::new());
    // ISO dates sort as text.
    if from >= to {
        problem = Some(CompareProblem::WrongOrder);
    } else if !has.contains(to.as_str()) {
        problem = Some(CompareProblem::NoLaterReport);
    } else if !has.contains(from.as_str()) {
        problem = Some(CompareProblem::NoEarlierReport);
    } else {
        let mut m = period_months(&from) + 3;
        while m < period_months(&to) {
            let q = quarter_end(m);
            if !has.contains(q.as_str()) {
                missing.push(q);
            }
            m += 3;
        }
        if !missing.is_empty() {
            problem = Some(CompareProblem::Gap);
        }
    }
    (Some(from), Some(to), problem, missing)
}

/// One manager's two quarters side by side; `None` when no holdings of the
/// manager are loaded.
pub fn manager_compare(
    client: &mut Client,
    filer_cik: i64,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<Option<QuarterCompare>, StoreError> {
    check_schema(client)?;
    let quarters: Vec<ManagerQuarter> = client
        .query(
            "SELECT period::text, positions, value_usd FROM f13_manager_quarter
             WHERE filer_cik = $1 ORDER BY period DESC",
            &[&filer_cik],
        )?
        .iter()
        .map(|r| ManagerQuarter {
            period: r.get(0),
            positions: r.get(1),
            value_usd: r.get(2),
        })
        .collect();
    if quarters.is_empty() {
        return Ok(None);
    }
    let name: String = client
        .query_opt(
            "SELECT name FROM f13_manager WHERE filer_cik = $1",
            &[&filer_cik],
        )?
        .map(|r| r.get(0))
        .unwrap_or_else(|| format!("CIK {filer_cik}"));
    let (from, to, problem, missing) = choose(&quarters, from, to);
    let mut out = QuarterCompare {
        filer_cik,
        name,
        quarters,
        from,
        to,
        problem,
        missing,
        splits_unchecked: Vec::new(),
        other_lines: 0,
        rows: Vec::new(),
    };
    let (Some(from), Some(to), None) = (out.from.clone(), out.to.clone(), out.problem) else {
        return Ok(Some(out));
    };
    let mut lines: (Vec<QuarterLine>, Vec<QuarterLine>) = Default::default();
    for r in client.query(
        "SELECT period = $3::text::date, security_key, issuer_cik, issuer_name, class_title,
                shares, value_usd, shares_suspect,
                put_call IS NULL AND share_type = 'SH' AS stock
         FROM f13_position
         WHERE filer_cik = $1 AND period IN ($2::text::date, $3::text::date)",
        &[&filer_cik, &from, &to],
    )? {
        let shares: f64 = r.get(5);
        if !r.get::<_, bool>(8) || shares <= 0.0 {
            out.other_lines += 1;
            continue;
        }
        let line = QuarterLine {
            security_key: r.get(1),
            issuer_cik: r.get(2),
            issuer_name: r.get(3),
            class_title: r.get(4),
            shares,
            value_usd: r.get(6),
            suspect: r.get(7),
            by_name: false,
        };
        if r.get::<_, bool>(0) {
            lines.1.push(line);
        } else {
            lines.0.push(line);
        }
    }
    relink_by_name(&mut lines.0, &mut lines.1);
    // Splits of every quarter after `from` up to `to`, multiplied together.
    let groups: Vec<String> = lines
        .0
        .iter()
        .chain(&lines.1)
        .map(|l| security_group(&l.security_key))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut splits: HashMap<String, f64> = HashMap::new();
    for r in client.query(
        "SELECT security_group, factor FROM f13_split
         WHERE period > $1::text::date AND period <= $2::text::date AND security_group = ANY($3)",
        &[&from, &to, &groups],
    )? {
        *splits.entry(r.get(0)).or_insert(1.0) *= r.get::<_, f64>(1);
    }
    let checked: HashSet<String> = client
        .query(
            "SELECT period::text FROM f13_move_period
             WHERE period > $1::text::date AND period <= $2::text::date",
            &[&from, &to],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let mut m = period_months(&from) + 3;
    while m <= period_months(&to) {
        let q = quarter_end(m);
        if !checked.contains(&q) {
            out.splits_unchecked.push(q);
        }
        m += 3;
    }
    out.rows = compare_lines(&lines.0, &lines.1, &splits);
    Ok(Some(out))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ManagerSort {
    #[default]
    Value,
    Positions,
    Name,
}

impl ManagerSort {
    pub fn parse(s: &str) -> Option<ManagerSort> {
        Some(match s {
            "value" => ManagerSort::Value,
            "positions" => ManagerSort::Positions,
            "name" => ManagerSort::Name,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManagerListRow {
    pub filer_cik: i64,
    pub name: String,
    /// The quarter the figures are of.
    pub period: String,
    pub positions: i32,
    pub value_usd: f64,
    /// Quarters loaded for this manager.
    pub quarters: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManagerList {
    /// The latest quarter most managers have reported.
    pub period: Option<String>,
    pub total: i64,
    pub rows: Vec<ManagerListRow>,
}

/// Without `text`: the managers that reported the latest complete quarter.
/// With it: every manager whose name holds each of its words, at their own
/// latest quarter.
pub fn manager_list(
    client: &mut Client,
    text: Option<&str>,
    sort: ManagerSort,
    limit: i64,
    offset: i64,
) -> Result<ManagerList, StoreError> {
    check_schema(client)?;
    let period = crate::f13::latest_complete_period(client)?;
    let words: Vec<String> = text
        .unwrap_or("")
        .split_whitespace()
        .take(8)
        .map(|w| format!("%{}%", escape_like(w)))
        .collect();
    let order = match sort {
        ManagerSort::Value => "value_usd DESC, filer_cik",
        ManagerSort::Positions => "positions DESC, value_usd DESC, filer_cik",
        ManagerSort::Name => "lower(name), filer_cik",
    };
    // $1 and $2 page the list; $3 is the quarter, or the words searched for.
    let (inner, filter): (&str, &(dyn postgres::types::ToSql + Sync)) = if words.is_empty() {
        (
            "SELECT q.filer_cik, m.name, q.period, q.positions, q.value_usd
             FROM f13_manager_quarter q JOIN f13_manager m USING (filer_cik)
             WHERE q.period = $3::text::date AND q.positions > 0",
            &period,
        )
    } else {
        (
            "SELECT m.filer_cik, m.name, q.period, q.positions, q.value_usd
             FROM f13_manager m CROSS JOIN LATERAL (
                 SELECT period, positions, value_usd FROM f13_manager_quarter x
                 WHERE x.filer_cik = m.filer_cik AND x.positions > 0 ORDER BY x.period DESC LIMIT 1
             ) q
             WHERE m.name ILIKE ALL($3::text[])",
            &words,
        )
    };
    let sql = format!(
        "WITH found AS ({inner}), page AS (
             SELECT *, count(*) OVER () AS total FROM found ORDER BY {order} LIMIT $1 OFFSET $2
         )
         SELECT filer_cik, name, period::text, positions, value_usd, total,
                (SELECT count(*) FROM f13_manager_quarter x WHERE x.filer_cik = page.filer_cik)
         FROM page ORDER BY {order}"
    );
    let rows = client.query(&sql, &[&limit, &offset, filter])?;
    let total = rows.first().map_or(0, |r| r.get(5));
    Ok(ManagerList {
        period,
        total,
        rows: rows
            .iter()
            .map(|r| ManagerListRow {
                filer_cik: r.get(0),
                name: r.get(1),
                period: r.get(2),
                positions: r.get(3),
                value_usd: r.get(4),
                quarters: r.get(6),
            })
            .collect(),
    })
}

/// A compared quarter: what was counted and what was left out.
#[derive(Debug, Clone, PartialEq)]
pub struct MovePeriod {
    pub period: String,
    pub prev_period: String,
    pub managers_both: i32,
    pub managers_only_now: i32,
    pub managers_only_prev: i32,
    pub companies: i32,
    pub unlinked_positions: i64,
    pub unlinked_value_usd: f64,
    pub linked_value_usd: f64,
    pub suspect_left_out: i64,
    pub splits: i32,
    /// Manager positions that took their company link from the name.
    pub matched_by_name: i64,
}

/// Every compared quarter, newest first.
pub fn move_periods(client: &mut Client) -> Result<Vec<MovePeriod>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT period::text, prev_period::text, managers_both, managers_only_now,
                    managers_only_prev, companies, unlinked_positions, unlinked_value_usd,
                    linked_value_usd, suspect_left_out, splits, matched_by_name
             FROM f13_move_period ORDER BY period DESC",
            &[],
        )?
        .iter()
        .map(|r| MovePeriod {
            period: r.get(0),
            prev_period: r.get(1),
            managers_both: r.get(2),
            managers_only_now: r.get(3),
            managers_only_prev: r.get(4),
            companies: r.get(5),
            unlinked_positions: r.get(6),
            unlinked_value_usd: r.get(7),
            linked_value_usd: r.get(8),
            suspect_left_out: r.get(9),
            splits: r.get(10),
            matched_by_name: r.get(11),
        })
        .collect())
}

/// Which list of moves, over which quarter.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveFilter {
    /// `None`: the latest compared quarter.
    pub period: Option<String>,
    /// New, added, trimmed or closed.
    pub kind: MoveKind,
    /// Order by the value moved rather than by the number of managers.
    pub by_value: bool,
    /// Only companies at least this many counted managers held (in either quarter).
    pub min_managers: i32,
    /// Only moves worth at least this.
    pub min_value: f64,
    pub limit: i64,
    pub offset: i64,
}

impl Default for MoveFilter {
    fn default() -> Self {
        MoveFilter {
            period: None,
            kind: MoveKind::New,
            by_value: false,
            min_managers: 0,
            min_value: 0.0,
            limit: 50,
            offset: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyMove {
    pub issuer_cik: i64,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub holders_prev: i32,
    pub holders_now: i32,
    pub new_n: i32,
    pub added_n: i32,
    pub trimmed_n: i32,
    pub closed_n: i32,
    pub new_value: f64,
    pub added_value: f64,
    pub trimmed_value: f64,
    pub closed_value: f64,
    pub value_now: f64,
    /// The manager with the largest move of the listed kind: (CIK, name).
    pub largest: Option<(i64, String)>,
    pub split_adjusted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MovesPage<T> {
    /// The quarter shown; `None` when nothing is built.
    pub quarter: Option<MovePeriod>,
    /// Every compared quarter, newest first.
    pub periods: Vec<String>,
    pub total: i64,
    pub rows: Vec<T>,
}

fn pick_quarter(
    client: &mut Client,
    period: Option<&str>,
) -> Result<(Option<MovePeriod>, Vec<String>), StoreError> {
    let all = move_periods(client)?;
    let periods = all.iter().map(|p| p.period.clone()).collect();
    let quarter = match period {
        Some(p) => all.into_iter().find(|q| q.period == p),
        None => all.into_iter().next(),
    };
    Ok((quarter, periods))
}

/// Companies ordered by how many managers (or how much value) made one kind
/// of move in a quarter.
pub fn company_moves(
    client: &mut Client,
    f: &MoveFilter,
) -> Result<MovesPage<CompanyMove>, StoreError> {
    let (quarter, periods) = pick_quarter(client, f.period.as_deref())?;
    let Some(q) = &quarter else {
        return Ok(MovesPage {
            quarter,
            periods,
            total: 0,
            rows: Vec::new(),
        });
    };
    let (count, value, top) = match f.kind {
        MoveKind::Added => ("added_n", "added_value", "top_added_filer"),
        MoveKind::Trimmed => ("trimmed_n", "trimmed_value", "top_trimmed_filer"),
        MoveKind::Closed => ("closed_n", "closed_value", "top_closed_filer"),
        _ => ("new_n", "new_value", "top_new_filer"),
    };
    let order = if f.by_value {
        format!("{value} DESC, {count} DESC, issuer_cik")
    } else {
        format!("{count} DESC, {value} DESC, issuer_cik")
    };
    let sql = format!(
        "SELECT issuer_cik, issuer_name, holders_prev, holders_now, new_n, added_n, trimmed_n,
                closed_n, new_value, added_value, trimmed_value, closed_value, value_now,
                {top}, m.name, split_adjusted, count(*) OVER ()
         FROM f13_company_move c LEFT JOIN f13_manager m ON m.filer_cik = c.{top}
         WHERE c.period = $1::text::date AND {count} > 0 AND {value} >= $3
           AND greatest(holders_prev, holders_now) >= $2
         ORDER BY {order} LIMIT $4 OFFSET $5"
    );
    let found = client.query(
        &sql,
        &[
            &q.period,
            &f.min_managers,
            &f.min_value,
            &f.limit,
            &f.offset,
        ],
    )?;
    let total = found.first().map_or(0, |r| r.get(16));
    let ciks: Vec<i64> = found.iter().map(|r| r.get(0)).collect();
    let tickers = tickers_of(client, &ciks)?;
    let rows = found
        .iter()
        .map(|r| {
            let cik: i64 = r.get(0);
            CompanyMove {
                issuer_cik: cik,
                issuer_name: r.get(1),
                ticker: tickers.get(&cik).cloned(),
                holders_prev: r.get(2),
                holders_now: r.get(3),
                new_n: r.get(4),
                added_n: r.get(5),
                trimmed_n: r.get(6),
                closed_n: r.get(7),
                new_value: r.get(8),
                added_value: r.get(9),
                trimmed_value: r.get(10),
                closed_value: r.get(11),
                value_now: r.get(12),
                largest: r
                    .get::<_, Option<i64>>(13)
                    .zip(r.get::<_, Option<String>>(14)),
                split_adjusted: r.get(15),
            }
        })
        .collect();
    Ok(MovesPage {
        quarter,
        periods,
        total,
        rows,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct PositionMove {
    pub filer_cik: i64,
    pub manager: String,
    pub issuer_cik: i64,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub value_prev: f64,
    pub value_now: f64,
    /// The new position's value, or the value added.
    pub amount_usd: f64,
    pub split_adjusted: bool,
}

/// The largest single new positions (or additions) of a quarter.
pub fn position_moves(
    client: &mut Client,
    f: &MoveFilter,
) -> Result<MovesPage<PositionMove>, StoreError> {
    let (quarter, periods) = pick_quarter(client, f.period.as_deref())?;
    let Some(q) = &quarter else {
        return Ok(MovesPage {
            quarter,
            periods,
            total: 0,
            rows: Vec::new(),
        });
    };
    let found = client.query(
        "SELECT t.filer_cik, m.name, t.issuer_cik, t.issuer_name, t.value_prev, t.value_now,
                t.amount_usd, t.split_adjusted, count(*) OVER ()
         FROM f13_top_move t LEFT JOIN f13_manager m USING (filer_cik)
         WHERE t.period = $1::text::date AND t.kind = $2 AND t.amount_usd >= $3
         ORDER BY t.amount_usd DESC, t.filer_cik, t.issuer_cik LIMIT $4 OFFSET $5",
        &[&q.period, &f.kind.name(), &f.min_value, &f.limit, &f.offset],
    )?;
    let total = found.first().map_or(0, |r| r.get(8));
    let ciks: Vec<i64> = found.iter().map(|r| r.get(2)).collect();
    let tickers = tickers_of(client, &ciks)?;
    let rows = found
        .iter()
        .map(|r| {
            let filer: i64 = r.get(0);
            let cik: i64 = r.get(2);
            PositionMove {
                filer_cik: filer,
                manager: r
                    .get::<_, Option<String>>(1)
                    .unwrap_or_else(|| format!("CIK {filer}")),
                issuer_cik: cik,
                issuer_name: r.get(3),
                ticker: tickers.get(&cik).cloned(),
                value_prev: r.get(4),
                value_now: r.get(5),
                amount_usd: r.get(6),
                split_adjusted: r.get(7),
            }
        })
        .collect();
    Ok(MovesPage {
        quarter,
        periods,
        total,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(key: &str, class: &str, shares: f64, value: f64) -> QuarterLine {
        QuarterLine {
            by_name: false,
            security_key: key.into(),
            issuer_cik: key
                .strip_prefix('c')
                .and_then(|k| k.split('|').next().and_then(|n| n.parse().ok())),
            issuer_name: format!("Company {}", key.split('|').next().unwrap()),
            class_title: class.into(),
            shares,
            value_usd: value,
            suspect: false,
        }
    }

    fn kind_of<'a>(rows: &'a [CompareRow], class: &str, name: &str) -> &'a CompareRow {
        rows.iter()
            .find(|r| r.class_title == class && r.issuer_name == name)
            .unwrap()
    }

    #[test]
    fn a_class_written_another_way_is_the_same_security() {
        for (a, b) in [
            ("COM", "COM SHS"),
            ("Common Stock", "COM"),
            ("SPONSORED ADS", "SHS"),
            ("CL A", "CAP STK CL A"),
            ("COM LBTY ONE S C", "COM SER C"),
        ] {
            assert_eq!(class_signature(a), class_signature(b), "{a} / {b}");
        }
        assert_ne!(class_signature("CL A"), class_signature("CL C"));
        assert_ne!(class_signature("COM"), class_signature("PFD SER A"));
        assert_eq!(security_group("c7|CL B||SH"), "c7|B");
        assert_eq!(security_group("c7|PFD SER A||SH"), "c7|PA");
    }

    #[test]
    fn only_clear_split_ratios_with_the_price_the_other_way_are_splits() {
        assert_eq!(split_factor(10, 10.014, 0.1367), Some(10.0));
        assert_eq!(split_factor(10, 50.12, 0.0216), Some(50.0));
        assert_eq!(split_factor(10, 1.9966, 0.584), Some(2.0));
        assert_eq!(split_factor(10, 0.0833, 12.87), Some(1.0 / 12.0));
        assert_eq!(split_factor(10, 0.1, 9.8), Some(0.1));
        // Buying while the price fell: not a split ratio.
        assert_eq!(split_factor(10, 1.1968, 0.7466), None);
        assert_eq!(split_factor(10, 1.30, 0.71), None);
        // A doubling with no price drop is buying.
        assert_eq!(split_factor(10, 2.0, 1.0), None);
        assert_eq!(split_factor(10, 10.02, 0.205), Some(10.0), "KLA, 2026");
        assert_eq!(split_factor(10, f64::NAN, 0.5), None);
        // Honeywell, 2026: 1 for 2 with a spin-off, so the price stayed.
        assert_eq!(split_factor(2052, 0.5, 0.99), Some(0.5));
        assert_eq!(split_factor(2052, 0.9, 1.0), None);
    }

    #[test]
    fn two_quarters_are_lined_up() {
        let from = vec![
            line("c1|COM||SH", "COM", 100.0, 1_000.0),
            line("c2|COM||SH", "COM", 100.0, 4_000.0),
            line("c3|COM||SH", "COM", 100.0, 1_000.0),
            line("c4|COM||SH", "COM", 100.0, 1_000.0),
            line("c5|COM||SH", "COM", 100.0, 1_000.0),
            line("c6|CL C||SH", "CL C", 10.0, 100.0),
            line("nODDNAME|COM||SH", "COM", 5.0, 50.0),
        ];
        let mut bad = line("c5|COM||SH", "COM", 100_000.0, 1_000.0);
        bad.suspect = true;
        let to = vec![
            line("c1|COM SHS||SH", "COM SHS", 100.0, 1_200.0),
            line("c2|COM||SH", "COM", 400.0, 4_000.0),
            line("c3|COM||SH", "COM", 50.0, 600.0),
            bad,
            line("c6|CL A||SH", "CL A", 10.0, 100.0),
            line("c7|COM||SH", "COM", 3.0, 30.0),
        ];
        let splits = HashMap::from([("c2|".to_string(), 4.0)]);
        let rows = compare_lines(&from, &to, &splits);
        // Renamed class: one unchanged row, not a closed and a new one.
        let r = kind_of(&rows, "COM SHS", "Company c1");
        assert_eq!(r.kind, MoveKind::Unchanged);
        assert_eq!(r.class_before.as_deref(), Some("COM"));
        assert_eq!((r.value_change_usd, r.traded_usd), (200.0, Some(0.0)));
        // A 4-for-1 split is not an addition.
        let r = kind_of(&rows, "COM", "Company c2");
        assert_eq!((r.kind, r.split_factor), (MoveKind::Unchanged, Some(4.0)));
        assert_eq!(r.shares_from, Some(100.0), "as filed");
        let r = kind_of(&rows, "COM", "Company c3");
        assert_eq!(r.kind, MoveKind::Trimmed);
        assert_eq!(r.share_change_pct, Some(-50.0));
        assert_eq!(r.traded_usd, Some(-600.0));
        assert_eq!(kind_of(&rows, "COM", "Company c4").kind, MoveKind::Closed);
        let r = kind_of(&rows, "COM", "Company c5");
        assert_eq!((r.kind, r.traded_usd), (MoveKind::NotComparable, None));
        // Two different letters are two securities.
        assert_eq!(kind_of(&rows, "CL A", "Company c6").kind, MoveKind::New);
        assert_eq!(kind_of(&rows, "CL C", "Company c6").kind, MoveKind::Closed);
        // Unlinked securities are kept, without a company.
        let r = kind_of(&rows, "COM", "Company nODDNAME");
        assert_eq!((r.kind, r.issuer_cik), (MoveKind::Closed, None));
        assert_eq!(rows.len(), 9);

        // Kinds, name and order; rows without the figure last both ways.
        let mut view = CompareView {
            sort: CompareSort::Traded,
            ..CompareView::default()
        };
        let all = select_rows(&rows, &view);
        assert_eq!(all.len(), 9);
        assert_eq!(all[0].issuer_name, "Company c6");
        assert_eq!(all[8].kind, MoveKind::NotComparable);
        view.ascending = true;
        let all = select_rows(&rows, &view);
        assert_eq!(all[8].kind, MoveKind::NotComparable);
        assert_eq!(all[0].issuer_name, "Company c4");
        view.kinds = vec![MoveKind::New];
        assert_eq!(select_rows(&rows, &view).len(), 2);
        view.text = Some("C7".into());
        assert_eq!(select_rows(&rows, &view).len(), 1);
    }

    #[test]
    fn two_lines_of_one_company_are_not_paired_by_guessing() {
        let from = vec![
            line("c1|COM||SH", "COM", 1.0, 1.0),
            line("c1|STOCK||SH", "STOCK", 1.0, 1.0),
        ];
        let to = vec![line("c1|COM SHS||SH", "COM SHS", 2.0, 2.0)];
        let rows = compare_lines(&from, &to, &HashMap::new());
        assert_eq!(rows.iter().filter(|r| r.kind == MoveKind::New).count(), 1);
        assert_eq!(
            rows.iter().filter(|r| r.kind == MoveKind::Closed).count(),
            2
        );
    }

    #[test]
    fn quarters_are_chosen_without_gaps() {
        let q = |p: &str| ManagerQuarter {
            period: p.into(),
            positions: 1,
            value_usd: 1.0,
        };
        let has = [q("2026-09-30"), q("2026-06-30"), q("2025-12-31")];
        let (f, t, problem, _) = choose(&has, None, None);
        assert_eq!(
            (f.as_deref(), t.as_deref(), problem),
            (Some("2026-06-30"), Some("2026-09-30"), None)
        );
        let (_, _, problem, missing) = choose(&has, Some("2025-12-31"), Some("2026-09-30"));
        assert_eq!(problem, Some(CompareProblem::Gap));
        assert_eq!(missing, ["2026-03-31"]);
        let (_, _, problem, _) = choose(&has, None, Some("2025-12-31"));
        assert_eq!(problem, Some(CompareProblem::NoEarlierReport));
        let (_, _, problem, _) = choose(&has, Some("2025-12-31"), Some("2026-03-31"));
        assert_eq!(problem, Some(CompareProblem::NoLaterReport));
        for to in ["2026-06-30", "2026-09-30"] {
            let (_, _, problem, _) = choose(&has, Some("2026-09-30"), Some(to));
            assert_eq!(problem, Some(CompareProblem::WrongOrder));
        }
        let (f, _, problem, _) = choose(&has[..1], None, None);
        assert_eq!((f, problem), (None, Some(CompareProblem::OneQuarter)));
        assert_eq!(quarter_end(period_months("2026-03-31") - 3), "2025-12-31");
    }
}
