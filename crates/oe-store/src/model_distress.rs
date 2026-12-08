//! Track 1c: `company.bankruptcy@1` (spec `models/specs/company.bankruptcy.v1.md`,
//! ADR 0016 addendum 4). Do a company's ownership filings add anything to an
//! accounting and filing-behaviour baseline in estimating an 8-K Item 1.03
//! (bankruptcy or receivership) within 365 days of a quarter end?
//!
//! Filings only, no prices. Days are integers (days since 1970-01-01) throughout; the
//! pure builder is unit-tested for its point-in-time behaviour without a database.

use crate::db::{check_schema, StoreError};
use oe_core::Date;
use oe_model::{Sample, SignConstraint};
use postgres::Client;
use std::collections::{BTreeMap, HashMap};

pub const DISTRESS_BASE_NAMES: &[&str] = &[
    "log_assets",
    "leverage",
    "roa",
    "cash_to_assets",
    "negative_equity",
    "net_loss",
    "staleness",
    "late_filing_notices",
    "listing_notice",
    "missing_financials",
];
pub const DISTRESS_BASE_CONSTRAINTS: &[SignConstraint] = &[SignConstraint::Any; 10];

pub const DISTRESS_FULL_NAMES: &[&str] = &[
    "log_assets",
    "leverage",
    "roa",
    "cash_to_assets",
    "negative_equity",
    "net_loss",
    "staleness",
    "late_filing_notices",
    "listing_notice",
    "missing_financials",
    "insider_sellers_180d",
    "insider_buyers_180d",
    "insider_filings_365d",
    "insider_activity_change",
    "new_insiders_180d",
    "proxy_contest_365d",
];
pub const DISTRESS_FULL_CONSTRAINTS: &[SignConstraint] = &[SignConstraint::Any; 16];

/// First and last quarter end of the case grid.
pub const GRID_FIRST: &str = "2016-03-31";
pub const GRID_LAST: &str = "2025-09-30";
pub const HORIZON: i32 = 365;
/// An Item 1.03 this many days before `t` (or on `t`) excludes the case.
pub const RECENT_CASE_DAYS: i32 = 1095;
/// A balance sheet older than this is not used.
pub const BALANCE_SHEET_DAYS: i32 = 550;

fn epoch() -> Date {
    Date::from_ymd(1970, 1, 1).expect("valid date")
}

/// `YYYY-MM-DD` -> days since 1970-01-01.
pub fn day_num(ymd: &str) -> Option<i32> {
    ymd.parse::<Date>().ok().map(|d| epoch().days_until(d))
}

/// Days since 1970-01-01 -> `YYYY-MM-DD`.
pub fn day_str(n: i32) -> String {
    epoch().add_days(n).to_string()
}

/// Every calendar quarter end from `first` to `last` (both `YYYY-MM-DD` quarter ends).
pub fn quarter_ends(first: &str, last: &str) -> Vec<String> {
    let (Ok(a), Ok(b)) = (first.parse::<Date>(), last.parse::<Date>()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for y in a.year()..=b.year() {
        for (m, d) in [(3, 31), (6, 30), (9, 30), (12, 31)] {
            if let Some(q) = Date::from_ymd(y, m, d) {
                if q >= a && q <= b {
                    out.push(q.to_string());
                }
            }
        }
    }
    out
}

/// The financial concepts the model reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Concept {
    Assets,
    Liabilities,
    LiabilitiesAndEquity,
    Equity,
    EquityWithNci,
    NetIncome,
    ProfitLoss,
    Cash,
    CashWithRestricted,
}

impl Concept {
    pub fn from_tag(tag: &str) -> Option<Concept> {
        Some(match tag {
            "Assets" => Concept::Assets,
            "Liabilities" => Concept::Liabilities,
            "LiabilitiesAndStockholdersEquity" => Concept::LiabilitiesAndEquity,
            "StockholdersEquity" => Concept::Equity,
            "StockholdersEquityIncludingPortionAttributableToNoncontrollingInterest" => {
                Concept::EquityWithNci
            }
            "NetIncomeLoss" => Concept::NetIncome,
            "ProfitLoss" => Concept::ProfitLoss,
            "CashAndCashEquivalentsAtCarryingValue" => Concept::Cash,
            "CashCashEquivalentsRestrictedCashAndRestrictedCashEquivalents" => {
                Concept::CashWithRestricted
            }
            _ => return None,
        })
    }
}

