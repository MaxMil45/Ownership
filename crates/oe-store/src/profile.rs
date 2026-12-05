//! A 13F manager's profile (roadmap Phase 3, "manager pages"): how
//! concentrated its holdings are, how much it trades, which positions it has
//! held longest, and what industries it holds. Facts computed from its
//! quarterly reports, never a judgement.
//!
//! What a 13F cannot say, said on the page: it lists the quarter end only,
//! so trades inside a quarter that cancel out are invisible, and turnover is
//! an estimate (shares changed times this quarter's price). Only shares
//! (not options or bonds) and positions whose share count is not marked
//! suspect are used.

use crate::db::{check_schema, StoreError};
use postgres::Client;
use std::collections::{BTreeMap, HashMap, HashSet};

/// One position of one quarter.
#[derive(Debug, Clone, PartialEq)]
pub struct PosRow {
    pub period: String,
    pub security_key: String,
    pub issuer_cik: Option<i64>,
    pub issuer_name: String,
    pub shares: f64,
    pub value_usd: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuarterStat {
    pub period: String,
    pub positions: usize,
    pub value_usd: f64,
    pub top1_pct: f64,
    pub top10_pct: f64,
    /// How many of the largest positions it takes to reach half the value.
    pub half_value_positions: usize,
    /// Against the quarter before (none for the first loaded quarter, or after a gap).
    pub change: Option<Change>,
}

/// What changed from the previous quarter.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub prev_period: String,
    pub new_positions: usize,
    pub closed_positions: usize,
    pub added_to: usize,
    pub trimmed: usize,
    /// Value bought and sold at this quarter's prices (closed positions at
    /// the previous quarter's).
    pub bought_usd: f64,
    pub sold_usd: f64,
    /// The smaller of bought and sold, as a percent of the average value of
    /// the two quarters: the usual 13F turnover estimate.
    pub turnover_pct: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LongHeld {
    pub issuer_cik: Option<i64>,
    pub issuer_name: String,
    /// Quarters in a row it has held it, up to the latest loaded.
    pub quarters: usize,
    pub value_usd: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SectorShare {
    /// SIC division letter, or `?` when the company has no SIC code.
    pub division: String,
    pub name: String,
    pub value_usd: f64,
    pub pct: f64,
    /// Share of the previous quarter, when there is one.
    pub prev_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IndustryShare {
    pub description: String,
    pub value_usd: f64,
    pub pct: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManagerProfile {
    pub filer_cik: i64,
    pub period: String,
    /// Oldest first.
    pub quarters: Vec<QuarterStat>,
    /// Longest first, at most 15.
    pub long_held: Vec<LongHeld>,
    pub loaded_quarters: usize,
    pub sectors: Vec<SectorShare>,
    pub industries: Vec<IndustryShare>,
    /// Share of the latest quarter's value whose company has a SIC code.
    pub sic_coverage_pct: f64,
}

/// SIC division of a 2-digit major group: `(letter, name)`.
/// Parses the full SIC code and divides by 100 so 3-digit codes (e.g. `100`
/// for major group 01) work as well as zero-padded 4-digit codes (`0100`).
pub fn sic_division(sic: &str) -> (&'static str, &'static str) {
    let major: u32 = sic.trim().parse::<u32>().ok().map(|n| n / 100).unwrap_or(0);
    match major {
        1..=9 => ("A", "Agriculture, forestry and fishing"),
        10..=14 => ("B", "Mining and energy extraction"),
        15..=17 => ("C", "Construction"),
        20..=39 => ("D", "Manufacturing"),
        40..=49 => ("E", "Transport, communications, utilities"),
        50..=51 => ("F", "Wholesale trade"),
        52..=59 => ("G", "Retail trade"),
        60..=67 => ("H", "Finance, insurance and real estate"),
        70..=89 => ("I", "Services"),
        91..=99 => ("J", "Public administration"),
        _ => ("?", "No industry code on file"),
    }
}

use crate::rows::period_months as months;

fn price(r: &PosRow) -> f64 {
    if r.shares > 0.0 {
        r.value_usd / r.shares
    } else {
        0.0
    }
}

/// The profile from a manager's positions of every loaded quarter and the
/// SIC code (`code`, `description`) of each company, for `period` (the
/// manager's latest if `None`).
pub fn profile_from_rows(
    filer_cik: i64,
    rows: &[PosRow],
    sic: &HashMap<i64, (String, String)>,
    period: Option<&str>,
) -> Option<ManagerProfile> {
    let mut by_period: BTreeMap<&str, Vec<&PosRow>> = BTreeMap::new();
    for r in rows {
        by_period.entry(r.period.as_str()).or_default().push(r);
    }
    let latest = match period {
        Some(p) => by_period.keys().copied().find(|k| *k == p)?,
        None => *by_period.keys().next_back()?,
    };
    let periods: Vec<&str> = by_period.keys().copied().filter(|p| *p <= latest).collect();

    let mut quarters: Vec<QuarterStat> = Vec::new();
    for (i, p) in periods.iter().enumerate() {
        let pos = &by_period[p];
        let mut values: Vec<f64> = pos.iter().map(|r| r.value_usd).collect();
        values.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        let total: f64 = values.iter().sum();
        let share = |n: usize| {
            if total > 0.0 {
                values.iter().take(n).sum::<f64>() / total * 100.0
            } else {
                0.0
            }
        };
        let mut running = 0.0;
        let half = values
            .iter()
            .position(|v| {
                running += v;
                running * 2.0 >= total
            })
            .map_or(values.len(), |i| i + 1);
        let change = (i > 0 && months(p) - months(periods[i - 1]) == 3).then(|| {
            let prev_p = periods[i - 1];
            let prev: HashMap<&str, &&PosRow> = by_period[prev_p]
                .iter()
                .map(|r| (r.security_key.as_str(), r))
                .collect();
            let now: HashMap<&str, &&PosRow> =
                pos.iter().map(|r| (r.security_key.as_str(), r)).collect();
            let (mut bought, mut sold) = (0.0f64, 0.0f64);
            let (mut new_n, mut closed_n, mut added, mut trimmed) = (0, 0, 0, 0);
            for (k, r) in &now {
                match prev.get(k) {
                    None => {
                        new_n += 1;
                        bought += r.value_usd;
                    }
                    Some(o) => {
                        let d = (r.shares - o.shares) * price(r);
                        if r.shares > o.shares * 1.005 {
                            added += 1;
                            bought += d;
                        } else if r.shares < o.shares * 0.995 {
                            trimmed += 1;
                            sold -= d;
                        }
                    }
                }
            }
            for (k, o) in &prev {
                if !now.contains_key(k) {
                    closed_n += 1;
                    sold += o.value_usd;
                }
            }
            let prev_total: f64 = by_period[prev_p].iter().map(|r| r.value_usd).sum();
            let avg = (total + prev_total) / 2.0;
            Change {
                prev_period: prev_p.to_string(),
                new_positions: new_n,
                closed_positions: closed_n,
                added_to: added,
                trimmed,
                bought_usd: bought,
                sold_usd: sold,
                turnover_pct: if avg > 0.0 {
                    bought.min(sold) / avg * 100.0
                } else {
                    0.0
                },
            }
        });
        quarters.push(QuarterStat {
            period: p.to_string(),
            positions: pos.len(),
            value_usd: total,
            top1_pct: share(1),
            top10_pct: share(10),
            half_value_positions: half,
            change,
        });
    }

    // Held in a row up to the latest quarter.
    let mut streak: HashMap<&str, usize> = HashMap::new();
    for r in &by_period[latest] {
        streak.insert(r.security_key.as_str(), 1);
    }
    let mut live: HashSet<&str> = streak.keys().copied().collect();
    let mut next = latest;
    for p in periods.iter().rev().skip(1) {
        if months(next) - months(p) != 3 {
            break;
        }
        let here: HashSet<&str> = by_period[p]
            .iter()
            .map(|r| r.security_key.as_str())
            .collect();
        live.retain(|k| here.contains(k));
        for k in &live {
            *streak.get_mut(k).expect("started above") += 1;
        }
        next = p;
    }
    let mut long_held: Vec<LongHeld> = by_period[latest]
        .iter()
        .map(|r| LongHeld {
            issuer_cik: r.issuer_cik,
            issuer_name: r.issuer_name.clone(),
            quarters: streak[r.security_key.as_str()],
            value_usd: r.value_usd,
        })
        .collect();
    long_held.sort_by(|a, b| {
        b.quarters.cmp(&a.quarters).then_with(|| {
            b.value_usd
                .partial_cmp(&a.value_usd)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    long_held.truncate(15);

    // Industries of the latest quarter, against the one before.
    let division_of = |r: &PosRow| -> (&'static str, &'static str) {
        r.issuer_cik
            .and_then(|c| sic.get(&c))
            .map_or(("?", "No industry code on file"), |(code, _)| {
                sic_division(code)
            })
    };
    let tally = |p: &str| -> (BTreeMap<&'static str, (&'static str, f64)>, f64, f64) {
        let mut d: BTreeMap<&'static str, (&'static str, f64)> = BTreeMap::new();
        let (mut total, mut covered) = (0.0, 0.0);
        for r in &by_period[p] {
            let (letter, name) = division_of(r);
            d.entry(letter).or_insert((name, 0.0)).1 += r.value_usd;
            total += r.value_usd;
            if letter != "?" {
                covered += r.value_usd;
            }
        }
        (d, total, covered)
    };
    let (now_d, total, covered) = tally(latest);
    let prev_period = periods
        .iter()
        .rev()
        .nth(1)
        .copied()
        .filter(|p| months(latest) - months(p) == 3);
    let prev_d = prev_period.map(tally);
    let mut sectors: Vec<SectorShare> = now_d
        .iter()
        .map(|(letter, (name, v))| SectorShare {
            division: (*letter).to_string(),
            name: (*name).to_string(),
            value_usd: *v,
            pct: if total > 0.0 { v / total * 100.0 } else { 0.0 },
            prev_pct: prev_d.as_ref().map(|(pd, pt, _)| {
                if *pt > 0.0 {
                    pd.get(letter).map_or(0.0, |x| x.1) / pt * 100.0
                } else {
                    0.0
                }
            }),
        })
        .collect();
    sectors.sort_by(|a, b| {
        b.value_usd
            .partial_cmp(&a.value_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut inds: HashMap<String, f64> = HashMap::new();
    for r in &by_period[latest] {
        if let Some((_, d)) = r.issuer_cik.and_then(|c| sic.get(&c)) {
            if !d.is_empty() {
                *inds.entry(d.clone()).or_default() += r.value_usd;
            }
        }
    }
    let mut industries: Vec<IndustryShare> = inds
        .into_iter()
        .map(|(description, value_usd)| IndustryShare {
            pct: if total > 0.0 {
                value_usd / total * 100.0
            } else {
                0.0
            },
            description,
            value_usd,
        })
        .collect();
    industries.sort_by(|a, b| {
        b.value_usd
            .partial_cmp(&a.value_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.description.cmp(&b.description))
    });
    industries.truncate(10);

    Some(ManagerProfile {
        filer_cik,
        period: latest.to_string(),
        quarters,
        long_held,
        loaded_quarters: periods.len(),
        sectors,
        industries,
        sic_coverage_pct: if total > 0.0 {
            covered / total * 100.0
        } else {
            0.0
        },
    })
}

/// A manager's profile from the database (shares only, no options, no
/// suspect share counts).
pub fn manager_profile(
    client: &mut Client,
    filer_cik: i64,
    period: Option<&str>,
) -> Result<Option<ManagerProfile>, StoreError> {
    check_schema(client)?;
    let rows: Vec<PosRow> = client
        .query(
            "SELECT period::text, security_key, issuer_cik, issuer_name, shares, value_usd
             FROM f13_position
             WHERE filer_cik = $1 AND put_call IS NULL AND share_type = 'SH' AND NOT shares_suspect
               AND shares > 0",
            &[&filer_cik],
        )?
        .iter()
        .map(|r| PosRow {
            period: r.get(0),
            security_key: r.get(1),
            issuer_cik: r.get(2),
            issuer_name: r.get(3),
            shares: r.get(4),
            value_usd: r.get(5),
        })
        .collect();
    if rows.is_empty() {
        return Ok(None);
    }
    let ciks: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.issuer_cik)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let sic: HashMap<i64, (String, String)> = client
        .query(
            "SELECT cik, sic, sic_description FROM issuer_sic WHERE cik = ANY($1) AND sic <> ''",
            &[&ciks],
        )?
        .iter()
        .map(|r| (r.get(0), (r.get(1), r.get(2))))
        .collect();
    Ok(profile_from_rows(filer_cik, &rows, &sic, period))
}

/// Replaces the stored SIC codes of `rows`: (CIK, code, description).
pub fn store_issuer_sic(
    client: &mut Client,
    rows: &[(i64, String, String)],
) -> Result<u64, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    let mut n = 0u64;
    for (cik, code, description) in rows {
        tx.execute(
            "INSERT INTO issuer_sic (cik, sic, sic_description, fetched_on) VALUES ($1, $2, $3, current_date)
             ON CONFLICT (cik) DO UPDATE SET sic = EXCLUDED.sic, sic_description = EXCLUDED.sic_description,
                                             fetched_on = EXCLUDED.fetched_on",
            &[cik, code, description],
        )?;
        n += 1;
    }
    tx.commit()?;
    Ok(n)
}

/// Companies held in the last `quarters` loaded quarters that at least
/// `min_managers` managers reported (any manager) with no SIC code stored yet.
pub fn issuers_needing_sic(
    client: &mut Client,
    quarters: i64,
    min_managers: i32,
) -> Result<Vec<i64>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT DISTINCT p.issuer_cik FROM f13_position p
             WHERE p.issuer_cik IS NOT NULL
               AND p.period IN (SELECT period FROM f13_period WHERE managers >= $2 ORDER BY period DESC LIMIT $1)
               AND NOT EXISTS (SELECT 1 FROM issuer_sic s WHERE s.cik = p.issuer_cik)
             ORDER BY 1",
            &[&quarters, &min_managers],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(period: &str, key: &str, cik: i64, shares: f64, price: f64) -> PosRow {
        PosRow {
            period: period.into(),
            security_key: key.into(),
            issuer_cik: Some(cik),
            issuer_name: format!("CO{cik}"),
            shares,
            value_usd: shares * price,
        }
    }

    fn rows() -> Vec<PosRow> {
        vec![
            // Q1: A 100 @10, B 100 @10, C 50 @20
            pos("2026-03-31", "a", 1, 100.0, 10.0),
            pos("2026-03-31", "b", 2, 100.0, 10.0),
            pos("2026-03-31", "c", 3, 50.0, 20.0),
            // Q2: A doubled @12, B sold out, C unchanged @20, D new 10 @30
            pos("2026-06-30", "a", 1, 200.0, 12.0),
            pos("2026-06-30", "c", 3, 50.0, 20.0),
            pos("2026-06-30", "d", 4, 10.0, 30.0),
        ]
    }

    #[test]
    fn divisions_follow_the_sic_major_groups() {
        assert_eq!(sic_division("3571").0, "D");
        assert_eq!(sic_division("6022").0, "H");
        assert_eq!(sic_division("4911").0, "E");
        assert_eq!(sic_division("1311").0, "B");
        assert_eq!(sic_division("").0, "?");
    }

    #[test]
    fn concentration_and_turnover_from_two_quarters() {
        let sic: HashMap<i64, (String, String)> = [
            (1, ("3571".to_string(), "Electronic Computers".to_string())),
            (
                3,
                ("6022".to_string(), "State Commercial Banks".to_string()),
            ),
        ]
        .into_iter()
        .collect();
        let p = profile_from_rows(9, &rows(), &sic, None).unwrap();
        assert_eq!((p.period.as_str(), p.loaded_quarters), ("2026-06-30", 2));
        let q1 = &p.quarters[0];
        assert_eq!((q1.positions, q1.value_usd), (3, 3000.0));
        assert!(q1.change.is_none());
        let q2 = &p.quarters[1];
        assert_eq!(q2.value_usd, 2400.0 + 1000.0 + 300.0);
        assert!((q2.top1_pct - 2400.0 / 3700.0 * 100.0).abs() < 1e-9);
        assert_eq!(q2.half_value_positions, 1);
        let c = q2.change.as_ref().unwrap();
        assert_eq!(
            (c.new_positions, c.closed_positions, c.added_to, c.trimmed),
            (1, 1, 1, 0)
        );
        // Bought: A +100 @12 = 1200, D new 300; sold: B closed at last quarter's 1000.
        assert_eq!((c.bought_usd, c.sold_usd), (1500.0, 1000.0));
        assert!((c.turnover_pct - 1000.0 / ((3700.0 + 3000.0) / 2.0) * 100.0).abs() < 1e-9);
    }

    #[test]
    fn longest_held_counts_quarters_in_a_row() {
        let p = profile_from_rows(9, &rows(), &HashMap::new(), None).unwrap();
        let a = p
            .long_held
            .iter()
            .find(|l| l.issuer_cik == Some(1))
            .unwrap();
        let d = p
            .long_held
            .iter()
            .find(|l| l.issuer_cik == Some(4))
            .unwrap();
        assert_eq!((a.quarters, d.quarters), (2, 1));
        assert_eq!(p.long_held[0].quarters, 2);
    }

    #[test]
    fn a_gap_in_quarters_breaks_the_comparison() {
        let mut r = rows();
        for x in &mut r {
            if x.period == "2026-03-31" {
                x.period = "2025-12-31".into();
            }
        }
        r.push(pos("2026-03-31", "z", 9, 1.0, 1.0));
        r.retain(|x| x.period != "2025-12-31" || x.security_key != "b");
        let p = profile_from_rows(9, &r, &HashMap::new(), None).unwrap();
        let last = p.quarters.last().unwrap();
        assert_eq!(last.period, "2026-06-30");
        assert!(last.change.is_some(), "Q1 2026 is the quarter before Q2");
        let first = &p.quarters[0];
        assert!(first.change.is_none());
    }

    #[test]
    fn industries_cover_what_has_a_code() {
        let sic: HashMap<i64, (String, String)> =
            [(1, ("3571".to_string(), "Electronic Computers".to_string()))]
                .into_iter()
                .collect();
        let p = profile_from_rows(9, &rows(), &sic, None).unwrap();
        assert_eq!(p.sectors[0].division, "D");
        assert!((p.sic_coverage_pct - 2400.0 / 3700.0 * 100.0).abs() < 1e-9);
        assert_eq!(p.industries[0].description, "Electronic Computers");
        let unknown = p.sectors.iter().find(|s| s.division == "?").unwrap();
        assert_eq!(
            unknown.prev_pct.map(|x| (x * 10.0).round()),
            Some(((1000.0 + 1000.0) / 3000.0 * 100.0 * 10.0_f64).round())
        );
    }

    #[test]
    fn sic_division_handles_three_and_four_digit_codes() {
        assert_eq!(sic_division("0100").0, "A");
        assert_eq!(sic_division("100").0, "A");
        assert_eq!(sic_division("3571").0, "D");
        assert_eq!(sic_division("7370").0, "I");
        assert_eq!(sic_division("").0, "?");
    }
}
