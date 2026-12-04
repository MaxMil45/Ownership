//! Evidence studies (roadmap Phase 4): the common method is
//! `studies/method.v1.md`, each study's question, groups and contrasts are in
//! `studies/specs/<name>.v<N>.md`. The specs are compiled in, so a run records
//! the SHA-256 of the exact text it followed.
//!
//! A study reads only the ledger, the event feed and `outcome` (built by
//! [`crate::build_outcomes`]); the statistics below are pure so they can be
//! tested without a database.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use postgres::Client;

use crate::db::{check_schema, StoreError};
use crate::prices::BENCHMARK;
use crate::profile::sic_division;
use crate::rows::copy_field;

/// The common method of every study in this file.
pub const METHOD: &str = "method@1";
/// Its text (`studies/method.v1.md`).
pub const METHOD_SPEC: &str = include_str!("../../../studies/method.v1.md");
/// Bootstrap draws per figure (method@1).
pub const DRAWS: usize = 2000;
/// Groups with fewer measured cases get no ranges (method@1).
pub const MIN_FOR_RANGES: usize = 30;

/// One study: its spec and the population query.
#[derive(Debug)]
pub struct StudyDef {
    /// `insider.buy_by_role`
    pub name: &'static str,
    pub version: u32,
    pub method: &'static str,
    /// The spec's text.
    pub spec: &'static str,
    /// Declared groups, in report order.
    pub groups: &'static [&'static str],
    /// Declared contrasts (a − b, median matched excess at 252 days).
    pub contrasts: &'static [(&'static str, &'static str)],
    /// Returns `kind, ref, grp, issuer_cik, known_on, receipt` (`$1` = the
    /// price file's last day); `kind, ref` are the keys of `outcome`.
    population: &'static str,
}

impl StudyDef {
    /// `insider.buy_by_role@1`
    pub fn id(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }

    /// k: groups + contrasts (the Bonferroni divisor of method@1).
    pub fn comparisons(&self) -> usize {
        self.groups.len() + self.contrasts.len()
    }

    /// SHA-256 of the spec with line endings normalised (a Windows checkout
    /// must give the same hash).
    pub fn spec_sha256(&self) -> String {
        oe_core::sha256_hex(self.spec.replace('\r', "").as_bytes())
    }

    /// The seed of the bootstrap: FNV-1a of the study id.
    pub fn seed(&self) -> u64 {
        fnv1a(&self.id())
    }
}

macro_rules! insider_buys {
    () => {
        "WITH buys AS (
    SELECT t.issuer_cik, t.owner_cik, t.transaction_date,
           min((f.accepted_at AT TIME ZONE 'America/New_York')::date) AS known_on,
           (array_agg(t.accession ORDER BY f.accepted_at, t.accession))[1] AS first_acc,
           sum(t.shares * t.price_per_share) FILTER (WHERE t.price_per_share > 0
               AND t.price_per_share <= 2000000 AND t.shares * t.price_per_share <= 2000000000)::float8 AS value
    FROM insider_transaction t
    JOIN filing f ON f.accession = t.accession
    WHERE NOT t.is_derivative AND t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D'
      AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
      AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
      AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
    GROUP BY t.issuer_cik, t.owner_cik, t.transaction_date
)
"
    };
}

const BUY_BY_ROLE: &str = concat!(
    insider_buys!(),
    "SELECT 'buy'::text AS kind,
       b.issuer_cik || '|' || b.owner_cik || '|' || b.transaction_date || '|P' AS ref,
       CASE WHEN r.officer_title ~* '(CHIEF EXECUTIVE|(^|[^A-Z])CEO([^A-Z]|$))' THEN 'ceo'
            WHEN r.officer_title ~* '(CHIEF FINANCIAL|(^|[^A-Z])CFO([^A-Z]|$))' THEN 'cfo'
            WHEN r.is_officer THEN 'other_officer'
            WHEN r.is_director THEN 'director'
            WHEN r.is_ten_percent_owner THEN 'ten_percent_owner'
            ELSE 'other' END AS grp,
       b.issuer_cik, b.known_on, b.first_acc AS receipt
FROM buys b
LEFT JOIN LATERAL (
    SELECT * FROM filing_owner_role r
    WHERE r.accession = b.first_acc AND r.owner_cik = b.owner_cik
    ORDER BY r.position LIMIT 1
) r ON true
WHERE b.known_on >= DATE '2015-01-01' AND b.known_on <= $1"
);

const BUY_BY_SIZE: &str = concat!(
    insider_buys!(),
    "SELECT 'buy'::text AS kind,
       b.issuer_cik || '|' || b.owner_cik || '|' || b.transaction_date || '|P' AS ref,
       CASE WHEN b.value IS NULL THEN 'unknown'
            WHEN b.value < 25000 THEN 'under_25k'
            WHEN b.value < 100000 THEN '25k_100k'
            WHEN b.value < 1000000 THEN '100k_1m'
            ELSE '1m_plus' END AS grp,
       b.issuer_cik, b.known_on, b.first_acc AS receipt
FROM buys b
WHERE b.known_on >= DATE '2015-01-01' AND b.known_on <= $1"
);