/// One financial fact as first reported. `annual` is true for a fiscal-year duration,
/// false for a balance-sheet instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fact {
    pub cik: i64,
    pub concept: Concept,
    pub annual: bool,
    pub end: i32,
    pub filed: i32,
    pub value: f64,
}

/// Kinds of filing events the model reads besides Forms 3/4/5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// 8-K Item 1.03: bankruptcy or receivership (the label).
    Bankruptcy,
    /// 8-K Item 3.01: notice of failing a listing standard.
    ListingNotice,
    /// NT 10-K, NT 10-Q, NT 20-F (and amendments).
    LateNotice,
    /// Form 15 family: deregistration (excludes the case).
    Form15,
    /// Form 25 family: delisting (window diagnostic only).
    Form25,
    /// A proxy-contest filing naming the issuer.
    ProxyContest,
}

/// Everything the builder reads, as rows.
#[derive(Debug, Clone, Default)]
pub struct DistressInputs {
    /// `(issuer, day, form 3/4/5, filings that day)`.
    pub insider_filings: Vec<(i64, i32, u8, u32)>,
    /// `(issuer, owner, b'S' or b'P', day first reported)`.
    pub trades: Vec<(i64, i64, u8, i32)>,
    pub events: Vec<(i64, i32, EventKind)>,
    pub facts: Vec<Fact>,
}

