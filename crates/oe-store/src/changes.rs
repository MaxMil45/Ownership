//! How a company's ownership by 13F managers changed, quarter by quarter
//! (roadmap Phase 3, "ownership over time"): how many managers held it, how
//! many shares, who opened or closed a position, and who bought or sold the
//! most between two quarter ends.
//!
//! A 13F shows quarter ends. A manager who skipped a report looks like one
//! who closed and later reopened a position; the page says so. Shares only
//! (no options), summed over share classes, share counts marked as wrong
//! left out.

use crate::db::{check_schema, StoreError};
use postgres::Client;
use std::collections::{BTreeMap, HashMap};

/// The most a company's quarter-to-quarter list shows of each kind.
pub const TOP_MOVERS: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Mover {
    pub filer_cik: i64,
    pub name: String,
    pub shares_before: f64,
    pub shares_after: f64,
}

impl Mover {
    pub fn delta(&self) -> f64 {
        self.shares_after - self.shares_before
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuarterChange {
    pub period: String,
    pub holders: usize,
    pub shares: f64,
    /// Shares outstanding at that quarter end, when known.
    pub outstanding: Option<f64>,
    /// Against the quarter before, when it is the previous calendar quarter.
    pub prev_period: Option<String>,
    pub new_holders: usize,
    pub closed_holders: usize,
    pub increased: usize,
    pub decreased: usize,
    /// Shares added by managers who held it before (and by new holders), and
    /// shares removed (and by managers who closed): both positive numbers.
    pub bought_shares: f64,
    pub sold_shares: f64,
    /// Largest increases first (new holders included).
    pub top_buyers: Vec<Mover>,
    /// Largest decreases first (closed positions included).
    pub top_sellers: Vec<Mover>,
}

fn months(period: &str) -> i32 {
    let y: i32 = period.get(..4).and_then(|v| v.parse().ok()).unwrap_or(0);
    let m: i32 = period.get(5..7).and_then(|v| v.parse().ok()).unwrap_or(1);
    y * 12 + m
}

/// Quarter-to-quarter changes from each manager's shares per quarter:
/// `rows` are (period, filer, shares), `outstanding` the count per period.
/// Names are filled in by the caller. Oldest first.
pub fn changes_from_rows(
    rows: &[(String, i64, f64)],
    outstanding: &HashMap<String, f64>,
    top: usize,
) -> Vec<QuarterChange> {
    let mut by_period: BTreeMap<&str, HashMap<i64, f64>> = BTreeMap::new();
    for (p, f, s) in rows {
        *by_period
            .entry(p.as_str())
            .or_default()
            .entry(*f)
            .or_default() += s;
    }
    let periods: Vec<&str> = by_period.keys().copied().collect();
    let mut out = Vec::with_capacity(periods.len());
    for (i, p) in periods.iter().enumerate() {
        let now = &by_period[p];
        let prev = (i > 0 && months(p) - months(periods[i - 1]) == 3)
            .then(|| (periods[i - 1], &by_period[periods[i - 1]]));
        let mut q = QuarterChange {
            period: (*p).to_string(),
            holders: now.len(),
            shares: now.values().sum(),
            outstanding: outstanding.get(*p).copied(),
            prev_period: prev.map(|(pp, _)| pp.to_string()),
            new_holders: 0,
            closed_holders: 0,
            increased: 0,
            decreased: 0,
            bought_shares: 0.0,
            sold_shares: 0.0,
            top_buyers: Vec::new(),
            top_sellers: Vec::new(),
        };
        if let Some((_, before)) = prev {
            let mut moves: Vec<Mover> = Vec::new();
            for (f, s) in now {
                let b = before.get(f).copied().unwrap_or(0.0);
                if before.contains_key(f) {
                    if *s > b * 1.005 {
                        q.increased += 1;
                    } else if *s < b * 0.995 {
                        q.decreased += 1;
                    } else {
                        continue;
                    }
                } else {
                    q.new_holders += 1;
                }
                moves.push(Mover {
                    filer_cik: *f,
                    name: String::new(),
                    shares_before: b,
                    shares_after: *s,
                });
            }
            for (f, b) in before {
                if !now.contains_key(f) {
                    q.closed_holders += 1;
                    moves.push(Mover {
                        filer_cik: *f,
                        name: String::new(),
                        shares_before: *b,
                        shares_after: 0.0,
                    });
                }
            }
            for m in &moves {
                if m.delta() > 0.0 {
                    q.bought_shares += m.delta();
                } else {
                    q.sold_shares -= m.delta();
                }
            }
            let by_delta = |a: &Mover, b: &Mover| {
                b.delta()
                    .partial_cmp(&a.delta())
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.filer_cik.cmp(&b.filer_cik))
            };
            let mut buyers: Vec<Mover> =
                moves.iter().filter(|m| m.delta() > 0.0).cloned().collect();
            buyers.sort_by(by_delta);
            buyers.truncate(top);
            let mut sellers: Vec<Mover> = moves.into_iter().filter(|m| m.delta() < 0.0).collect();
            sellers.sort_by(|a, b| by_delta(b, a));
            sellers.truncate(top);
            q.top_buyers = buyers;
            q.top_sellers = sellers;
        }
        out.push(q);
    }
    out
}

/// A company's quarter-to-quarter ownership changes, oldest first, for the
/// quarters at least `min_managers` managers reported, up to the newest
/// complete quarter.
pub fn company_changes(
    client: &mut Client,
    issuer_cik: i64,
    min_managers: i32,
    top: usize,
) -> Result<Vec<QuarterChange>, StoreError> {
    check_schema(client)?;
    // A quarter still being filed would make every manager that has not
    // reported yet look like a seller: stop at the newest complete one.
    let Some(last_complete) = crate::f13::latest_complete_period(client)? else {
        return Ok(Vec::new());
    };
    let rows: Vec<(String, i64, f64)> = client
        .query(
            "SELECT p.period::text, p.filer_cik, sum(p.shares)
             FROM f13_position p JOIN f13_period fp ON fp.period = p.period AND fp.managers >= $2
             WHERE p.issuer_cik = $1 AND p.put_call IS NULL AND p.share_type = 'SH' AND NOT p.shares_suspect
               AND p.period <= $3::text::date
             GROUP BY p.period, p.filer_cik",
            &[&issuer_cik, &min_managers, &last_complete],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let outstanding: HashMap<String, f64> = client
        .query(
            "SELECT period::text, shares FROM issuer_shares WHERE issuer_cik = $1",
            &[&issuer_cik],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let mut quarters = changes_from_rows(&rows, &outstanding, top);
    let ciks: Vec<i64> = quarters
        .iter()
        .flat_map(|q| q.top_buyers.iter().chain(&q.top_sellers))
        .map(|m| m.filer_cik)
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    let names: HashMap<i64, String> = client
        .query(
            "SELECT filer_cik, name FROM f13_manager WHERE filer_cik = ANY($1)",
            &[&ciks],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    for q in &mut quarters {
        for m in q.top_buyers.iter_mut().chain(q.top_sellers.iter_mut()) {
            m.name = names
                .get(&m.filer_cik)
                .cloned()
                .unwrap_or_else(|| format!("CIK {}", m.filer_cik));
        }
    }
    Ok(quarters)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(p: &str, f: i64, s: f64) -> (String, i64, f64) {
        (p.to_string(), f, s)
    }

    #[test]
    fn who_opened_closed_bought_and_sold() {
        let rows = vec![
            r("2026-03-31", 1, 100.0),
            r("2026-03-31", 2, 50.0),
            r("2026-03-31", 3, 10.0),
            r("2026-03-31", 4, 80.0),
            r("2026-06-30", 1, 150.0), // +50
            r("2026-06-30", 2, 20.0),  // -30
            r("2026-06-30", 4, 80.2),  // unchanged (under 0.5%)
            r("2026-06-30", 5, 25.0),  // new
                                       // 3 closed (-10)
        ];
        let out: HashMap<String, f64> = [("2026-06-30".to_string(), 1000.0)].into_iter().collect();
        let q = changes_from_rows(&rows, &out, 2);
        assert_eq!(q.len(), 2);
        assert!(q[0].prev_period.is_none());
        let c = &q[1];
        assert_eq!((c.holders, c.shares), (4, 150.0 + 20.0 + 80.2 + 25.0));
        assert_eq!(c.outstanding, Some(1000.0));
        assert_eq!(
            (c.new_holders, c.closed_holders, c.increased, c.decreased),
            (1, 1, 1, 1)
        );
        assert_eq!((c.bought_shares, c.sold_shares), (75.0, 40.0));
        assert_eq!(
            c.top_buyers.iter().map(|m| m.filer_cik).collect::<Vec<_>>(),
            [1, 5]
        );
        assert_eq!(
            c.top_sellers
                .iter()
                .map(|m| m.filer_cik)
                .collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(c.top_sellers[1].shares_after, 0.0);
    }

    #[test]
    fn a_missing_quarter_breaks_the_comparison() {
        let rows = vec![r("2025-12-31", 1, 10.0), r("2026-06-30", 1, 20.0)];
        let q = changes_from_rows(&rows, &HashMap::new(), 5);
        assert!(q[1].prev_period.is_none());
        assert_eq!((q[1].new_holders, q[1].bought_shares), (0, 0.0));
    }

    #[test]
    fn classes_of_one_manager_add_up() {
        let rows = vec![
            r("2026-03-31", 1, 10.0),
            r("2026-03-31", 1, 5.0),
            r("2026-06-30", 1, 15.0),
        ];
        let q = changes_from_rows(&rows, &HashMap::new(), 5);
        assert_eq!((q[0].holders, q[0].shares), (1, 15.0));
        assert_eq!(
            (q[1].increased, q[1].decreased, q[1].new_holders),
            (0, 0, 0)
        );
    }
}