const CLUSTER_BY_BUYERS: &str = "
SELECT 'event'::text AS kind, e.alert_key AS ref,
       CASE WHEN c.n = 3 THEN '3' WHEN c.n = 4 THEN '4'
            WHEN c.n BETWEEN 5 AND 9 THEN '5_to_9' ELSE '10_plus' END AS grp,
       e.issuer_cik, e.known_on, e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt
FROM event_feed e
CROSS JOIN LATERAL (SELECT jsonb_array_length(e.body::jsonb -> 'people') AS n) c
WHERE e.rule_id = 'insider.cluster_buy@1' AND c.n >= 3
  AND e.known_on >= DATE '2015-01-01' AND e.known_on <= $1";

const PLANNED_FIRST_VS_ROUTINE: &str = "
SELECT 'event'::text AS kind, e.alert_key AS ref,
       CASE WHEN e.headline LIKE '%(first in a year)' THEN 'first_in_year'
            WHEN e.headline LIKE '%(routine seller)' THEN 'routine'
            ELSE 'some_history' END AS grp,
       e.issuer_cik, e.known_on, e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt
FROM event_feed e
WHERE e.rule_id = 'insider.planned_sale@2'
  AND e.known_on >= DATE '2024-04-01' AND e.known_on <= $1";

const PLAN_ENDED_COOLING_OFF: &str = "
SELECT 'event'::text AS kind, e.alert_key AS ref,
       CASE WHEN EXISTS (SELECT 1 FROM jsonb_array_elements_text(e.body::jsonb -> 'details') d
                         WHERE d LIKE 'The plan was adopted %within the 90-day cooling-off%')
                 THEN 'within_cooling_off'
            WHEN EXISTS (SELECT 1 FROM jsonb_array_elements_text(e.body::jsonb -> 'details') d
                         WHERE d LIKE 'The plan was adopted %: it lasted %')
                 THEN 'after_cooling_off'
            ELSE 'adoption_unknown' END AS grp,
       e.issuer_cik, e.known_on, e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt
FROM event_feed e
WHERE e.rule_id = 'insider.plan_terminated@2' AND e.known_on <= $1";

/// Every study `oe study` knows, in the order of the roadmap.
pub static STUDIES: &[StudyDef] = &[
    StudyDef {
        name: "insider.buy_by_role",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.buy_by_role.v1.md"),
        groups: &[
            "ceo",
            "cfo",
            "other_officer",
            "director",
            "ten_percent_owner",
            "other",
        ],
        contrasts: &[("ceo", "director"), ("cfo", "director")],
        population: BUY_BY_ROLE,
    },
    StudyDef {
        name: "insider.buy_by_size",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.buy_by_size.v1.md"),
        groups: &["under_25k", "25k_100k", "100k_1m", "1m_plus", "unknown"],
        contrasts: &[("1m_plus", "under_25k")],
        population: BUY_BY_SIZE,
    },
    StudyDef {
        name: "insider.cluster_buy_by_buyers",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.cluster_buy_by_buyers.v1.md"),
        groups: &["3", "4", "5_to_9", "10_plus"],
        contrasts: &[("5_to_9", "3")],
        population: CLUSTER_BY_BUYERS,
    },
    StudyDef {
        name: "insider.planned_sale_first_vs_routine",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.planned_sale_first_vs_routine.v1.md"),
        groups: &["first_in_year", "some_history", "routine"],
        contrasts: &[("first_in_year", "routine")],
        population: PLANNED_FIRST_VS_ROUTINE,
    },
    StudyDef {
        name: "insider.plan_ended_cooling_off",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.plan_ended_cooling_off.v1.md"),
        groups: &[
            "within_cooling_off",
            "after_cooling_off",
            "adoption_unknown",
        ],
        contrasts: &[("within_cooling_off", "after_cooling_off")],
        population: PLAN_ENDED_COOLING_OFF,
    },
];

/// A study by name (`insider.buy_by_role`) or id (`insider.buy_by_role@1`).
pub fn find_study(name: &str) -> Option<&'static StudyDef> {
    STUDIES.iter().find(|d| d.name == name || d.id() == name)
}

// ---------------------------------------------------------------------------
// Pure part: cases, yardstick cells, figures, bootstrap.

/// What happened to a case at one horizon (method@1, "Counted, never dropped").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseStatus {
    NoSeries,
    NoEntry,
    TooRecent,
    Ended,
    Measured,
}

impl CaseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CaseStatus::NoSeries => "no_series",
            CaseStatus::NoEntry => "no_entry",
            CaseStatus::TooRecent => "too_recent",
            CaseStatus::Ended => "ended",
            CaseStatus::Measured => "measured",
        }
    }
}

/// One case as the study reads it.
#[derive(Debug, Clone, Default)]
pub struct CaseInput {
    pub group: String,
    /// The company has a checked price series.
    pub has_series: bool,
    /// An entry close was found within 10 days.
    pub entry: bool,
    /// Entry at least 365 days before the price file's end.
    pub old252: bool,
    /// Entry at least 92 days before the price file's end.
    pub old63: bool,
    /// Entry month, `YYYY-MM`.
    pub month: Option<String>,
    /// Size band at entry (`micro`, `small`, `mid`, `large`, `unknown`).
    pub band: Option<String>,
    pub sic: Option<String>,
    pub r252: Option<f64>,
    pub x252: Option<f64>,
    pub r63: Option<f64>,
    pub x63: Option<f64>,
}

