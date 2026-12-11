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
    /// Managers added together under this name: 1 for a single manager,
    /// more for a fund family (see [`company_changes_with`]).
    pub family_size: usize,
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

use crate::rows::period_months as months;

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
                    family_size: 1,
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
                        family_size: 1,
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

/// Each child's top parent from `(parent, child)` investor pairs (a 13F
/// "reports for" relationship): follow the parents up to the top. A child with
/// several parents takes the smallest id; a loop stops where it closes.
pub fn family_roots(edges: &[(String, String)]) -> HashMap<String, String> {
    let mut parent_of: HashMap<&str, &str> = HashMap::new();
    for (p, c) in edges {
        if p == c {
            continue;
        }
        parent_of
            .entry(c.as_str())
            .and_modify(|cur| {
                if p.as_str() < *cur {
                    *cur = p.as_str();
                }
            })
            .or_insert(p.as_str());
    }
    let mut roots = HashMap::new();
    for child in parent_of.keys() {
        let mut at: &str = child;
        let mut seen = vec![at];
        while let Some(next) = parent_of.get(at) {
            if seen.contains(next) {
                break;
            }
            seen.push(next);
            at = next;
        }
        roots.insert((*child).to_string(), at.to_string());
    }
    roots
}

/// (period, filer CIK, shares)
pub type PositionRow = (String, i64, f64);

/// Add each fund family's managers together: `rows` are (period, filer,
/// shares), `investor_of` gives a filer's investor, `roots` the family top of
/// an investor. Returns the rows with every filer replaced by its family's
/// representative (the top's own filer when it files, else the lowest CIK) and
/// how many filers each representative stands for.
pub fn group_families(
    rows: &[(String, i64, f64)],
    investor_of: &HashMap<i64, String>,
    roots: &HashMap<String, String>,
) -> (Vec<PositionRow>, HashMap<i64, usize>) {
    // family key -> filers in it
    let mut members: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let mut filers: Vec<i64> = rows.iter().map(|r| r.1).collect();
    filers.sort_unstable();
    filers.dedup();
    for f in &filers {
        let key = match investor_of.get(f) {
            Some(inv) => roots.get(inv).unwrap_or(inv).clone(),
            None => format!("cik:{f}"),
        };
        members.entry(key).or_default().push(*f);
    }
    let mut rep_of: HashMap<i64, i64> = HashMap::new();
    let mut sizes: HashMap<i64, usize> = HashMap::new();
    for (key, list) in &members {
        let own = list
            .iter()
            .copied()
            .find(|f| investor_of.get(f).is_some_and(|i| i == key));
        let rep = own.unwrap_or(list[0]);
        for f in list {
            rep_of.insert(*f, rep);
        }
        sizes.insert(rep, list.len());
    }
    let grouped = rows
        .iter()
        .map(|(p, f, s)| (p.clone(), rep_of[f], *s))
        .collect();
    (grouped, sizes)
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
    company_changes_with(client, issuer_cik, min_managers, top, false)
}

/// Like [`company_changes`]; with `families` a manager and the managers its
/// 13F reports include or are reported by (`investor_relationship` kind
/// `reports_for`) are added together as one holder, named after the top one.
pub fn company_changes_with(
    client: &mut Client,
    issuer_cik: i64,
    min_managers: i32,
    top: usize,
    families: bool,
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
    let (rows, sizes) = if families {
        let mut filers: Vec<i64> = rows.iter().map(|r| r.1).collect();
        filers.sort_unstable();
        filers.dedup();
        let keys: Vec<String> = filers.iter().map(|f| format!("cik:{f}")).collect();
        let investor_of: HashMap<i64, String> = client
            .query(
                "SELECT identity_key, investor_id FROM identity WHERE identity_key = ANY($1)",
                &[&keys],
            )?
            .iter()
            .filter_map(|r| {
                let key: String = r.get(0);
                key.strip_prefix("cik:")
                    .and_then(|n| n.parse::<i64>().ok())
                    .map(|n| (n, r.get::<_, String>(1)))
            })
            .collect();
        let edges: Vec<(String, String)> = client
            .query(
                "SELECT parent, CASE WHEN parent = from_investor THEN to_investor ELSE from_investor END
                 FROM investor_relationship WHERE kind = 'reports_for' AND parent IS NOT NULL",
                &[],
            )?
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect();
        group_families(&rows, &investor_of, &family_roots(&edges))
    } else {
        (rows, HashMap::new())
    };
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
            m.family_size = sizes.get(&m.filer_cik).copied().unwrap_or(1);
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
    fn families_add_up_under_the_top_manager() {
        let edges = vec![
            ("inv:top".to_string(), "inv:mid".to_string()),
            ("inv:mid".to_string(), "inv:leaf".to_string()),
            ("inv:loop2".to_string(), "inv:loop1".to_string()),
            ("inv:loop1".to_string(), "inv:loop2".to_string()),
        ];
        let roots = family_roots(&edges);
        assert_eq!(roots["inv:leaf"], "inv:top");
        assert_eq!(roots["inv:mid"], "inv:top");
        assert!(roots.contains_key("inv:loop1")); // a loop ends, no hang
        let investor_of: HashMap<i64, String> = [
            (10, "inv:top"),
            (20, "inv:mid"),
            (30, "inv:leaf"),
            (40, "inv:alone"),
        ]
        .into_iter()
        .map(|(c, i)| (c, i.to_string()))
        .collect();
        let rows = vec![
            r("2026-03-31", 20, 5.0),
            r("2026-03-31", 30, 7.0),
            r("2026-03-31", 40, 1.0),
            r("2026-03-31", 10, 100.0),
            r("2026-06-30", 30, 9.0),
            r("2026-06-30", 99, 2.0), // no investor: itself
        ];
        let (g, sizes) = group_families(&rows, &investor_of, &roots);
        let q = changes_from_rows(&g, &HashMap::new(), 5);
        assert_eq!((q[0].holders, q[0].shares), (2, 113.0));
        // the family is represented by the top's own filer
        assert!(g.iter().filter(|r| r.1 == 10).count() >= 4);
        assert_eq!(sizes[&10], 3);
        assert_eq!(sizes[&40], 1);
        // without the top's filer in the rows, the lowest CIK stands in
        let (g2, s2) = group_families(
            &[r("2026-06-30", 30, 9.0), r("2026-06-30", 20, 1.0)],
            &investor_of,
            &roots,
        );
        assert!(g2.iter().all(|x| x.1 == 20));
        assert_eq!(s2[&20], 2);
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