/// What a dataset build counted besides its samples.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DistressDiagnostics {
    pub excluded_recent_bankruptcy: usize,
    pub excluded_deregistered: usize,
    pub excluded_no_financials: usize,
    /// Cases with a Form 15 or 25 inside the label window (kept as `y = 0`).
    pub deregistered_in_window: usize,
    pub missing_leverage: usize,
    pub missing_roa: usize,
    pub missing_cash: usize,
    /// Year -> (cases, positives).
    pub by_year: BTreeMap<i32, (usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct DistressDataset {
    pub samples: Vec<Sample>,
    pub diagnostics: DistressDiagnostics,
    pub ledger_end: String,
}

#[derive(Default)]
struct Issuer {
    /// Sorted `(day, form, count)`.
    filings: Vec<(i32, u8, u32)>,
    /// Sorted `(day, owner)` per code.
    sells: Vec<(i32, i64)>,
    buys: Vec<(i32, i64)>,
    bankrupt: Vec<i32>,
    listing: Vec<i32>,
    late: Vec<i32>,
    form15: Vec<i32>,
    form25: Vec<i32>,
    contests: Vec<i32>,
    facts: Vec<Fact>,
}

/// Days in `(from, to]` of a sorted list.
fn count_in(days: &[i32], from: i32, to: i32) -> usize {
    days.partition_point(|&d| d <= to) - days.partition_point(|&d| d <= from)
}

fn distinct_owners(rows: &[(i32, i64)], from: i32, to: i32) -> usize {
    let lo = rows.partition_point(|r| r.0 <= from);
    let hi = rows.partition_point(|r| r.0 <= to);
    let mut owners: Vec<i64> = rows[lo..hi].iter().map(|r| r.1).collect();
    owners.sort_unstable();
    owners.dedup();
    owners.len()
}

fn filings_in(rows: &[(i32, u8, u32)], from: i32, to: i32, form: Option<u8>) -> u32 {
    let lo = rows.partition_point(|r| r.0 <= from);
    let hi = rows.partition_point(|r| r.0 <= to);
    rows[lo..hi]
        .iter()
        .filter(|r| form.is_none_or(|f| r.1 == f))
        .map(|r| r.2)
        .sum()
}

/// The instant value of `c` at balance-sheet date `end`, known by `t`.
fn instant(facts: &[Fact], c: Concept, end: i32, t: i32) -> Option<f64> {
    facts
        .iter()
        .find(|f| f.concept == c && !f.annual && f.end == end && f.filed <= t)
        .map(|f| f.value)
}

/// The latest fiscal-year value of `c` with `end` in `[t - 550, t]`, known by `t`.
fn annual(facts: &[Fact], c: Concept, t: i32) -> Option<f64> {
    facts
        .iter()
        .filter(|f| {
            f.concept == c
                && f.annual
                && f.filed <= t
                && f.end <= t
                && f.end >= t - BALANCE_SHEET_DAYS
        })
        .max_by_key(|f| (f.end, -f.filed))
        .map(|f| f.value)
}

/// Pure point-in-time feature and label builder for `company.bankruptcy@1`.
/// Nothing known after a case's quarter end `t` reaches its features; the label reads
/// only Item 1.03 filings in `(t, t + 365]`, and a case is built only when that window
/// has closed by `ledger_end` (unless `include_unlabelled`).
pub fn build_distress_samples(
    inputs: &DistressInputs,
    grid: &[String],
    ledger_end: &str,
    include_unlabelled: bool,
) -> DistressDataset {
    let mut by: HashMap<i64, Issuer> = HashMap::new();
    for &(cik, day, form, n) in &inputs.insider_filings {
        by.entry(cik).or_default().filings.push((day, form, n));
    }
    for &(cik, owner, code, day) in &inputs.trades {
        let e = by.entry(cik).or_default();
        match code {
            b'S' => e.sells.push((day, owner)),
            b'P' => e.buys.push((day, owner)),
            _ => {}
        }
    }
    for &(cik, day, kind) in &inputs.events {
        let e = by.entry(cik).or_default();
        match kind {
            EventKind::Bankruptcy => e.bankrupt.push(day),
            EventKind::ListingNotice => e.listing.push(day),
            EventKind::LateNotice => e.late.push(day),
            EventKind::Form15 => e.form15.push(day),
            EventKind::Form25 => e.form25.push(day),
            EventKind::ProxyContest => e.contests.push(day),
        }
    }
    for f in &inputs.facts {
        by.entry(f.cik).or_default().facts.push(*f);
    }
    for e in by.values_mut() {
        e.filings.sort_unstable();
        e.sells.sort_unstable();
        e.buys.sort_unstable();
        for v in [
            &mut e.bankrupt,
            &mut e.listing,
            &mut e.late,
            &mut e.form15,
            &mut e.form25,
            &mut e.contests,
        ] {
            v.sort_unstable();
        }
    }

    let end = day_num(ledger_end).unwrap_or(i32::MAX);
    let mut ciks: Vec<i64> = by.keys().copied().collect();
    ciks.sort_unstable();
    let mut diag = DistressDiagnostics::default();
    let mut samples = Vec::new();

    for t_str in grid {
        let Some(t) = day_num(t_str) else { continue };
        if !include_unlabelled && t + HORIZON > end {
            continue;
        }
        if t > end {
            continue;
        }
        for &cik in &ciks {
            let e = &by[&cik];
            // Universe: a Form 3, 4 or 5 in (t - 365, t].
            if filings_in(&e.filings, t - 365, t, None) == 0 {
                continue;
            }
            if count_in(&e.bankrupt, t - RECENT_CASE_DAYS - 1, t) > 0 {
                diag.excluded_recent_bankruptcy += 1;
                continue;
            }
            if count_in(&e.form15, t - 365, t) > 0 {
                diag.excluded_deregistered += 1;
                continue;
            }
            let Some(bs) = e
                .facts
                .iter()
                .filter(|f| {
                    f.concept == Concept::Assets
                        && !f.annual
                        && f.filed <= t
                        && f.end <= t
                        && f.end >= t - BALANCE_SHEET_DAYS
                        && f.value > 0.0
                })
                .map(|f| f.end)
                .max()
            else {
                diag.excluded_no_financials += 1;
                continue;
            };
            let assets = instant(&e.facts, Concept::Assets, bs, t).unwrap_or(0.0);
            if assets <= 0.0 {
                diag.excluded_no_financials += 1;
                continue;
            }

            let equity = instant(&e.facts, Concept::Equity, bs, t)
                .or_else(|| instant(&e.facts, Concept::EquityWithNci, bs, t));
            let liabilities = instant(&e.facts, Concept::Liabilities, bs, t).or_else(|| {
                let le = instant(&e.facts, Concept::LiabilitiesAndEquity, bs, t)?;
                Some(le - equity?)
            });
            let income = annual(&e.facts, Concept::NetIncome, t)
                .or_else(|| annual(&e.facts, Concept::ProfitLoss, t));
            let cash = instant(&e.facts, Concept::Cash, bs, t)
                .or_else(|| instant(&e.facts, Concept::CashWithRestricted, bs, t));

            let mut missing = 0.0;
            let leverage = liabilities.map_or_else(
                || {
                    missing += 1.0;
                    diag.missing_leverage += 1;
                    0.0
                },
                |l| (l / assets).clamp(0.0, 3.0),
            );
            let roa = income.map_or_else(
                || {
                    missing += 1.0;
                    diag.missing_roa += 1;
                    0.0
                },
                |i| (i / assets).clamp(-2.0, 1.0),
            );
            let cash_ratio = cash.map_or_else(
                || {
                    missing += 1.0;
                    diag.missing_cash += 1;
                    0.0
                },
                |c| (c / assets).clamp(0.0, 1.0),
            );
            let flag = |b: bool| if b { 1.0 } else { 0.0 };

            let base = vec![
                (assets / 1e6).ln_1p(),
                leverage,
                roa,
                cash_ratio,
                flag(equity.is_some_and(|q| q < 0.0)),
                flag(income.is_some_and(|i| i < 0.0)),
                (f64::from(t - bs) / 365.0).clamp(0.0, 1.5),
                (count_in(&e.late, t - 365, t) as f64).ln_1p(),
                flag(count_in(&e.listing, t - 365, t) > 0),
                missing,
            ];
            let recent = f64::from(filings_in(&e.filings, t - 180, t, None));
            let earlier = f64::from(filings_in(&e.filings, t - 365, t - 180, None));
            let mut full = base.clone();
            full.extend([
                (distinct_owners(&e.sells, t - 180, t) as f64).ln_1p(),
                (distinct_owners(&e.buys, t - 180, t) as f64).ln_1p(),
                f64::from(filings_in(&e.filings, t - 365, t, None)).ln_1p(),
                recent.ln_1p() - earlier.ln_1p(),
                f64::from(filings_in(&e.filings, t - 180, t, Some(3))).ln_1p(),
                flag(count_in(&e.contests, t - 365, t) > 0),
            ]);

            let y = count_in(&e.bankrupt, t, t + HORIZON) > 0;
            if count_in(&e.form15, t, t + HORIZON) + count_in(&e.form25, t, t + HORIZON) > 0 {
                diag.deregistered_in_window += 1;
            }
            let year = t_str.get(..4).and_then(|s| s.parse().ok()).unwrap_or(0);
            let slot = diag.by_year.entry(year).or_default();
            slot.0 += 1;
            if y {
                slot.1 += 1;
            }
            samples.push(Sample {
                case_ref: format!("{cik}:{t_str}"),
                issuer_cik: cik,
                known_on: t_str.clone(),
                month: t_str.get(..7).unwrap_or("1970-01").to_string(),
                y,
                base_features: base,
                full_features: full,
            });
        }
    }
    samples.sort_by(|a, b| (&a.known_on, &a.case_ref).cmp(&(&b.known_on, &b.case_ref)));
    DistressDataset {
        samples,
        diagnostics: diag,
        ledger_end: ledger_end.to_string(),
    }
}

const EASTERN_DAY: &str =
    "((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01')";

/// Reads the inputs from PostgreSQL. `up_to` cuts every read at that Eastern day (used by
/// the invariance checks); otherwise the ledger's last day is the cut.
pub fn extract_distress_dataset(
    client: &mut Client,
    up_to: Option<&str>,
    include_unlabelled: bool,
) -> Result<DistressDataset, StoreError> {
    check_schema(client)?;
    let ledger_end: String = match up_to {
        Some(d) => d.to_string(),
        None => client
            .query_one(
                "SELECT COALESCE(max((accepted_at AT TIME ZONE 'America/New_York')::date)::text, '2026-01-01') FROM filing",
                &[],
            )?
            .get(0),
    };
    let mut inputs = DistressInputs::default();

    for r in client.query(
        &format!(
            "SELECT oi.issuer_cik, {EASTERN_DAY}, f.form_type, count(*)
             FROM filing f JOIN ownership_issuer oi ON oi.accession = f.accession
             WHERE f.form_type IN ('3', '4', '5')
               AND f.accepted_at >= TIMESTAMPTZ '2015-01-01 00:00 America/New_York'
               AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date
             GROUP BY 1, 2, 3"
        ),
        &[&ledger_end],
    )? {
        let form: String = r.get(2);
        let n: i64 = r.get(3);
        inputs.insider_filings.push((
            r.get(0),
            r.get(1),
            form.as_bytes().first().map_or(0, |b| b - b'0'),
            u32::try_from(n).unwrap_or(u32::MAX),
        ));
    }

    for r in client.query(
        &format!(
            "SELECT DISTINCT t.issuer_cik, t.owner_cik, t.code, {EASTERN_DAY}
             FROM insider_transaction t JOIN filing f ON f.accession = t.accession
             WHERE t.code IN ('S', 'P') AND NOT t.is_derivative
               AND f.accepted_at >= TIMESTAMPTZ '2015-01-01 00:00 America/New_York'
               AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date"
        ),
        &[&ledger_end],
    )? {
        let code: String = r.get(2);
        inputs.trades.push((
            r.get(0),
            r.get(1),
            code.as_bytes().first().copied().unwrap_or(0),
            r.get(3),
        ));
    }

    for r in client.query(
        "SELECT issuer_cik, known_on - DATE '1970-01-01', form, item FROM issuer_filing_item
         WHERE known_on <= $1::text::date AND (item IN ('1.03', '3.01') OR form LIKE 'NT %')",
        &[&ledger_end],
    )? {
        let form: String = r.get(2);
        let item: String = r.get(3);
        let kind = match item.as_str() {
            "1.03" => EventKind::Bankruptcy,
            "3.01" => EventKind::ListingNotice,
            _ if form.starts_with("NT ") => EventKind::LateNotice,
            _ => continue,
        };
        inputs.events.push((r.get(0), r.get(1), kind));
    }

    for r in client.query(
        "SELECT issuer_cik, known_on - DATE '1970-01-01', form FROM delisting
         WHERE item = '' AND known_on <= $1::text::date",
        &[&ledger_end],
    )? {
        let form: String = r.get(2);
        let kind = if form.starts_with("15") {
            EventKind::Form15
        } else if form.starts_with("25") {
            EventKind::Form25
        } else {
            continue;
        };
        inputs.events.push((r.get(0), r.get(1), kind));
    }

    for r in client.query(
        &format!(
            "SELECT c.subject_cik, {EASTERN_DAY}
             FROM contest_filing c JOIN filing f ON f.accession = c.accession
             WHERE c.subject_cik IS NOT NULL
               AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date"
        ),
        &[&ledger_end],
    )? {
        inputs
            .events
            .push((r.get(0), r.get(1), EventKind::ProxyContest));
    }

    for r in client.query(
        "SELECT x.cik, x.concept, x.period_start <> '', x.period_end - DATE '1970-01-01',
                x.filed - DATE '1970-01-01', x.value
         FROM financial_fact x
         WHERE x.filed <= $1::text::date
           AND x.cik IN (SELECT DISTINCT issuer_cik FROM ownership_issuer)",
        &[&ledger_end],
    )? {
        let tag: String = r.get(1);
        let Some(concept) = Concept::from_tag(&tag) else {
            continue;
        };
        inputs.facts.push(Fact {
            cik: r.get(0),
            concept,
            annual: r.get(2),
            end: r.get(3),
            filed: r.get(4),
            value: r.get(5),
        });
    }

    let grid = quarter_ends(GRID_FIRST, GRID_LAST);
    Ok(build_distress_samples(
        &inputs,
        &grid,
        &ledger_end,
        include_unlabelled,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> i32 {
        day_num(s).unwrap()
    }

    fn fact(concept: Concept, annual: bool, end: &str, filed: &str, value: f64) -> Fact {
        Fact {
            cik: 1,
            concept,
            annual,
            end: d(end),
            filed: d(filed),
            value,
        }
    }

    /// One company with Form 4s, financials and a bankruptcy on 2021-05-10.
    fn inputs() -> DistressInputs {
        DistressInputs {
            insider_filings: vec![
                (1, d("2020-02-01"), 4, 2),
                (1, d("2020-08-01"), 4, 1),
                (1, d("2020-11-01"), 3, 1),
                (1, d("2021-02-01"), 4, 5),
            ],
            trades: vec![
                (1, 10, b'S', d("2020-11-15")),
                (1, 11, b'S', d("2020-12-01")),
                (1, 10, b'S', d("2020-12-05")),
                (1, 12, b'P', d("2020-03-01")),
            ],
            events: vec![
                (1, d("2021-05-10"), EventKind::Bankruptcy),
                (1, d("2020-10-01"), EventKind::LateNotice),
                (1, d("2020-12-15"), EventKind::ListingNotice),
            ],
            facts: vec![
                fact(Concept::Assets, false, "2019-12-31", "2020-03-01", 1000e6),
                fact(
                    Concept::Liabilities,
                    false,
                    "2019-12-31",
                    "2020-03-01",
                    800e6,
                ),
                fact(Concept::Assets, false, "2020-09-30", "2020-11-05", 900e6),
                fact(
                    Concept::LiabilitiesAndEquity,
                    false,
                    "2020-09-30",
                    "2020-11-05",
                    900e6,
                ),
                fact(Concept::Equity, false, "2020-09-30", "2020-11-05", -100e6),
                fact(Concept::NetIncome, true, "2019-12-31", "2020-03-01", -50e6),
                fact(Concept::Cash, false, "2020-09-30", "2020-11-05", 90e6),
                // Reported only after 2020-12-31: never seen at that quarter end.
                fact(Concept::Assets, false, "2020-12-31", "2021-03-10", 10e6),
            ],
        }
    }

    fn grid() -> Vec<String> {
        quarter_ends("2020-03-31", "2021-12-31")
    }

    #[test]
    fn quarter_end_grid() {
        assert_eq!(
            quarter_ends("2016-03-31", "2016-12-31"),
            vec!["2016-03-31", "2016-06-30", "2016-09-30", "2016-12-31"]
        );
        assert_eq!(quarter_ends(GRID_FIRST, GRID_LAST).len(), 39);
        assert_eq!(day_str(d("2024-02-29")), "2024-02-29");
    }

    #[test]
    fn labels_cover_the_next_365_days_and_recent_cases_are_excluded() {
        let ds = build_distress_samples(&inputs(), &grid(), "2026-12-01", false);
        let y: Vec<(&str, bool)> = ds
            .samples
            .iter()
            .map(|s| (s.known_on.as_str(), s.y))
            .collect();
        // 2020-03-31 .. 2021-03-31 see the 2021-05-10 filing within 365 days (2020-03-31 does
        // not: 2021-03-31 is its window end). Quarter ends after the filing are excluded.
        assert_eq!(
            y,
            vec![
                ("2020-03-31", false),
                ("2020-06-30", true),
                ("2020-09-30", true),
                ("2020-12-31", true),
                ("2021-03-31", true),
            ]
        );
        // 2021-06-30, 2021-09-30 and 2021-12-31 still have Form 3/4/5s in their last 365
        // days but come after the filing: excluded as already in a case.
        assert_eq!(ds.diagnostics.excluded_recent_bankruptcy, 3);
    }

    #[test]
    fn features_read_only_what_was_filed_by_the_quarter_end() {
        let ds = build_distress_samples(&inputs(), &grid(), "2026-12-01", false);
        let at = |t: &str| ds.samples.iter().find(|s| s.known_on == t).unwrap();
        let s = at("2020-12-31");
        let b = &s.base_features;
        // Balance sheet 2020-09-30 (filed 2020-11-05), not the 2020-12-31 one filed in March.
        assert!((b[0] - 900.0_f64.ln_1p()).abs() < 1e-9);
        // Liabilities = (L + E) - E = 900 - (-100) = 1000 -> 1000/900, under the cap of 3.
        assert!((b[1] - 1000.0 / 900.0).abs() < 1e-9);
        // Annual net income of 2019 (end within 550 days), over the 2020-09-30 assets.
        assert!((b[2] - (-50.0 / 900.0)).abs() < 1e-9);
        assert!((b[3] - 0.1).abs() < 1e-9);
        assert_eq!((b[4], b[5]), (1.0, 1.0));
        assert!((b[6] - 92.0 / 365.0).abs() < 1e-9);
        assert!((b[7] - 1.0_f64.ln_1p()).abs() < 1e-9);
        assert_eq!((b[8], b[9]), (1.0, 0.0));
        let f = &s.full_features;
        assert_eq!(f.len(), DISTRESS_FULL_NAMES.len());
        assert_eq!(b.len(), DISTRESS_BASE_NAMES.len());
        assert!(
            (f[10] - 2.0_f64.ln_1p()).abs() < 1e-9,
            "two distinct sellers"
        );
        assert_eq!(f[11], 0.0, "the purchase was more than 180 days before");
        assert!(
            (f[12] - 4.0_f64.ln_1p()).abs() < 1e-9,
            "2 + 1 + 1 filings in the year"
        );
        assert!(f[13].abs() < 1e-9, "2 filings in each half year");
        assert!((f[14] - 1.0_f64.ln_1p()).abs() < 1e-9, "one Form 3");
    }

    #[test]
    fn nothing_known_later_changes_an_earlier_case() {
        let full = build_distress_samples(&inputs(), &grid(), "2026-12-01", true);
        // Cut every input at 2020-12-31, as the database extract would.
        let cut = d("2020-12-31");
        let mut early_in = inputs();
        early_in.insider_filings.retain(|r| r.1 <= cut);
        early_in.trades.retain(|r| r.3 <= cut);
        early_in.events.retain(|r| r.1 <= cut);
        early_in.facts.retain(|f| f.filed <= cut);
        let early = build_distress_samples(&early_in, &grid(), "2020-12-31", true);
        assert!(!early.samples.is_empty());
        for s in &early.samples {
            let later = full
                .samples
                .iter()
                .find(|x| x.case_ref == s.case_ref)
                .unwrap();
            assert_eq!(s.base_features, later.base_features, "{}", s.case_ref);
            assert_eq!(s.full_features, later.full_features, "{}", s.case_ref);
        }
    }

    #[test]
    fn deregistered_and_unfinanced_companies_are_counted_not_dropped_silently() {
        let mut i = inputs();
        i.events.push((1, d("2020-08-01"), EventKind::Form15));
        let ds = build_distress_samples(&i, &grid(), "2026-12-01", false);
        // Form 15 on 2020-08-01 excludes 2020-09-30, 2020-12-31 and 2021-03-31 (later quarter
        // ends are already excluded by the bankruptcy); it is also inside the windows of
        // 2020-03-31 and 2020-06-30.
        assert_eq!(ds.diagnostics.excluded_deregistered, 3);
        assert_eq!(ds.diagnostics.deregistered_in_window, 2);
        let mut j = inputs();
        j.facts.clear();
        let ds = build_distress_samples(&j, &grid(), "2026-12-01", false);
        assert!(ds.samples.is_empty());
        assert!(ds.diagnostics.excluded_no_financials > 0);
    }
}