impl CaseInput {
    pub fn status(&self, horizon: u32) -> CaseStatus {
        let (old, r) = if horizon == 63 {
            (self.old63, self.r63)
        } else {
            (self.old252, self.r252)
        };
        if !self.has_series {
            CaseStatus::NoSeries
        } else if !self.entry {
            CaseStatus::NoEntry
        } else if !old {
            CaseStatus::TooRecent
        } else if r.is_none() {
            CaseStatus::Ended
        } else {
            CaseStatus::Measured
        }
    }

    fn x(&self, horizon: u32) -> Option<f64> {
        if horizon == 63 {
            self.x63
        } else {
            self.x252
        }
    }

    fn r(&self, horizon: u32) -> Option<f64> {
        if horizon == 63 {
            self.r63
        } else {
            self.r252
        }
    }
}

/// One `baseline.any_month` row.
#[derive(Debug, Clone)]
pub struct BaselineRow {
    pub month: String,
    pub band: String,
    pub sic: Option<String>,
    pub x252: Option<f64>,
    pub x63: Option<f64>,
}

/// Median `x` of the baseline rows per cell, at 252 and 63 days.
#[derive(Debug, Default)]
pub struct Yardstick {
    by_band: HashMap<(String, String), [Option<f64>; 2]>,
    by_month: HashMap<String, [Option<f64>; 2]>,
    by_division: HashMap<(String, &'static str), [Option<f64>; 2]>,
}

fn slot(horizon: u32) -> usize {
    usize::from(horizon == 63)
}

impl Yardstick {
    pub fn from_rows(rows: &[BaselineRow]) -> Yardstick {
        type Acc = [Vec<f64>; 2];
        let mut band: HashMap<(String, String), Acc> = HashMap::new();
        let mut month: HashMap<String, Acc> = HashMap::new();
        let mut div: HashMap<(String, &'static str), Acc> = HashMap::new();
        for r in rows {
            let d = r.sic.as_deref().map(|s| sic_division(s).0);
            for (i, v) in [r.x252, r.x63].into_iter().enumerate() {
                let Some(v) = v.filter(|v| v.is_finite()) else {
                    continue;
                };
                if r.band != "unknown" {
                    band.entry((r.month.clone(), r.band.clone())).or_default()[i].push(v);
                }
                month.entry(r.month.clone()).or_default()[i].push(v);
                if let Some(d) = d.filter(|d| *d != "?") {
                    div.entry((r.month.clone(), d)).or_default()[i].push(v);
                }
            }
        }
        fn fold<K: std::hash::Hash + Eq>(m: HashMap<K, Acc>) -> HashMap<K, [Option<f64>; 2]> {
            m.into_iter()
                .map(|(k, [mut a, mut b])| (k, [median(&mut a), median(&mut b)]))
                .collect()
        }
        Yardstick {
            by_band: fold(band),
            by_month: fold(month),
            by_division: fold(div),
        }
    }

    /// The case's cell value: entry month × size band, or the month over all
    /// rows when the band is unknown (or the cell is empty).
    pub fn matched(&self, month: &str, band: Option<&str>, horizon: u32) -> Option<f64> {
        let s = slot(horizon);
        band.filter(|b| *b != "unknown")
            .and_then(|b| self.by_band.get(&(month.to_string(), b.to_string())))
            .and_then(|v| v[s])
            .or_else(|| self.by_month.get(month).and_then(|v| v[s]))
    }

    /// Entry month × SIC division; `None` without a usable code.
    pub fn sector(&self, month: &str, sic: Option<&str>, horizon: u32) -> Option<f64> {
        let d = sic_division(sic?).0;
        if d == "?" {
            return None;
        }
        self.by_division
            .get(&(month.to_string(), d))
            .and_then(|v| v[slot(horizon)])
    }
}

/// Median of the finite values (sorts in place); `None` when empty.
pub fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

fn share_above_zero(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        None
    } else {
        Some(v.iter().filter(|x| **x > 0.0).count() as f64 / v.len() as f64)
    }
}

/// Counts of method@1's survivorship list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub population: u64,
    pub no_series: u64,
    pub no_entry: u64,
    pub too_recent: u64,
    pub ended: u64,
    pub measured: u64,
    /// Measured, but no yardstick cell for the month (should be 0).
    pub no_cell: u64,
}

/// A bootstrap range: the plain 95% one and the adjusted one (1 − 0.05/k).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub lo: f64,
    pub hi: f64,
    pub adj_lo: f64,
    pub adj_hi: f64,
}

