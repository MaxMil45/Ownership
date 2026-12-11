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
use postgres::Client;
use std::collections::HashMap;

/// The year of trades the view covers, ending on the chosen day.
pub const WINDOW_DAYS: i32 = 365;
/// Each list is cut to this many rows; its total is reported apart.
pub const LIST_CAP: usize = 200;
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
    let mut held_back: Vec<HeldBack> = client
        .query(
            "SELECT l.amendment_accession, fa.filer_cik,
                    (fa.accepted_at AT TIME ZONE 'America/New_York')::date::text, fa.source,
                    l.original_accession, l.outcome, l.reason
             FROM amendment_link l
             JOIN filing fa ON fa.accession = l.amendment_accession
             WHERE fa.accepted_at >= $3
               AND ((l.outcome = 'held_back' AND l.original_accession = ANY($4))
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
}