impl Range {
    /// The adjusted range is wholly above or below zero (a finding, method@1).
    pub fn adjusted_excludes_zero(&self) -> bool {
        self.adj_lo > 0.0 || self.adj_hi < 0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FigureKind {
    Group,
    Contrast,
}

/// One line of a study's result.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    pub kind: FigureKind,
    /// Group name, or `a - b`.
    pub grp: String,
    pub horizon: u32,
    pub counts: Counts,
    /// Median matched excess (for a contrast: the difference of the medians).
    pub median_m: Option<f64>,
    pub m_range: Option<Range>,
    pub share_beat: Option<f64>,
    pub share_range: Option<Range>,
    pub median_x: Option<f64>,
    pub median_r: Option<f64>,
    pub median_sector_m: Option<f64>,
    pub sector_n: u64,
    /// Of the cases that ended: median 63-day return, where it exists.
    pub ended_median_r63: Option<f64>,
    pub ended_r63_n: u64,
}

/// SplitMix64: small, seeded, the same everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (n < 2^32).
    fn below(&mut self, n: usize) -> usize {
        (((self.next() >> 32) * n as u64) >> 32) as usize
    }
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Percentile by nearest rank on sorted draws.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    let i = (q * (sorted.len() - 1) as f64).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn range_of(mut draws: Vec<f64>, k: usize) -> Option<Range> {
    draws.retain(|v| v.is_finite());
    if draws.len() < 100 {
        return None;
    }
    draws.sort_unstable_by(f64::total_cmp);
    let a = 0.05;
    let adj = a / k.max(1) as f64;
    Some(Range {
        lo: quantile(&draws, a / 2.0),
        hi: quantile(&draws, 1.0 - a / 2.0),
        adj_lo: quantile(&draws, adj / 2.0),
        adj_hi: quantile(&draws, 1.0 - adj / 2.0),
    })
}

/// Every figure of a study (method@1): per group at 252 and 63 days, then
/// the contrasts at 252 days. Groups found in the cases but not declared are
/// reported after the declared ones, never dropped.
pub fn compute_figures(
    groups: &[&str],
    contrasts: &[(&str, &str)],
    cases: &[CaseInput],
    yard: &Yardstick,
    draws: usize,
    seed: u64,
    k: usize,
) -> Vec<Figure> {
    let mut names: Vec<String> = groups.iter().map(|g| g.to_string()).collect();
    for c in cases {
        if !names.contains(&c.group) {
            names.push(c.group.clone());
        }
    }
    let index: HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, g)| (g.as_str(), i))
        .collect();
    let mut out = Vec::new();
    for horizon in [252u32, 63] {
        let g_n = names.len();
        let mut counts = vec![Counts::default(); g_n];
        let mut ms: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut xs: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut rs: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut sectors: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut ended63: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        // month -> per group m values
        let mut by_month: BTreeMap<String, Vec<Vec<f64>>> = BTreeMap::new();
        for c in cases {
            let g = index[c.group.as_str()];
            let n = &mut counts[g];
            n.population += 1;
            match c.status(horizon) {
                CaseStatus::NoSeries => n.no_series += 1,
                CaseStatus::NoEntry => n.no_entry += 1,
                CaseStatus::TooRecent => n.too_recent += 1,
                CaseStatus::Ended => {
                    n.ended += 1;
                    if let Some(r) = c.r63.filter(|v| v.is_finite()) {
                        ended63[g].push(r);
                    }
                }
                CaseStatus::Measured => {
                    n.measured += 1;
                    let month = c.month.as_deref().unwrap_or("");
                    if let Some(r) = c.r(horizon) {
                        rs[g].push(r);
                    }
                    let Some(x) = c.x(horizon).filter(|v| v.is_finite()) else {
                        n.no_cell += 1;
                        continue;
                    };
                    xs[g].push(x);
                    if let Some(s) = yard.sector(month, c.sic.as_deref(), horizon) {
                        sectors[g].push(x - s);
                    }
                    match yard.matched(month, c.band.as_deref(), horizon) {
                        Some(cell) => {
                            let m = x - cell;
                            ms[g].push(m);
                            by_month
                                .entry(month.to_string())
                                .or_insert_with(|| vec![Vec::new(); g_n])[g]
                                .push(m);
                        }
                        None => n.no_cell += 1,
                    }
                }
            }
        }
        // Bootstrap by entry month.
        let months: Vec<&Vec<Vec<f64>>> = by_month.values().collect();
        let enough: Vec<bool> = ms.iter().map(|v| v.len() >= MIN_FOR_RANGES).collect();
        let mut med_draws: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut share_draws: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut contrast_draws: Vec<Vec<f64>> = vec![Vec::new(); contrasts.len()];
        if !months.is_empty() {
            let mut rng = Rng(seed ^ u64::from(horizon));
            let mut picks = vec![0usize; months.len()];
            let mut buf: Vec<f64> = Vec::new();
            let mut this_draw = vec![f64::NAN; g_n];
            for _ in 0..draws {
                for p in picks.iter_mut() {
                    *p = rng.below(months.len());
                }
                for g in 0..g_n {
                    this_draw[g] = f64::NAN;
                    if !enough[g] {
                        continue;
                    }
                    buf.clear();
                    for &p in &picks {
                        buf.extend_from_slice(&months[p][g]);
                    }
                    if let Some(s) = share_above_zero(&buf) {
                        share_draws[g].push(s);
                    }
                    if let Some(m) = median(&mut buf) {
                        med_draws[g].push(m);
                        this_draw[g] = m;
                    }
                }
                if horizon == 252 {
                    for (i, (a, b)) in contrasts.iter().enumerate() {
                        let (ia, ib) = (index[a], index[b]);
                        contrast_draws[i].push(this_draw[ia] - this_draw[ib]);
                    }
                }
            }
        }
        let mut medians: Vec<Option<f64>> = Vec::with_capacity(g_n);
        for g in 0..g_n {
            let m = median(&mut ms[g]);
            medians.push(m);
            out.push(Figure {
                kind: FigureKind::Group,
                grp: names[g].clone(),
                horizon,
                counts: counts[g],
                median_m: m,
                m_range: if enough[g] {
                    range_of(std::mem::take(&mut med_draws[g]), k)
                } else {
                    None
                },
                share_beat: share_above_zero(&ms[g]),
                share_range: if enough[g] {
                    range_of(std::mem::take(&mut share_draws[g]), k)
                } else {
                    None
                },
                median_x: median(&mut xs[g]),
                median_r: median(&mut rs[g]),
                median_sector_m: median(&mut sectors[g]),
                sector_n: sectors[g].len() as u64,
                ended_median_r63: median(&mut ended63[g]),
                ended_r63_n: ended63[g].len() as u64,
            });
        }
        if horizon == 252 {
            for (i, (a, b)) in contrasts.iter().enumerate() {
                let (ia, ib) = (index[a], index[b]);
                let both = enough[ia] && enough[ib];
                let mut c = counts[ia];
                let cb = counts[ib];
                c.population += cb.population;
                c.no_series += cb.no_series;
                c.no_entry += cb.no_entry;
                c.too_recent += cb.too_recent;
                c.ended += cb.ended;
                c.measured += cb.measured;
                c.no_cell += cb.no_cell;
                out.push(Figure {
                    kind: FigureKind::Contrast,
                    grp: format!("{a} - {b}"),
                    horizon,
                    counts: c,
                    median_m: medians[ia].zip(medians[ib]).map(|(x, y)| x - y),
                    m_range: if both {
                        range_of(std::mem::take(&mut contrast_draws[i]), k)
                    } else {
                        None
                    },
                    share_beat: None,
                    share_range: None,
                    median_x: None,
                    median_r: None,
                    median_sector_m: None,
                    sector_n: 0,
                    ended_median_r63: None,
                    ended_r63_n: 0,
                });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Database part.

/// One case of a run, as stored and written to `cases.csv` (no prices).
#[derive(Debug, Clone)]
pub struct CaseRecord {
    pub grp: String,
    pub kind: String,
    pub reference: String,
    pub issuer_cik: Option<i64>,
    pub known_on: String,
    pub entry_day: Option<String>,
    /// At 252 days.
    pub status: CaseStatus,
    pub size_band: Option<String>,
    pub receipt: Option<String>,
}

/// The result of `run_study`.
#[derive(Debug)]
pub struct StudyRun {
    pub run_id: i64,
    pub study_id: String,
    pub method: String,
    pub spec_sha256: String,
    pub ledger_date: Option<String>,
    pub price_end: String,
    pub draws: usize,
    pub seed: u64,
    pub comparisons: usize,
    pub seconds: f64,
    pub figures: Vec<Figure>,
    pub cases: Vec<CaseRecord>,
}

const SIZE_BAND: &str = "CASE WHEN sh.shares IS NULL THEN 'unknown'
            WHEN sh.shares * en.close < 3e8 THEN 'micro'
            WHEN sh.shares * en.close < 2e9 THEN 'small'
            WHEN sh.shares * en.close < 1e10 THEN 'mid'
            ELSE 'large' END";

/// Latest shares-outstanding count dated 30 days to 15 months before
/// `known_on` (method@1: known before the case was).
fn shares_lateral(cik: &str, known_on: &str) -> String {
    format!(
        "LEFT JOIN LATERAL (
    SELECT s.shares FROM issuer_shares s
    WHERE s.issuer_cik = {cik} AND s.as_of <= {known_on} - 30
      AND s.as_of >= {known_on} - INTERVAL '15 months'
    ORDER BY s.as_of DESC, s.period DESC LIMIT 1
) sh ON true"
    )
}

fn baseline_rows(client: &mut Client) -> Result<Vec<BaselineRow>, StoreError> {
    let sql = format!(
        "SELECT to_char(o.entry_day, 'YYYY-MM'), {SIZE_BAND}, sic.sic, o.x252, o.x63
FROM outcome o
JOIN issuer_price_series ips ON ips.issuer_cik = o.issuer_cik AND ips.status = 'ok'
JOIN price_daily en ON en.symbol = ips.symbol AND en.day = o.entry_day
{}
LEFT JOIN issuer_sic sic ON sic.cik = o.issuer_cik
WHERE o.family = 'baseline.any_month'",
        shares_lateral("o.issuer_cik", "o.known_on")
    );
    Ok(client
        .query(&sql, &[])?
        .iter()
        .map(|r| BaselineRow {
            month: r.get(0),
            band: r.get(1),
            sic: r.get(2),
            x252: r.get(3),
            x63: r.get(4),
        })
        .collect())
}

struct LoadedCase {
    input: CaseInput,
    record: CaseRecord,
}

fn study_cases(
    client: &mut Client,
    def: &StudyDef,
    price_end: &str,
) -> Result<Vec<LoadedCase>, StoreError> {
    let sql = format!(
        "WITH pop AS ({pop})
SELECT p.kind, p.ref, p.grp, p.issuer_cik, p.known_on::text, p.receipt,
       ips.issuer_cik IS NOT NULL AS has_series,
       o.entry_day::text, coalesce(o.entry_day <= $1::text::date - 365, false),
       coalesce(o.entry_day <= $1::text::date - 92, false),
       o.r252, o.x252, o.r63, o.x63, to_char(o.entry_day, 'YYYY-MM'),
       CASE WHEN o.entry_day IS NULL OR en.close IS NULL THEN NULL ELSE {SIZE_BAND} END,
       sic.sic
FROM pop p
LEFT JOIN issuer_price_series ips ON ips.issuer_cik = p.issuer_cik AND ips.status = 'ok'
LEFT JOIN outcome o ON o.kind = p.kind AND o.ref = p.ref
LEFT JOIN price_daily en ON en.symbol = ips.symbol AND en.day = o.entry_day
{shares}
LEFT JOIN issuer_sic sic ON sic.cik = p.issuer_cik
ORDER BY p.kind, p.ref",
        pop = def.population.replace("$1", "$1::text::date"),
        shares = shares_lateral("p.issuer_cik", "p.known_on"),
    );
    let rows = client.query(&sql, &[&price_end])?;
    Ok(rows
        .iter()
        .map(|r| {
            let entry_day: Option<String> = r.get(7);
            let input = CaseInput {
                group: r.get(2),
                has_series: r.get(6),
                entry: entry_day.is_some(),
                old252: r.get(8),
                old63: r.get(9),
                r252: r.get(10),
                x252: r.get(11),
                r63: r.get(12),
                x63: r.get(13),
                month: r.get(14),
                band: r.get(15),
                sic: r.get(16),
            };
            let record = CaseRecord {
                grp: input.group.clone(),
                kind: r.get(0),
                reference: r.get(1),
                issuer_cik: r.get(3),
                known_on: r.get(4),
                entry_day,
                status: input.status(252),
                size_band: input.band.clone(),
                receipt: r.get(5),
            };
            LoadedCase { input, record }
        })
        .collect())
}

/// Runs one study on the loaded ledger and prices, stores the run (figures
/// for every run; cases for the latest run of the study only) and returns it.
pub fn run_study(client: &mut Client, def: &StudyDef) -> Result<StudyRun, StoreError> {
    run_study_with(client, def, DRAWS)
}

/// [`run_study`] with another number of draws (tests).
pub fn run_study_with(
    client: &mut Client,
    def: &StudyDef,
    draws: usize,
) -> Result<StudyRun, StoreError> {
    check_schema(client)?;
    let started = std::time::Instant::now();
    let price_end: Option<String> = client
        .query_one(
            "SELECT max(day)::text FROM price_daily WHERE symbol = $1",
            &[&BENCHMARK],
        )?
        .get(0);
    let Some(price_end) = price_end else {
        return Err(StoreError::Io(std::io::Error::other(
            "no prices imported (oe prices-import, then oe outcomes-build)",
        )));
    };
    let ledger_date: Option<String> = client
        .query_one(
            "SELECT max((accepted_at AT TIME ZONE 'America/New_York')::date)::text FROM filing",
            &[],
        )?
        .get(0);
    let yard = Yardstick::from_rows(&baseline_rows(client)?);
    let loaded = study_cases(client, def, &price_end)?;
    let inputs: Vec<CaseInput> = loaded.iter().map(|c| c.input.clone()).collect();
    let k = def.comparisons();
    let seed = def.seed();
    let figures = compute_figures(def.groups, def.contrasts, &inputs, &yard, draws, seed, k);
    let cases: Vec<CaseRecord> = loaded.into_iter().map(|c| c.record).collect();
    let seconds = started.elapsed().as_secs_f64();

    let mut tx = client.transaction()?;
    let run_id: i64 = tx
        .query_one(
            "INSERT INTO study_run (study_id, method, spec_sha256, ledger_date, price_end, draws, seed,
                                    comparisons, seconds)
             VALUES ($1, $2, $3, $4::text::date, $5::text::date, $6, $7, $8, $9) RETURNING run_id",
            &[
                &def.id(),
                &def.method,
                &def.spec_sha256(),
                &ledger_date,
                &price_end,
                &(draws as i32),
                &(seed as i64),
                &(k as i32),
                &seconds,
            ],
        )?
        .get(0);
    for f in &figures {
        let kind = match f.kind {
            FigureKind::Group => "group",
            FigureKind::Contrast => "contrast",
        };
        let c = f.counts;
        let lo = |r: Option<Range>| r.map(|r| r.lo);
        let hi = |r: Option<Range>| r.map(|r| r.hi);
        let alo = |r: Option<Range>| r.map(|r| r.adj_lo);
        let ahi = |r: Option<Range>| r.map(|r| r.adj_hi);
        tx.execute(
            "INSERT INTO study_figure (run_id, kind, grp, horizon, population, no_series, no_entry,
                 too_recent, ended, measured, no_cell, median_m, m_lo, m_hi, m_adj_lo, m_adj_hi,
                 share_beat, share_lo, share_hi, share_adj_lo, share_adj_hi, median_x, median_r,
                 median_sector_m, sector_n, ended_median_r63, ended_r63_n)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,
                     $23,$24,$25,$26,$27)",
            &[
                &run_id,
                &kind,
                &f.grp,
                &(f.horizon as i32),
                &(c.population as i64),
                &(c.no_series as i64),
                &(c.no_entry as i64),
                &(c.too_recent as i64),
                &(c.ended as i64),
                &(c.measured as i64),
                &(c.no_cell as i64),
                &f.median_m,
                &lo(f.m_range),
                &hi(f.m_range),
                &alo(f.m_range),
                &ahi(f.m_range),
                &f.share_beat,
                &lo(f.share_range),
                &hi(f.share_range),
                &alo(f.share_range),
                &ahi(f.share_range),
                &f.median_x,
                &f.median_r,
                &f.median_sector_m,
                &(f.sector_n as i64),
                &f.ended_median_r63,
                &(f.ended_r63_n as i64),
            ],
        )?;
    }
    tx.execute(
        "DELETE FROM study_case WHERE run_id IN (SELECT run_id FROM study_run WHERE study_id = $1)",
        &[&def.id()],
    )?;
    {
        use std::io::Write as _;
        let mut w = tx.copy_in(
            "COPY study_case (run_id, grp, kind, ref, issuer_cik, known_on, entry_day, status,
                              size_band, receipt) FROM STDIN",
        )?;
        let opt = |v: &Option<String>| v.as_deref().map_or("\\N".to_string(), copy_field);
        let mut line = String::new();
        for c in &cases {
            line.clear();
            let _ = writeln!(
                line,
                "{run_id}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                copy_field(&c.grp),
                copy_field(&c.kind),
                copy_field(&c.reference),
                c.issuer_cik.map_or("\\N".to_string(), |v| v.to_string()),
                copy_field(&c.known_on),
                opt(&c.entry_day),
                c.status.as_str(),
                opt(&c.size_band),
                opt(&c.receipt),
            );
            w.write_all(line.as_bytes())?;
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(StudyRun {
        run_id,
        study_id: def.id(),
        method: def.method.to_string(),
        spec_sha256: def.spec_sha256(),
        ledger_date,
        price_end,
        draws,
        seed,
        comparisons: k,
        seconds,
        figures,
        cases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(group: &str, month: &str, x: f64) -> CaseInput {
        CaseInput {
            group: group.into(),
            has_series: true,
            entry: true,
            old252: true,
            old63: true,
            month: Some(month.into()),
            band: Some("small".into()),
            sic: Some("3570".into()),
            r252: Some(x + 0.05),
            x252: Some(x),
            r63: Some(x / 4.0),
            x63: Some(x / 4.0),
        }
    }

    fn flat_yardstick(months: &[&str]) -> Yardstick {
        let rows: Vec<BaselineRow> = months
            .iter()
            .map(|m| BaselineRow {
                month: m.to_string(),
                band: "small".into(),
                sic: Some("3570".into()),
                x252: Some(0.0),
                x63: Some(0.0),
            })
            .collect();
        Yardstick::from_rows(&rows)
    }

    #[test]
    fn every_spec_names_its_study_and_method() {
        assert!(METHOD_SPEC.contains(&format!("`{METHOD}`")));
        for d in STUDIES {
            let first = d.spec.lines().next().unwrap_or("");
            assert_eq!(first, format!("# Study `{}`", d.id()), "{}", d.name);
            assert!(
                d.spec.contains(&format!("**Method:** `{}`", d.method)),
                "{}",
                d.name
            );
            assert!(
                d.spec.contains(&format!(
                    "k = {} groups + {} contrast",
                    d.groups.len(),
                    d.contrasts.len()
                )),
                "{}: the spec states k",
                d.name
            );
            for (a, b) in d.contrasts {
                assert!(d.groups.contains(a) && d.groups.contains(b));
            }
            for g in d.groups {
                assert!(
                    d.spec.contains(&format!("`{g}`")),
                    "{}: group {g} in the spec",
                    d.name
                );
            }
            assert!(find_study(d.name).is_some() && find_study(&d.id()).is_some());
        }
        assert!(find_study("insider.buy_by_role@9").is_none());
    }

    #[test]
    fn spec_hash_ignores_line_endings() {
        let d = &STUDIES[0];
        let crlf = d.spec.replace('\n', "\r\n");
        assert_eq!(
            oe_core::sha256_hex(crlf.replace('\r', "").as_bytes()),
            d.spec_sha256()
        );
    }

    #[test]
    fn statuses_are_counted_in_method_order() {
        let mut c = case("a", "2020-01", 0.1);
        assert_eq!(c.status(252), CaseStatus::Measured);
        c.r252 = None;
        assert_eq!(c.status(252), CaseStatus::Ended);
        assert_eq!(c.status(63), CaseStatus::Measured);
        c.old252 = false;
        assert_eq!(c.status(252), CaseStatus::TooRecent);
        c.entry = false;
        assert_eq!(c.status(252), CaseStatus::NoEntry);
        c.has_series = false;
        assert_eq!(c.status(252), CaseStatus::NoSeries);
    }

    #[test]
    fn matched_cell_falls_back_to_the_month_when_size_is_unknown() {
        let rows = vec![
            BaselineRow {
                month: "2020-01".into(),
                band: "small".into(),
                sic: Some("3570".into()),
                x252: Some(0.10),
                x63: None,
            },
            BaselineRow {
                month: "2020-01".into(),
                band: "large".into(),
                sic: Some("6022".into()),
                x252: Some(-0.10),
                x63: None,
            },
            BaselineRow {
                month: "2020-01".into(),
                band: "unknown".into(),
                sic: None,
                x252: Some(0.30),
                x63: None,
            },
        ];
        let y = Yardstick::from_rows(&rows);
        assert_eq!(y.matched("2020-01", Some("small"), 252), Some(0.10));
        assert_eq!(y.matched("2020-01", Some("large"), 252), Some(-0.10));
        // Unknown band: the month over every row (median of 0.10, -0.10, 0.30).
        assert_eq!(y.matched("2020-01", Some("unknown"), 252), Some(0.10));
        assert_eq!(
            y.matched("2020-01", Some("mid"), 252),
            Some(0.10),
            "empty cell -> month"
        );
        assert_eq!(y.matched("2020-02", Some("small"), 252), None);
        assert_eq!(y.sector("2020-01", Some("6022"), 252), Some(-0.10));
        assert_eq!(y.sector("2020-01", None, 252), None);
        assert_eq!(y.matched("2020-01", Some("small"), 63), None);
    }

    #[test]
    fn figures_are_deterministic_and_ranges_bracket_the_median() {
        let months: Vec<String> = (1..=60)
            .map(|i| format!("{}-{:02}", 2015 + (i - 1) / 12, (i - 1) % 12 + 1))
            .collect();
        let mrefs: Vec<&str> = months.iter().map(|s| s.as_str()).collect();
        let y = flat_yardstick(&mrefs);
        let mut cases = Vec::new();
        for (i, m) in months.iter().enumerate() {
            for j in 0..5 {
                let noise = ((i * 7 + j * 13) % 11) as f64 / 100.0 - 0.05;
                cases.push(case("good", m, 0.10 + noise));
                cases.push(case("plain", m, noise));
            }
        }
        // A few cases that ended, one too recent, one without a series.
        let mut e = case("good", "2015-01", 0.0);
        e.r252 = None;
        e.x252 = None;
        cases.push(e);
        let mut t = case("plain", "2019-12", 0.0);
        t.old252 = false;
        cases.push(t);
        let mut n = case("plain", "2019-12", 0.0);
        n.has_series = false;
        cases.push(n);

        let groups = ["good", "plain", "empty"];
        let contrasts = [("good", "plain")];
        let a = compute_figures(&groups, &contrasts, &cases, &y, 500, 42, 4);
        let b = compute_figures(&groups, &contrasts, &cases, &y, 500, 42, 4);
        assert_eq!(a, b, "same input and seed, same figures");

        let good = a
            .iter()
            .find(|f| f.grp == "good" && f.horizon == 252)
            .unwrap();
        assert_eq!(good.counts.population, 301);
        assert_eq!(good.counts.ended, 1);
        assert_eq!(good.counts.measured, 300);
        assert_eq!(good.ended_r63_n, 1);
        let m = good.median_m.unwrap();
        let r = good.m_range.unwrap();
        assert!(r.adj_lo <= r.lo && r.lo <= m && m <= r.hi && r.hi <= r.adj_hi);
        assert!(r.adjusted_excludes_zero(), "{r:?}");
        assert!((good.share_beat.unwrap() - 1.0).abs() < 1e-9);

        let plain = a
            .iter()
            .find(|f| f.grp == "plain" && f.horizon == 252)
            .unwrap();
        assert_eq!((plain.counts.too_recent, plain.counts.no_series), (1, 1));
        assert!(!plain.m_range.unwrap().adjusted_excludes_zero());

        let empty = a
            .iter()
            .find(|f| f.grp == "empty" && f.horizon == 252)
            .unwrap();
        assert_eq!(empty.counts.population, 0);
        assert!(empty.median_m.is_none() && empty.m_range.is_none());

        let c = a.iter().find(|f| f.kind == FigureKind::Contrast).unwrap();
        assert_eq!(c.grp, "good - plain");
        assert!((c.median_m.unwrap() - 0.10).abs() < 0.02);
        assert!(c.m_range.unwrap().adjusted_excludes_zero());
        assert_eq!(
            a.iter().filter(|f| f.kind == FigureKind::Contrast).count(),
            1,
            "contrasts at 252 only"
        );

        // Another seed moves the ranges a little, not the medians.
        let other = compute_figures(&groups, &contrasts, &cases, &y, 500, 7, 4);
        let g2 = other
            .iter()
            .find(|f| f.grp == "good" && f.horizon == 252)
            .unwrap();
        assert_eq!(g2.median_m, good.median_m);
    }

    #[test]
    fn small_groups_get_no_ranges_and_undeclared_groups_are_kept() {
        let y = flat_yardstick(&["2020-01"]);
        let cases: Vec<CaseInput> = (0..10)
            .map(|i| case(if i < 5 { "a" } else { "surprise" }, "2020-01", 0.1))
            .collect();
        let f = compute_figures(&["a"], &[], &cases, &y, 200, 1, 1);
        let a = f.iter().find(|x| x.grp == "a" && x.horizon == 252).unwrap();
        assert!(a.median_m.is_some() && a.m_range.is_none() && a.share_range.is_none());
        assert!(
            f.iter().any(|x| x.grp == "surprise"),
            "an undeclared group is reported"
        );
    }
}
