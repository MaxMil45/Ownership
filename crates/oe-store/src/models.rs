//! Pre-registered research models (ADR 0016 / `model_method@1` and `@2`): point-in-time
//! feature extraction, walk-forward + single-look lockbox execution, persistence
//! into `model_run` / `model_score`, and local-only read queries.

use crate::db::{check_schema, StoreError};
use crate::model_distress::{
    extract_distress_dataset, DISTRESS_BASE_CONSTRAINTS, DISTRESS_BASE_NAMES,
    DISTRESS_FULL_CONSTRAINTS, DISTRESS_FULL_NAMES,
};
use crate::model_notice::{
    extract_notice_dataset, NOTICE_BASE_CONSTRAINTS, NOTICE_BASE_NAMES, NOTICE_FULL_CONSTRAINTS,
    NOTICE_FULL_NAMES,
};
use crate::study::load_yardstick;
use oe_model::{
    add_days_ymd, evaluate_model, live_scorecard_no_edge, log_loss, CalibrationKind, Calibrator,
    EvalConfig, EvaluationReport, LiveQuarter, LockboxGate, Sample, SignConstraint, SkillSummary,
};
use postgres::Client;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::TAU;

pub const MODEL_METHOD: &str = "model_method@1";
pub const MODEL_METHOD_SPEC: &str = include_str!("../../../models/method.v1.md");
/// `model_method@1` with isotonic calibration (`models/method.v2.md`).
pub const MODEL_METHOD_V2: &str = "model_method@2";
pub const MODEL_METHOD_V2_SPEC: &str = include_str!("../../../models/method.v2.md");
/// Frozen tree ensemble with Purged Blocked K-Fold Ensemble calibration (`models/method.v3.md`).
pub const MODEL_METHOD_V3: &str = "model_method@3";
pub const MODEL_METHOD_V3_SPEC: &str = include_str!("../../../models/method.v3.md");
pub const MODEL_METHOD_V4: &str = "model_method@4";
pub const MODEL_METHOD_V4_SPEC: &str = include_str!("../../../models/method.v4.md");

/// The text of a model method by its id.
pub fn model_method_spec(method: &str) -> Option<&'static str> {
    match method {
        MODEL_METHOD => Some(MODEL_METHOD_SPEC),
        MODEL_METHOD_V2 => Some(MODEL_METHOD_V2_SPEC),
        MODEL_METHOD_V3 => Some(MODEL_METHOD_V3_SPEC),
        MODEL_METHOD_V4 => Some(MODEL_METHOD_V4_SPEC),
        _ => None,
    }
}

const NEXT_BUYER_V1_SPEC: &str = include_str!("../../../models/specs/insider.next_buyer.v1.md");
const BEAT_YARDSTICK_V1_SPEC: &str =
    include_str!("../../../models/specs/insider.beat_yardstick.v1.md");
const SALE_FOLLOWS_NOTICE_V1_SPEC: &str =
    include_str!("../../../models/specs/insider.sale_follows_notice.v1.md");
const BANKRUPTCY_V1_SPEC: &str = include_str!("../../../models/specs/company.bankruptcy.v1.md");
const SALE_FOLLOWS_NOTICE_V2_SPEC: &str =
    include_str!("../../../models/specs/insider.sale_follows_notice.v2.md");

/// Which dataset a model reads. Track 1 models read filings only; Track 2 reads the user's prices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelSource {
    /// Open-market insider buys and sales (`insider.next_buyer`).
    InsiderBuys,
    /// Form 144 notices and the Form 4 sales that follow (`insider.sale_follows_notice`).
    Form144Notices,
    /// Company quarter ends with financials and ownership filings, labelled by a later
    /// 8-K Item 1.03 (`company.bankruptcy`).
    CompanyQuarters,
    /// Insider buys joined to price outcomes (`insider.beat_yardstick`).
    PriceOutcomes,
}

/// What a run counted besides its cases.
#[derive(Debug, Clone, Default)]
pub struct RunDiagnostics {
    /// Cases with a Form 15/25 inside the label window (kept as `y = 0`). The window is
    /// the model's `horizon_days` (30 for the insider models, despite the name).
    pub deregistered_30d: usize,
    /// Descriptive 90-day label: (cases whose window ended, positives).
    pub secondary_90d: Option<(usize, usize)>,
    /// Other named counts a model reports (exclusions, missing inputs, cases per year).
    pub counts: Vec<(String, usize)>,
}

/// One pre-registered research model definition.
#[derive(Debug, Clone, Copy)]
pub struct ModelDef {
    pub name: &'static str,
    pub version: i32,
    pub track: i16,
    pub source: ModelSource,
    pub method: &'static str,
    pub spec: &'static str,
    pub horizon_days: i32,
    pub embargo_days: i32,
    pub walkforward_years: &'static [i32],
    pub lockbox_start: &'static str,
    pub lockbox_end: &'static str,
    pub k_comparisons: usize,
    pub pass_min_skill: f64,
    pub kill_below_skill: f64,
    pub min_positive_folds: usize,
    pub max_ece: f64,
    pub survivors_only: bool,
    /// The spec's condition for opening the lockbox, if it names one.
    pub lockbox_gate: Option<LockboxGate>,
}

impl ModelDef {
    pub fn id(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }

    pub fn spec_sha256(&self) -> String {
        oe_core::sha256_hex(self.spec.replace('\r', "").as_bytes())
    }

    pub fn eval_config(&self) -> EvalConfig {
        EvalConfig {
            model_id: self.id(),
            horizon_days: self.horizon_days,
            embargo_days: self.embargo_days,
            walkforward_years: self.walkforward_years.to_vec(),
            lockbox_start: self.lockbox_start.to_string(),
            lockbox_end: self.lockbox_end.to_string(),
            k_comparisons: self.k_comparisons,
            pass_min_skill: self.pass_min_skill,
            kill_below_skill: self.kill_below_skill,
            min_positive_folds: self.min_positive_folds,
            max_ece: self.max_ece,
            survivors_only: self.survivors_only,
            bootstrap_draws: 1000,
            calibration: if self.method == MODEL_METHOD_V2 {
                CalibrationKind::Isotonic
            } else {
                CalibrationKind::Platt
            },
            lockbox_gate: self.lockbox_gate,
        }
    }
}

pub const MODELS: &[ModelDef] = &[
    ModelDef {
        name: "insider.next_buyer",
        version: 1,
        track: 1,
        source: ModelSource::InsiderBuys,
        method: MODEL_METHOD,
        spec: NEXT_BUYER_V1_SPEC,
        horizon_days: 30,
        embargo_days: 30,
        walkforward_years: &[2019, 2020, 2021, 2022, 2023, 2024],
        lockbox_start: "2025-01-01",
        lockbox_end: "2026-10-31",
        k_comparisons: 1,
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        min_positive_folds: 5,
        max_ece: 0.02,
        survivors_only: false,
        lockbox_gate: None,
    },
    ModelDef {
        name: "insider.beat_yardstick",
        version: 1,
        track: 2,
        source: ModelSource::PriceOutcomes,
        method: MODEL_METHOD,
        spec: BEAT_YARDSTICK_V1_SPEC,
        horizon_days: 365,
        embargo_days: 30,
        walkforward_years: &[2019, 2020, 2021, 2022, 2023],
        lockbox_start: "2024-01-01",
        lockbox_end: "2025-11-21",
        k_comparisons: 2,
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        min_positive_folds: 4,
        max_ece: 0.02,
        // On Stooq prices, Track 2 is permanently survivors_only.
        survivors_only: true,
        lockbox_gate: None,
    },
    ModelDef {
        name: "insider.sale_follows_notice",
        version: 1,
        track: 1,
        source: ModelSource::Form144Notices,
        method: MODEL_METHOD,
        spec: SALE_FOLLOWS_NOTICE_V1_SPEC,
        horizon_days: 30,
        embargo_days: 30,
        walkforward_years: &[2024, 2025],
        lockbox_start: "2026-01-01",
        lockbox_end: "2026-10-31",
        k_comparisons: 1,
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        min_positive_folds: 2,
        max_ece: 0.02,
        survivors_only: false,
        lockbox_gate: None,
    },
    ModelDef {
        name: "insider.sale_follows_notice",
        version: 2,
        track: 1,
        source: ModelSource::Form144Notices,
        method: MODEL_METHOD_V2,
        spec: SALE_FOLLOWS_NOTICE_V2_SPEC,
        horizon_days: 30,
        embargo_days: 30,
        walkforward_years: &[2024, 2025],
        lockbox_start: "2026-01-01",
        lockbox_end: "2026-10-31",
        k_comparisons: 1,
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        min_positive_folds: 2,
        max_ece: 0.02,
        survivors_only: false,
        // Spec "When the lockbox is opened": positive in both years, pooled ECE <= 0.02.
        lockbox_gate: Some(LockboxGate {
            min_positive_folds: 2,
            max_pooled_ece: 0.02,
        }),
    },
    ModelDef {
        name: "company.bankruptcy",
        version: 1,
        track: 1,
        source: ModelSource::CompanyQuarters,
        method: MODEL_METHOD_V2,
        spec: BANKRUPTCY_V1_SPEC,
        horizon_days: 365,
        embargo_days: 30,
        walkforward_years: &[2019, 2020, 2021, 2022, 2023],
        lockbox_start: "2024-01-01",
        lockbox_end: "2025-09-30",
        k_comparisons: 1,
        pass_min_skill: 0.02,
        kill_below_skill: 0.01,
        min_positive_folds: 4,
        max_ece: 0.02,
        survivors_only: false,
        // Spec "When the lockbox is opened": only on the maintainer's word, and then only if
        // positive in at least 4 of 5 years with pooled walk-forward ECE <= 0.02.
        lockbox_gate: Some(LockboxGate {
            min_positive_folds: 4,
            max_pooled_ece: 0.02,
        }),
    },
];

/// Look up a pre-registered model by name (`insider.next_buyer`) or full id
/// (`insider.next_buyer@1`).
pub fn find_model(key: &str) -> Option<&'static ModelDef> {
    MODELS.iter().find(|m| m.id() == key).or_else(|| {
        MODELS
            .iter()
            .filter(|m| m.name == key)
            .max_by_key(|m| m.version)
    })
}

pub const TRACK1_BASE_NAMES: &[&str] = &[
    "prior_90d_other_buyers",
    "same_day_other_buyers",
    "prior_365d_other_buyers",
    "size_band_ord",
    "month_sin",
    "month_cos",
];

pub const TRACK1_BASE_CONSTRAINTS: &[SignConstraint] = &[
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
];

pub const TRACK1_FULL_NAMES: &[&str] = &[
    "prior_90d_other_buyers",
    "same_day_other_buyers",
    "prior_365d_other_buyers",
    "size_band_ord",
    "month_sin",
    "month_cos",
    "is_ceo_or_cfo",
    "is_director",
    "is_ten_pct",
    "log1p_dollar_value",
    "bounded_stake_change",
    "filing_delay_days",
    "routine_opportunistic",
    "routine_regular",
    "is_10b5_1",
    "net_insider_flow_180d",
];

pub const TRACK1_FULL_CONSTRAINTS: &[SignConstraint] = &[
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::NonNegative,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::NonNegative,
    SignConstraint::NonNegative,
    SignConstraint::NonPositive,
    SignConstraint::NonNegative,
    SignConstraint::NonPositive,
    SignConstraint::NonPositive,
    SignConstraint::NonNegative,
];

pub const TRACK2_BASE_NAMES: &[&str] = &[
    "log_mhat_size",
    "ret_21d",
    "ret_63d",
    "ret_252d",
    "vol_60d",
    "missing_day_share_60d",
    "month_sin",
    "month_cos",
];

pub const TRACK2_BASE_CONSTRAINTS: &[SignConstraint] = &[
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
];

pub const TRACK2_FULL_NAMES: &[&str] = &[
    "log_mhat_size",
    "ret_21d",
    "ret_63d",
    "ret_252d",
    "vol_60d",
    "missing_day_share_60d",
    "month_sin",
    "month_cos",
    "prior_90d_other_buyers",
    "same_day_other_buyers",
    "is_ceo_or_cfo",
    "log1p_dollar_value",
    "bounded_stake_change",
    "filing_delay_days",
    "routine_opportunistic",
    "is_10b5_1",
    "net_insider_flow_180d",
];

pub const TRACK2_FULL_CONSTRAINTS: &[SignConstraint] = &[
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::Any,
    SignConstraint::NonNegative,
    SignConstraint::Any,
    SignConstraint::NonNegative,
    SignConstraint::NonNegative,
    SignConstraint::NonNegative,
    SignConstraint::NonPositive,
    SignConstraint::NonNegative,
    SignConstraint::NonPositive,
    SignConstraint::NonNegative,
];

/// Raw as-first-reported Form 4 open-market transaction row (buy or sale) used
/// to construct Track 1 features strictly point-in-time.
#[derive(Debug, Clone)]
pub struct RawInsiderEvent {
    pub issuer_cik: i64,
    pub owner_cik: i64,
    pub transaction_date: String,
    pub known_on: String,
    pub is_buy: bool,
    pub value_usd: f64,
    pub shares: f64,
    pub shares_after: f64,
    pub is_ceo_or_cfo: bool,
    pub is_director: bool,
    pub is_ten_pct: bool,
    pub is_10b5_1: bool,
    /// Point-in-time size band ordinal (0=unknown, 1=micro, 2=small, 3=mid, 4=large).
    pub size_band_ord: f64,
}

/// Point-in-time link from `owner_cik` to canonical `investor_id`.
#[derive(Debug, Clone)]
pub struct TimedInvestorLink {
    pub owner_cik: i64,
    pub investor_id: String,
    /// Empty string or `1900-01-01` for Tier A `same_cik` links; otherwise
    /// `YYYY-MM-DD` when the Tier B/R link became knowable.
    pub known_on: String,
}

/// Extracted Track 1 dataset + unconditional deregistration diagnostics.
#[derive(Debug, Clone)]
pub struct Track1Dataset {
    pub samples: Vec<Sample>,
    /// Number of cases where the issuer filed Form 15/25/25-NSE in `(known_on, known_on + 30]`.
    /// Kept as `y = false` per `model_method@1` (never dropped from calibration).
    pub deregistered_30d: usize,
    pub ledger_end: String,
}

/// Resolve canonical buyer id for `owner_cik` strictly `as_of` `date`.
fn resolve_buyer_as_of(
    links: &HashMap<i64, Vec<(String, String)>>,
    owner_cik: i64,
    as_of: &str,
) -> String {
    if let Some(entries) = links.get(&owner_cik) {
        // Pick the earliest link known on or before `as_of`.
        for (known_on, inv_id) in entries {
            if known_on.as_str() <= as_of {
                return inv_id.clone();
            }
        }
    }
    format!("cik:{owner_cik}")
}

pub(crate) fn month_sin_cos(ymd: &str) -> (f64, f64) {
    let m: f64 = ymd
        .get(5..7)
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(1.0);
    let angle = TAU * (m - 1.0) / 12.0;
    (angle.sin(), angle.cos())
}

pub(crate) fn days_between_ymd(later: &str, earlier: &str) -> i32 {
    // Use add_days_ymd inverse via civil epoch day calculation.
    fn to_days(ymd: &str) -> i64 {
        let mut parts = ymd.split('-');
        let y: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1970);
        let m: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
        let d: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
        let y = y - if m <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = (y - era * 400) as u64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) as u64 + 2) / 5 + d as u64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe as i64 - 719_468
    }
    (to_days(later) - to_days(earlier)) as i32
}

/// Pure point-in-time feature and label builder for Track 1 (`insider.next_buyer@1`).
///
/// * `events`: all as-first-reported open-market buys & sales (already filtered
///   to `known_on <= up_to` when testing point-in-time invariance).
/// * `links`: `investor_link` rows for `cik:*` identities.
/// * `deregistrations`: Form 15 / 25 / 25-NSE dates per `issuer_cik` (diagnostic only).
/// * `start_date`: earliest `known_on` to emit as a sample (e.g. `"2016-01-01"`).
/// * `ledger_end`: latest known ledger date; cases with `known_on + 30 > ledger_end`
///   are omitted from training/eval unless `include_unlabelled` is set.
pub fn build_track1_samples(
    events: &[RawInsiderEvent],
    links: &[TimedInvestorLink],
    deregistrations: &HashMap<i64, Vec<String>>,
    start_date: &str,
    ledger_end: &str,
    include_unlabelled: bool,
) -> Track1Dataset {
    let mut link_map: HashMap<i64, Vec<(String, String)>> = HashMap::new();
    for l in links {
        link_map
            .entry(l.owner_cik)
            .or_default()
            .push((l.known_on.clone(), l.investor_id.clone()));
    }
    for v in link_map.values_mut() {
        v.sort();
    }

    // Group events by issuer_cik and sort chronologically by known_on.
    let mut by_issuer: BTreeMap<i64, Vec<&RawInsiderEvent>> = BTreeMap::new();
    // Also index buys per owner_cik for Cohen-Malloy-Pomorski RoutineIndex.
    let mut buys_by_owner: HashMap<i64, Vec<(&str, u32, i32)>> = HashMap::new();
    for ev in events {
        by_issuer.entry(ev.issuer_cik).or_default().push(ev);
        if ev.is_buy {
            let yr: i32 = ev
                .known_on
                .get(0..4)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let mo: u32 = ev
                .known_on
                .get(5..7)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            buys_by_owner
                .entry(ev.owner_cik)
                .or_default()
                .push((ev.known_on.as_str(), mo, yr));
        }
    }
    for v in by_issuer.values_mut() {
        v.sort_by(|a, b| {
            a.known_on
                .cmp(&b.known_on)
                .then_with(|| a.owner_cik.cmp(&b.owner_cik))
                .then_with(|| a.transaction_date.cmp(&b.transaction_date))
        });
    }
    for v in buys_by_owner.values_mut() {
        v.sort_by(|a, b| a.0.cmp(b.0));
    }

    let label_cutoff = add_days_ymd(ledger_end, -30);
    let mut samples = Vec::new();
    let mut deregistered_30d = 0usize;

    for (issuer_cik, list) in &by_issuer {
        for ev in list {
            if !ev.is_buy {
                continue;
            }
            if ev.known_on.as_str() < start_date {
                continue;
            }
            if !include_unlabelled && ev.known_on.as_str() > label_cutoff.as_str() {
                continue;
            }

            let t = ev.known_on.as_str();
            let self_buyer = resolve_buyer_as_of(&link_map, ev.owner_cik, t);
            let win_90 = add_days_ymd(t, -90);
            let win_180 = add_days_ymd(t, -180);
            let win_365 = add_days_ymd(t, -365);
            let win_fwd_30 = add_days_ymd(t, 30);

            let mut prior_90: HashSet<String> = HashSet::new();
            let mut same_day: HashSet<String> = HashSet::new();
            let mut prior_365: HashSet<String> = HashSet::new();
            let mut buys_180 = 0i32;
            let mut sells_180 = 0i32;
            let mut future_other_buyer = false;

            for other in list {
                let ot = other.known_on.as_str();
                if ot < win_365.as_str() {
                    continue;
                }
                if ot > win_fwd_30.as_str() {
                    break;
                }
                // Strictly past window for net insider flow (both buys & sales).
                if ot >= win_180.as_str() && ot < t {
                    if other.is_buy {
                        buys_180 += 1;
                    } else {
                        sells_180 += 1;
                    }
                }
                if !other.is_buy {
                    continue;
                }
                let ob = resolve_buyer_as_of(&link_map, other.owner_cik, t);
                if ob == self_buyer {
                    continue;
                }
                if ot < t {
                    prior_365.insert(ob.clone());
                    if ot >= win_90.as_str() {
                        prior_90.insert(ob);
                    }
                } else if ot == t {
                    same_day.insert(ob);
                } else {
                    // ot in (t, t + 30]
                    future_other_buyer = true;
                }
            }

            // Diagnostic count of Form 15/25 deregistrations in (t, t + 30].
            if let Some(d_dates) = deregistrations.get(issuer_cik) {
                if d_dates
                    .iter()
                    .any(|d| d.as_str() > t && d.as_str() <= win_fwd_30.as_str())
                {
                    deregistered_30d += 1;
                }
            }

            // Cohen-Malloy-Pomorski 3-state RoutineIndex strictly from prior buys (< t).
            let cur_yr: i32 = t.get(0..4).and_then(|s| s.parse().ok()).unwrap_or(0);
            let cur_mo: u32 = t.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(0);
            let mut routine_regular = 0.0_f64;
            let mut routine_opportunistic = 0.0_f64;
            if let Some(hist) = buys_by_owner.get(&ev.owner_cik) {
                let mut prior_years_any: HashSet<i32> = HashSet::new();
                let mut same_month_years: HashSet<i32> = HashSet::new();
                for &(ht, hmo, hyr) in hist {
                    if ht >= t {
                        break;
                    }
                    if hyr >= cur_yr - 3 && hyr < cur_yr {
                        prior_years_any.insert(hyr);
                        if hmo == cur_mo {
                            same_month_years.insert(hyr);
                        }
                    }
                }
                if prior_years_any.len() >= 3 {
                    if same_month_years.len() >= 3 {
                        routine_regular = 1.0;
                    } else {
                        routine_opportunistic = 1.0;
                    }
                }
            }

            let (msin, mcos) = month_sin_cos(t);
            let log_val = ev.value_usd.max(0.0).ln_1p();
            let stake_chg = if ev.shares_after > 0.0 && ev.shares > 0.0 {
                (ev.shares / ev.shares_after).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let delay = f64::from(days_between_ymd(t, &ev.transaction_date).clamp(0, 30));
            let net_flow = (f64::from(buys_180 - sells_180) / 5.0).tanh();

            let base_features = vec![
                prior_90.len() as f64,
                same_day.len() as f64,
                prior_365.len() as f64,
                ev.size_band_ord,
                msin,
                mcos,
            ];
            let full_features = vec![
                prior_90.len() as f64,
                same_day.len() as f64,
                prior_365.len() as f64,
                ev.size_band_ord,
                msin,
                mcos,
                if ev.is_ceo_or_cfo { 1.0 } else { 0.0 },
                if ev.is_director && !ev.is_ceo_or_cfo {
                    1.0
                } else {
                    0.0
                },
                if ev.is_ten_pct { 1.0 } else { 0.0 },
                log_val,
                stake_chg,
                delay,
                routine_opportunistic,
                routine_regular,
                if ev.is_10b5_1 { 1.0 } else { 0.0 },
                net_flow,
            ];

            samples.push(Sample {
                case_ref: format!(
                    "{}|{}|{}|P",
                    ev.issuer_cik, ev.owner_cik, ev.transaction_date
                ),
                issuer_cik: *issuer_cik,
                known_on: ev.known_on.clone(),
                month: ev.known_on.get(0..7).unwrap_or("1970-01").to_string(),
                y: future_other_buyer,
                base_features,
                full_features,
            });
        }
    }

    Track1Dataset {
        samples,
        deregistered_30d,
        ledger_end: ledger_end.to_string(),
    }
}

/// Extract the Track 1 (`insider.next_buyer@1`) dataset directly from
/// PostgreSQL using as-first-reported filings and point-in-time links.
///
/// Passing `up_to = Some("YYYY-MM-DD")` restricts ALL reads strictly to
/// `known_on <= up_to` (used by `future_mutation_invariance_gate`).
pub fn extract_track1_dataset(
    client: &mut Client,
    up_to: Option<&str>,
    include_unlabelled: bool,
) -> Result<Track1Dataset, StoreError> {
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

    // Load all as-first-reported open-market buys & sales up to `ledger_end`.
    let sql = "WITH raw_tx AS (
        SELECT t.issuer_cik, t.owner_cik, t.transaction_date, t.code,
               t.accession, f.accepted_at,
               (f.accepted_at AT TIME ZONE 'America/New_York')::date AS acc_day,
               min((f.accepted_at AT TIME ZONE 'America/New_York')::date)
                 OVER (PARTITION BY t.issuer_cik, t.owner_cik, t.transaction_date, t.code) AS first_day,
               t.shares, t.price_per_share, t.shares_after, t.plan_10b5_1
        FROM insider_transaction t
        JOIN filing f ON f.accession = t.accession
        WHERE NOT t.is_derivative
          AND t.code IN ('P', 'S')
          AND ((t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D')
            OR (t.code = 'S' AND t.acquired_disposed = 'D'))
          AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
          AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
          AND (f.accepted_at AT TIME ZONE 'America/New_York')::date >= DATE '2012-01-01'
          AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $1::text::date
    ),
    agg AS (
        SELECT issuer_cik, owner_cik, transaction_date, code,
               first_day AS known_on,
               (array_agg(accession ORDER BY accepted_at, accession))[1] AS first_acc,
               COALESCE(sum(shares * price_per_share) FILTER (
                   WHERE acc_day = first_day AND price_per_share > 0
                     AND price_per_share <= 2000000 AND shares * price_per_share <= 2000000000
               ), 0)::float8 AS value_usd,
               COALESCE(sum(shares) FILTER (WHERE acc_day = first_day AND shares > 0), 0)::float8 AS shares,
               COALESCE(max(shares_after) FILTER (WHERE acc_day = first_day AND shares_after > 0), 0)::float8 AS shares_after,
               bool_or(COALESCE(plan_10b5_1, false)) FILTER (WHERE acc_day = first_day) AS is_10b5_1
        FROM raw_tx
        GROUP BY issuer_cik, owner_cik, transaction_date, code, first_day
    )
    SELECT a.issuer_cik, a.owner_cik, a.transaction_date::text, a.known_on::text,
           a.code = 'P' AS is_buy,
           a.value_usd, a.shares, a.shares_after,
           COALESCE(r.officer_title ~* '(CHIEF EXECUTIVE|(^|[^A-Z])CEO([^A-Z]|$)|CHIEF FINANCIAL|(^|[^A-Z])CFO([^A-Z]|$))', false) AS is_ceo_cfo,
           COALESCE(r.is_director, false) AS is_dir,
           COALESCE(r.is_ten_percent_owner, false) AS is_10pct,
           COALESCE(a.is_10b5_1, false) AS is_10b5_1,
           CASE
             WHEN mhat.mcap IS NULL THEN 0.0
             WHEN mhat.mcap < 300000000 THEN 1.0
             WHEN mhat.mcap < 2000000000 THEN 2.0
             WHEN mhat.mcap < 10000000000 THEN 3.0
             ELSE 4.0
           END::float8 AS size_ord
    FROM agg a
    LEFT JOIN LATERAL (
        SELECT officer_title, is_director, is_ten_percent_owner
        FROM filing_owner_role r
        WHERE r.accession = a.first_acc AND r.owner_cik = a.owner_cik
        ORDER BY r.position LIMIT 1
    ) r ON true
    LEFT JOIN LATERAL (
        SELECT sh.shares * COALESCE(adj.factor, 1.0) * p.close AS mcap
        FROM issuer_price_series s
        JOIN price_daily p ON p.symbol = s.symbol AND p.day <= a.known_on AND p.day >= a.known_on - 10
        LEFT JOIN LATERAL (
            SELECT shares FROM (
                SELECT shares, 0 AS prio, known_on AS ord
                FROM shares_outstanding_fact
                WHERE cik = a.issuer_cik AND known_on IS NOT NULL AND known_on <= a.known_on
                UNION ALL
                SELECT shares, 1 AS prio, as_of AS ord
                FROM issuer_shares
                WHERE issuer_cik = a.issuer_cik
                  AND ((concept NOT LIKE 'us-gaap:%' AND as_of <= a.known_on - 30)
                    OR (concept LIKE 'us-gaap:%' AND as_of <= a.known_on - 100))
            ) u ORDER BY prio, ord DESC LIMIT 1
        ) sh ON true
        LEFT JOIN LATERAL (
            SELECT factor FROM price_adjustment pa
            WHERE pa.issuer_cik = a.issuer_cik AND pa.symbol = s.symbol
              AND pa.from_day <= p.day AND pa.to_day >= p.day
            LIMIT 1
        ) adj ON true
        WHERE s.issuer_cik = a.issuer_cik AND s.status IN ('ok', 'ok_adjusted') AND sh.shares IS NOT NULL
        ORDER BY p.day DESC LIMIT 1
    ) mhat ON true";

    let mut events = Vec::new();
    for row in client.query(sql, &[&ledger_end])? {
        events.push(RawInsiderEvent {
            issuer_cik: row.get(0),
            owner_cik: row.get(1),
            transaction_date: row.get(2),
            known_on: row.get(3),
            is_buy: row.get(4),
            value_usd: row.get(5),
            shares: row.get(6),
            shares_after: row.get(7),
            is_ceo_or_cfo: row.get(8),
            is_director: row.get(9),
            is_ten_pct: row.get(10),
            is_10b5_1: row.get(11),
            size_band_ord: row.get(12),
        });
    }

    // Load point-in-time investor_link entries for CIK identities.
    // Only Tier A (`same_cik`) may treat a NULL `known_on` as always known; Tier B/R links
    // without an explicit `known_on` are excluded so future reviews cannot rewrite history.
    let mut links = Vec::new();
    for row in client.query(
        "SELECT substring(identity_key FROM 5)::bigint, investor_id,
                COALESCE(known_on::text, '1900-01-01')
         FROM investor_link
         WHERE identity_key LIKE 'cik:%'
           AND ((tier = 'A' AND known_on IS NULL)
             OR (known_on IS NOT NULL AND known_on <= $1::text::date))",
        &[&ledger_end],
    )? {
        links.push(TimedInvestorLink {
            owner_cik: row.get(0),
            investor_id: row.get(1),
            known_on: row.get(2),
        });
    }

    // Load Form 15/25 deregistration dates (diagnostic only — never dropped!).
    let mut deregs: HashMap<i64, Vec<String>> = HashMap::new();
    for row in client.query(
        "SELECT issuer_cik, known_on::text FROM delisting
         WHERE form IN ('25', '25-NSE', '15', '15-12G', '15-12B', '15-15D')
           AND known_on <= $1::text::date",
        &[&ledger_end],
    )? {
        deregs
            .entry(row.get::<_, i64>(0))
            .or_default()
            .push(row.get::<_, String>(1));
    }

    Ok(build_track1_samples(
        &events,
        &links,
        &deregs,
        "2016-01-01",
        &ledger_end,
        include_unlabelled,
    ))
}

/// Extract the Track 2 (`insider.beat_yardstick@1`) dataset on Stooq prices
/// (`survivors_only = true`).
pub fn extract_track2_dataset(
    client: &mut Client,
    up_to: Option<&str>,
) -> Result<(Vec<Sample>, Option<String>), StoreError> {
    check_schema(client)?;
    let price_end: Option<String> = client
        .query_one("SELECT max(day)::text FROM price_daily", &[])?
        .get(0);
    let Some(pe) = price_end.clone() else {
        return Ok((Vec::new(), None));
    };
    let cap = up_to.unwrap_or(pe.as_str()).to_string();

    // Reuse Track 1 feature extraction for the ownership side, then join to
    // outcomes + matched yardstick + trailing price features strictly <= known_on.
    let t1 = extract_track1_dataset(client, Some(&cap), true)?;
    let yardstick = load_yardstick(client)?;

    let mut t1_by_ref: HashMap<String, Sample> = HashMap::with_capacity(t1.samples.len());
    for s in t1.samples {
        t1_by_ref.insert(s.case_ref.clone(), s);
    }

    let sql = "SELECT o.ref, o.issuer_cik, o.known_on::text, o.x252,
                      s.symbol, p0.day::text, p0.n, p0.close,
                      COALESCE(sh.shares * COALESCE(adj.factor, 1.0) * p0.close, 0.0)::float8 AS mcap,
                      (SELECT p1.close FROM price_daily p1 WHERE p1.symbol = s.symbol AND p1.n = p0.n - 21 LIMIT 1) AS c21,
                      (SELECT p1.close FROM price_daily p1 WHERE p1.symbol = s.symbol AND p1.n = p0.n - 63 LIMIT 1) AS c63,
                      (SELECT p1.close FROM price_daily p1 WHERE p1.symbol = s.symbol AND p1.n = p0.n - 252 LIMIT 1) AS c252,
                      COALESCE((
                          SELECT stddev_samp(lr) FROM (
                              SELECT ln(p2.close / lag(p2.close) OVER (ORDER BY p2.n)) AS lr
                              FROM price_daily p2
                              WHERE p2.symbol = s.symbol AND p2.n BETWEEN p0.n - 60 AND p0.n
                          ) v WHERE lr IS NOT NULL
                      ), 0.0)::float8 AS vol60,
                      COALESCE((
                          SELECT 1.0 - least(1.0, count(*)::float8 / 60.0)
                          FROM price_daily p2
                          WHERE p2.symbol = s.symbol AND p2.day > p0.day - 90 AND p2.day <= p0.day
                      ), 0.0)::float8 AS miss60
               FROM outcome o
               JOIN issuer_price_series s ON s.issuer_cik = o.issuer_cik AND s.status IN ('ok', 'ok_adjusted')
               JOIN LATERAL (
                   SELECT day, n, close FROM price_daily p
                   WHERE p.symbol = s.symbol AND p.day <= o.known_on AND p.day >= o.known_on - 10
                   ORDER BY p.day DESC LIMIT 1
               ) p0 ON true
               LEFT JOIN LATERAL (
                   SELECT shares FROM (
                       SELECT shares, 0 AS prio, known_on AS ord
                       FROM shares_outstanding_fact
                       WHERE cik = o.issuer_cik AND known_on IS NOT NULL AND known_on <= o.known_on
                       UNION ALL
                       SELECT shares, 1 AS prio, as_of AS ord
                       FROM issuer_shares
                       WHERE issuer_cik = o.issuer_cik
                         AND ((concept NOT LIKE 'us-gaap:%' AND as_of <= o.known_on - 30)
                           OR (concept LIKE 'us-gaap:%' AND as_of <= o.known_on - 100))
                   ) u ORDER BY prio, ord DESC LIMIT 1
               ) sh ON true
               LEFT JOIN LATERAL (
                   SELECT factor FROM price_adjustment pa
                   WHERE pa.issuer_cik = o.issuer_cik AND pa.symbol = s.symbol
                     AND pa.from_day <= p0.day AND pa.to_day >= p0.day
                   LIMIT 1
               ) adj ON true
               WHERE o.kind = 'buy' AND o.x252 IS NOT NULL
                 AND o.known_on >= DATE '2016-01-01' AND o.known_on <= $1::text::date";

    let mut samples = Vec::new();
    for row in client.query(sql, &[&cap])? {
        let case_ref: String = row.get(0);
        let Some(t1_s) = t1_by_ref.get(&case_ref) else {
            continue;
        };
        let issuer_cik: i64 = row.get(1);
        let known_on: String = row.get(2);
        let x252: f64 = row.get(3);
        let c0: f64 = row.get(7);
        let mcap: f64 = row.get(8);
        let c21: Option<f64> = row.get(9);
        let c63: Option<f64> = row.get(10);
        let c252: Option<f64> = row.get(11);
        let vol60: f64 = row.get(12);
        let miss60: f64 = row.get(13);

        let band = if mcap <= 0.0 {
            "unknown"
        } else if mcap < 300_000_000.0 {
            "micro"
        } else if mcap < 2_000_000_000.0 {
            "small"
        } else if mcap < 10_000_000_000.0 {
            "mid"
        } else {
            "large"
        };
        let month = known_on.get(0..7).unwrap_or("1970-01").to_string();
        let Some(cell_med) = yardstick.matched(&month, Some(band), 252) else {
            continue;
        };
        let y = x252 > cell_med;
        let ret = |prev: Option<f64>| -> f64 {
            match prev {
                Some(p) if p > 0.0 => (c0 / p - 1.0).clamp(-0.99, 5.0),
                _ => 0.0,
            }
        };
        let (msin, mcos) = month_sin_cos(&known_on);
        let base_features = vec![
            mcap.max(0.0).ln_1p(),
            ret(c21),
            ret(c63),
            ret(c252),
            vol60.clamp(0.0, 1.0),
            miss60.clamp(0.0, 1.0),
            msin,
            mcos,
        ];
        let mut full_features = base_features.clone();
        // Append Track 1 ownership features: prior_90, same_day, ceo_cfo, log_val, stake, delay, opp, 10b5_1, net_flow
        full_features.push(t1_s.full_features[0]);
        full_features.push(t1_s.full_features[1]);
        full_features.push(t1_s.full_features[6]);
        full_features.push(t1_s.full_features[9]);
        full_features.push(t1_s.full_features[10]);
        full_features.push(t1_s.full_features[11]);
        full_features.push(t1_s.full_features[12]);
        full_features.push(t1_s.full_features[14]);
        full_features.push(t1_s.full_features[15]);

        samples.push(Sample {
            case_ref,
            issuer_cik,
            known_on,
            month,
            y,
            base_features,
            full_features,
        });
    }

    Ok((samples, price_end))
}

/// Persisted `model_run` row returned to CLI and local API.
#[derive(Debug, Clone)]
pub struct StoredModelRun {
    pub run_id: i64,
    pub model_id: String,
    pub track: i16,
    pub method: String,
    pub spec_sha256: String,
    pub ledger_date: Option<String>,
    pub price_end: Option<String>,
    pub train_start: Option<String>,
    pub train_end: Option<String>,
    pub lockbox_start: String,
    pub lockbox_end: String,
    pub lockbox_opened: bool,
    pub survivors_only: bool,
    pub no_live_edge: bool,
    pub verdict: String,
    pub metrics_json: String,
    pub reliability_json: String,
    pub weights_json: String,
    pub ran_at: String,
}

/// Persisted local score for a company/event detail page (Track 1 passing models only).
#[derive(Debug, Clone)]
pub struct StoredModelScore {
    pub run_id: i64,
    pub model_id: String,
    pub case_ref: String,
    pub issuer_cik: i64,
    pub known_on: String,
    pub split: String,
    pub prob: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub base_rate: f64,
    pub similar_n: i32,
    pub receipts_json: String,
}

/// A model's cases with its feature names and sign constraints, as `run_model` reads them.
pub struct ModelDataset {
    pub samples: Vec<Sample>,
    pub diag: RunDiagnostics,
    pub ledger_date: Option<String>,
    pub price_end: Option<String>,
    pub base_names: &'static [&'static str],
    pub base_constraints: &'static [SignConstraint],
    pub full_names: &'static [&'static str],
    pub full_constraints: &'static [SignConstraint],
}

/// Extract a model's dataset from the ledger (every case, lockbox included: callers filter).
pub fn load_model_dataset(client: &mut Client, def: &ModelDef) -> Result<ModelDataset, StoreError> {
    let (samples, diag, ledger_date, price_end, base_n, base_c, full_n, full_c) = match def.source {
        ModelSource::InsiderBuys => {
            let ds = extract_track1_dataset(client, None, false)?;
            (
                ds.samples,
                RunDiagnostics {
                    deregistered_30d: ds.deregistered_30d,
                    secondary_90d: None,
                    counts: Vec::new(),
                },
                Some(ds.ledger_end),
                None,
                TRACK1_BASE_NAMES,
                TRACK1_BASE_CONSTRAINTS,
                TRACK1_FULL_NAMES,
                TRACK1_FULL_CONSTRAINTS,
            )
        }
        ModelSource::Form144Notices => {
            let ds = extract_notice_dataset(client, None, false)?;
            (
                ds.samples,
                RunDiagnostics {
                    deregistered_30d: ds.deregistered_30d,
                    secondary_90d: Some((ds.secondary_90d_cases, ds.secondary_90d_positives)),
                    counts: Vec::new(),
                },
                Some(ds.ledger_end),
                None,
                NOTICE_BASE_NAMES,
                NOTICE_BASE_CONSTRAINTS,
                NOTICE_FULL_NAMES,
                NOTICE_FULL_CONSTRAINTS,
            )
        }
        ModelSource::CompanyQuarters => {
            let ds = extract_distress_dataset(client, None, false)?;
            let d = &ds.diagnostics;
            let mut counts = vec![
                (
                    "excluded: Item 1.03 in the 3 years before".to_string(),
                    d.excluded_recent_bankruptcy,
                ),
                (
                    "excluded: Form 15 in the year before".to_string(),
                    d.excluded_deregistered,
                ),
                (
                    "excluded: no balance sheet within 550 days".to_string(),
                    d.excluded_no_financials,
                ),
                ("leverage missing".to_string(), d.missing_leverage),
                ("roa missing".to_string(), d.missing_roa),
                ("cash missing".to_string(), d.missing_cash),
            ];
            for (year, (cases, positives)) in &d.by_year {
                counts.push((format!("{year} cases"), *cases));
                counts.push((format!("{year} positives"), *positives));
            }
            (
                ds.samples,
                RunDiagnostics {
                    deregistered_30d: d.deregistered_in_window,
                    secondary_90d: None,
                    counts,
                },
                Some(ds.ledger_end),
                None,
                DISTRESS_BASE_NAMES,
                DISTRESS_BASE_CONSTRAINTS,
                DISTRESS_FULL_NAMES,
                DISTRESS_FULL_CONSTRAINTS,
            )
        }
        ModelSource::PriceOutcomes => {
            let (samples, pe) = extract_track2_dataset(client, None)?;
            let ledger_end: Option<String> = client
                .query_one(
                    "SELECT max((accepted_at AT TIME ZONE 'America/New_York')::date)::text FROM filing",
                    &[],
                )?
                .get(0);
            (
                samples,
                RunDiagnostics::default(),
                ledger_end,
                pe,
                TRACK2_BASE_NAMES,
                TRACK2_BASE_CONSTRAINTS,
                TRACK2_FULL_NAMES,
                TRACK2_FULL_CONSTRAINTS,
            )
        }
    };

    Ok(ModelDataset {
        samples,
        diag,
        ledger_date,
        price_end,
        base_names: base_n,
        base_constraints: base_c,
        full_names: full_n,
        full_constraints: full_c,
    })
}

/// Check whether any version of `model_name` has already opened a lockbox overlapping
/// `[lockbox_start, lockbox_end]` (ADR 0016 §4 single-look rule).
pub fn lockbox_opened_by(
    client: &mut Client,
    model_name: &str,
    lockbox_start: &str,
    lockbox_end: &str,
) -> Result<Option<String>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query_opt(
            "SELECT model_id FROM model_run
             WHERE split_part(model_id, '@', 1) = $1 AND lockbox_opened
               AND lockbox_start <= $3::text::date AND lockbox_end >= $2::text::date
             ORDER BY run_id LIMIT 1",
            &[&model_name, &lockbox_start, &lockbox_end],
        )?
        .map(|r| r.get(0)))
}

/// Record a single-look forward lockbox opening for a `model_method@3` frozen tree model
/// in `model_run` so the window is permanently marked spent across all versions.
#[allow(clippy::too_many_arguments)]
pub fn record_frozen_lockbox_run(
    client: &mut Client,
    model_id: &str,
    spec_sha256: &str,
    method: &str,
    lockbox_start: &str,
    lockbox_end: &str,
    ledger_date: &str,
    verdict: &str,
    no_live_edge: bool,
    lb: &SkillSummary,
    notes: &str,
) -> Result<i64, StoreError> {
    check_schema(client)?;
    let row = client.query_one(
        "INSERT INTO model_run (
             model_id, track, method, spec_sha256, ledger_date, price_end,
             walkforward_years, lockbox_start, lockbox_end, lockbox_opened,
             verdict, survivors_only, no_live_edge,
             wf_cases, wf_ll_skill, wf_brier_skill, wf_roc_auc, wf_ece, wf_positive_folds, wf_total_folds,
             lb_cases, lb_ll_skill, lb_skill_ci_low, lb_skill_ci_high, lb_brier_skill, lb_roc_auc, lb_ece,
             notes
         ) VALUES (
             $1, 1, $2, $3, $4::text::date, NULL,
             'frozen_artifact', $5::text::date, $6::text::date, true,
             $7, false, $8,
             0, 0.0, 0.0, NULL, 0.0, 0, 0,
             $9, $10, $11, $12, $13, $14, $15,
             $16
         ) RETURNING run_id",
        &[
            &model_id,
            &method,
            &spec_sha256,
            &ledger_date,
            &lockbox_start,
            &lockbox_end,
            &verdict,
            &no_live_edge,
            &(lb.n as i32),
            &lb.ll_skill,
            &lb.skill_ci_low,
            &lb.skill_ci_high,
            &lb.brier_skill,
            &lb.roc_auc,
            &lb.ece,
            &notes,
        ],
    )?;
    Ok(row.get(0))
}

/// Train, evaluate, and persist a pre-registered model run.
///
/// Enforces ADR 0016's single-look lockbox rule: if `open_lockbox == true` and
/// a previous run for `def.id()` already opened the lockbox, returns an error.
pub fn run_model(
    client: &mut Client,
    def: &ModelDef,
    open_lockbox: bool,
) -> Result<(StoredModelRun, EvaluationReport, RunDiagnostics), StoreError> {
    check_schema(client)?;
    let model_id = def.id();

    if open_lockbox {
        // ADR 0016 §4: a window any version of this model has looked at is spent, for
        // this version and every later one.
        let spent: Option<String> = client
            .query_opt(
                "SELECT model_id FROM model_run
                 WHERE split_part(model_id, '@', 1) = $1 AND lockbox_opened
                   AND lockbox_start <= $3::text::date AND lockbox_end >= $2::text::date
                 ORDER BY run_id LIMIT 1",
                &[&def.name, &def.lockbox_start, &def.lockbox_end],
            )?
            .map(|r| r.get(0));
        if let Some(by) = spent {
            return Err(StoreError::Io(std::io::Error::other(format!(
                "the lockbox {}..{} was already opened by {by}; the single-look rule forbids looking again (a new version needs a fresh forward lockbox, ADR 0016)",
                def.lockbox_start, def.lockbox_end
            ))));
        }
    }

    let ModelDataset {
        samples,
        diag,
        ledger_date,
        price_end,
        base_names: base_n,
        base_constraints: base_c,
        full_names: full_n,
        full_constraints: full_c,
    } = load_model_dataset(client, def)?;

    let cfg = def.eval_config();
    let report = evaluate_model(&samples, base_n, base_c, full_n, full_c, &cfg, open_lockbox);

    // Live scorecard check on post-lockbox quarters ONLY after the lockbox has been opened
    // (never peek at post-lockbox outcomes while the lockbox is still closed).
    let no_live_edge = if report.lockbox_opened {
        compute_live_decay(&samples, &report, def.lockbox_end)
    } else {
        false
    };

    let train_start = samples
        .iter()
        .map(|s| s.known_on.as_str())
        .min()
        .map(str::to_string);
    let train_end = samples
        .iter()
        .filter(|s| s.known_on.as_str() < def.lockbox_start)
        .map(|s| s.known_on.as_str())
        .max()
        .map(str::to_string);

    let metrics_json = build_metrics_json(&report, &diag);
    let reliability_json = build_reliability_json(&report.reliability);
    let weights_json = build_weights_json(&report.final_model, &report.calibrator);
    let spec_sha = def.spec_sha256();
    let verdict_str = report.verdict.as_str().to_string();

    let mut tx = client.transaction()?;
    let row = tx.query_one(
        "INSERT INTO model_run (
            model_id, track, method, spec_sha256, ledger_date, price_end,
            train_start, train_end, lockbox_start, lockbox_end,
            lockbox_opened, survivors_only, no_live_edge, verdict,
            metrics_json, reliability_json, weights_json
         ) VALUES (
            $1, $2, $3, $4, $5::text::date, $6::text::date,
            $7::text::date, $8::text::date, $9::text::date, $10::text::date,
            $11, $12, $13, $14, $15, $16, $17
         )
         RETURNING run_id, ran_at::text",
        &[
            &model_id,
            &def.track,
            &def.method,
            &spec_sha,
            &ledger_date,
            &price_end,
            &train_start,
            &train_end,
            &def.lockbox_start,
            &def.lockbox_end,
            &report.lockbox_opened,
            &def.survivors_only,
            &no_live_edge,
            &verdict_str,
            &metrics_json,
            &reliability_json,
            &weights_json,
        ],
    )?;
    let run_id: i64 = row.get(0);
    let ran_at: String = row.get(1);

    let stmt = tx.prepare(
        "INSERT INTO model_score (
            run_id, case_ref, issuer_cik, known_on, split,
            prob, ci_low, ci_high, base_rate, similar_n, receipts_json
         ) VALUES ($1, $2, $3, $4::text::date, $5, $6, $7, $8, $9, $10, $11)
         ON CONFLICT (run_id, case_ref) DO NOTHING",
    )?;
    for p in &report.predictions {
        let rj = build_receipts_json(&p.receipts);
        let sim_n = p.similar_n as i32;
        tx.execute(
            &stmt,
            &[
                &run_id,
                &p.case_ref,
                &p.issuer_cik,
                &p.known_on,
                &p.split,
                &p.prob,
                &p.ci_low,
                &p.ci_high,
                &p.base_rate,
                &sim_n,
                &rj,
            ],
        )?;
    }
    tx.commit()?;

    let stored = StoredModelRun {
        run_id,
        model_id,
        track: def.track,
        method: def.method.to_string(),
        spec_sha256: spec_sha,
        ledger_date,
        price_end,
        train_start,
        train_end,
        lockbox_start: def.lockbox_start.to_string(),
        lockbox_end: def.lockbox_end.to_string(),
        lockbox_opened: report.lockbox_opened,
        survivors_only: def.survivors_only,
        no_live_edge,
        verdict: verdict_str,
        metrics_json,
        reliability_json,
        weights_json,
        ran_at,
    };

    Ok((stored, report, diag))
}

/// Minimum labelled post-lockbox cases in the rolling 12-month window before
/// `rolling_12m_ece > 0.06` can trigger `No live edge` (prevents tiny-sample noise).
const LIVE_ECE_MIN_CASES: usize = 200;

fn compute_live_decay(samples: &[Sample], report: &EvaluationReport, lockbox_end: &str) -> bool {
    type QuarterSeries = (Vec<bool>, Vec<f64>, Vec<f64>);
    let mut by_q: BTreeMap<String, QuarterSeries> = BTreeMap::new();
    let mut scored_post: Vec<(&str, bool, f64)> = Vec::new();
    for s in samples {
        if s.known_on.as_str() <= lockbox_end {
            continue;
        }
        let yr = s.known_on.get(0..4).unwrap_or("2026");
        let mo: u32 = s
            .known_on
            .get(5..7)
            .and_then(|x| x.parse().ok())
            .unwrap_or(1);
        let q = format!("{yr}Q{}", (mo - 1) / 3 + 1);
        let pm = report
            .calibrator
            .apply(report.final_model.predict_logit(&s.full_features));
        let pb = report
            .base_calibrator
            .apply(report.final_baseline.predict_logit(&s.base_features));
        let entry = by_q.entry(q).or_default();
        entry.0.push(s.y);
        entry.1.push(pm);
        entry.2.push(pb);
        scored_post.push((s.known_on.as_str(), s.y, pm));
    }
    if by_q.is_empty() {
        return false;
    }
    let quarters: Vec<LiveQuarter> = by_q
        .into_iter()
        .map(|(quarter, (ys, pm, pb))| {
            let (ece, _) = oe_model::ece_and_reliability(&ys, &pm, 10);
            LiveQuarter {
                quarter,
                ll_model: log_loss(&ys, &pm),
                ll_baseline: log_loss(&ys, &pb),
                ece,
                n: ys.len(),
            }
        })
        .collect();
    // Rolling 12-month window ending at the latest labelled post-lockbox case.
    let max_day = scored_post
        .iter()
        .map(|(d, _, _)| *d)
        .max()
        .unwrap_or(lockbox_end);
    let win_start = add_days_ymd(max_day, -365);
    let mut roll_y = Vec::new();
    let mut roll_pm = Vec::new();
    for &(day, y, pm) in &scored_post {
        if day > win_start.as_str() {
            roll_y.push(y);
            roll_pm.push(pm);
        }
    }
    let rolling_ece = if roll_y.len() >= LIVE_ECE_MIN_CASES {
        oe_model::ece_and_reliability(&roll_y, &roll_pm, 10).0
    } else {
        0.0
    };
    live_scorecard_no_edge(&quarters, rolling_ece)
}

/// Latest persisted run for each `model_id`.
pub fn latest_model_runs(client: &mut Client) -> Result<Vec<StoredModelRun>, StoreError> {
    check_schema(client)?;
    let rows = client.query(
        "SELECT DISTINCT ON (model_id)
                run_id, model_id, track, method, spec_sha256,
                ledger_date::text, price_end::text, train_start::text, train_end::text,
                lockbox_start::text, lockbox_end::text, lockbox_opened,
                survivors_only, no_live_edge, verdict,
                metrics_json, reliability_json, weights_json, ran_at::text
         FROM model_run
         ORDER BY model_id, ran_at DESC, run_id DESC",
        &[],
    )?;
    Ok(rows.into_iter().map(row_to_run).collect())
}

/// Read one persisted `model_run` by `run_id`.
pub fn model_run_detail(
    client: &mut Client,
    run_id: i64,
) -> Result<Option<StoredModelRun>, StoreError> {
    check_schema(client)?;
    let row = client.query_opt(
        "SELECT run_id, model_id, track, method, spec_sha256,
                ledger_date::text, price_end::text, train_start::text, train_end::text,
                lockbox_start::text, lockbox_end::text, lockbox_opened,
                survivors_only, no_live_edge, verdict,
                metrics_json, reliability_json, weights_json, ran_at::text
         FROM model_run
         WHERE run_id = $1",
        &[&run_id],
    )?;
    Ok(row.map(row_to_run))
}

/// Local-only score lookup for a company/event detail page (ADR 0016 §7).
/// Returns scores ONLY from the latest Track 1 run with `verdict = 'pass'`,
/// `NOT no_live_edge`, and `NOT survivors_only`.
pub fn local_scores_for_issuer(
    client: &mut Client,
    issuer_cik: i64,
    limit: i64,
) -> Result<Vec<StoredModelScore>, StoreError> {
    check_schema(client)?;
    let rows = client.query(
        "WITH passing AS (
            SELECT DISTINCT ON (model_id) run_id, model_id
            FROM model_run
            WHERE track = 1 AND verdict = 'pass' AND NOT no_live_edge AND NOT survivors_only
            ORDER BY model_id, ran_at DESC, run_id DESC
        )
        SELECT s.run_id, p.model_id, s.case_ref, s.issuer_cik, s.known_on::text,
               s.split, s.prob, s.ci_low, s.ci_high, s.base_rate, s.similar_n, s.receipts_json
        FROM model_score s
        JOIN passing p ON p.run_id = s.run_id
        WHERE s.issuer_cik = $1
        ORDER BY s.known_on DESC, s.case_ref DESC
        LIMIT $2",
        &[&issuer_cik, &limit.clamp(1, 50)],
    )?;
    Ok(rows
        .into_iter()
        .map(|r| StoredModelScore {
            run_id: r.get(0),
            model_id: r.get(1),
            case_ref: r.get(2),
            issuer_cik: r.get(3),
            known_on: r.get(4),
            split: r.get(5),
            prob: r.get(6),
            ci_low: r.get(7),
            ci_high: r.get(8),
            base_rate: r.get(9),
            similar_n: r.get(10),
            receipts_json: r.get(11),
        })
        .collect())
}

fn row_to_run(r: postgres::Row) -> StoredModelRun {
    StoredModelRun {
        run_id: r.get(0),
        model_id: r.get(1),
        track: r.get(2),
        method: r.get(3),
        spec_sha256: r.get(4),
        ledger_date: r.get(5),
        price_end: r.get(6),
        train_start: r.get(7),
        train_end: r.get(8),
        lockbox_start: r.get(9),
        lockbox_end: r.get(10),
        lockbox_opened: r.get(11),
        survivors_only: r.get(12),
        no_live_edge: r.get(13),
        verdict: r.get(14),
        metrics_json: r.get(15),
        reliability_json: r.get(16),
        weights_json: r.get(17),
        ran_at: r.get(18),
    }
}

fn json_esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fmt_f(v: f64) -> String {
    if v.is_finite() {
        format!("{v:.6}")
    } else {
        "null".to_string()
    }
}

fn fmt_opt_f(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.6}"),
        _ => "null".to_string(),
    }
}

fn skill_summary_json(s: &SkillSummary) -> String {
    format!(
        "{{\"n\":{},\"positives\":{},\"months\":{},\"companies\":{},\"ll_baseline\":{},\"ll_model\":{},\"delta_ll\":{},\"ll_skill\":{},\"skill_ci_low\":{},\"skill_ci_high\":{},\"delta_ci_low\":{},\"delta_ci_high\":{},\"brier_baseline\":{},\"brier_model\":{},\"brier_skill\":{},\"roc_auc\":{},\"ece\":{}}}",
        s.n,
        s.positives,
        s.months,
        s.companies,
        fmt_f(s.ll_baseline),
        fmt_f(s.ll_model),
        fmt_f(s.delta_ll),
        fmt_f(s.ll_skill),
        fmt_opt_f(s.skill_ci_low),
        fmt_opt_f(s.skill_ci_high),
        fmt_opt_f(s.delta_ci_low),
        fmt_opt_f(s.delta_ci_high),
        fmt_f(s.brier_baseline),
        fmt_f(s.brier_model),
        fmt_f(s.brier_skill),
        fmt_opt_f(s.roc_auc),
        fmt_f(s.ece),
    )
}

fn build_metrics_json(report: &EvaluationReport, diag: &RunDiagnostics) -> String {
    let mut folds_s = String::from("[");
    for (i, f) in report.folds.iter().enumerate() {
        if i > 0 {
            folds_s.push(',');
        }
        folds_s.push_str(&format!(
            "{{\"year\":{},\"train_n\":{},\"test_n\":{},\"positives\":{},\"ll_baseline\":{},\"ll_model\":{},\"ll_skill\":{},\"brier_skill\":{},\"roc_auc\":{},\"ece\":{}}}",
            f.year,
            f.train_n,
            f.test_n,
            f.positives,
            fmt_f(f.ll_baseline),
            fmt_f(f.ll_model),
            fmt_f(f.ll_skill),
            fmt_f(f.brier_skill),
            fmt_opt_f(f.roc_auc),
            fmt_f(f.ece),
        ));
    }
    folds_s.push(']');
    let lb = match &report.lockbox {
        Some(s) => skill_summary_json(s),
        None => "null".to_string(),
    };
    let secondary = match diag.secondary_90d {
        Some((cases, positives)) => {
            format!("{{\"cases\":{cases},\"positives\":{positives}}}")
        }
        None => "null".to_string(),
    };
    let counts = diag
        .counts
        .iter()
        .map(|(k, v)| format!("{}:{v}", json_esc(k)))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"positive_folds\":{},\"total_folds\":{},\"deregistered_30d\":{},\"secondary_90d\":{},\"counts\":{{{}}},\"folds\":{},\"pooled_walkforward\":{},\"lockbox\":{},\"lockbox_withheld\":{}}}",
        report.positive_folds,
        report.total_folds,
        diag.deregistered_30d,
        secondary,
        counts,
        folds_s,
        skill_summary_json(&report.pooled_walkforward),
        lb,
        report
            .lockbox_withheld
            .as_deref()
            .map_or_else(|| "null".to_string(), json_esc),
    )
}

fn build_reliability_json(bins: &[oe_model::ReliabilityBin]) -> String {
    let mut out = String::from("[");
    for (i, b) in bins.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"bin\":{},\"count\":{},\"mean_pred\":{},\"mean_obs\":{},\"min_pred\":{},\"max_pred\":{}}}",
            b.bin,
            b.count,
            fmt_f(b.mean_pred),
            fmt_f(b.mean_obs),
            fmt_f(b.min_pred),
            fmt_f(b.max_pred),
        ));
    }
    out.push(']');
    out
}

fn build_weights_json(m: &oe_model::LogisticModel, cal: &Calibrator) -> String {
    let mut feats = String::from("[");
    for (i, name) in m.feature_names.iter().enumerate() {
        if i > 0 {
            feats.push(',');
        }
        feats.push_str(&format!(
            "{{\"name\":{},\"weight\":{},\"mean\":{},\"std\":{}}}",
            json_esc(name),
            fmt_f(m.weights[i]),
            fmt_f(m.means[i]),
            fmt_f(m.stds[i]),
        ));
    }
    feats.push(']');
    // Platt runs keep `platt_a` / `platt_b`; isotonic runs list their blocks.
    let cal_json = match cal {
        Calibrator::Platt(c) => format!(
            "\"calibration\":\"platt\",\"platt_a\":{},\"platt_b\":{}",
            fmt_f(c.a),
            fmt_f(c.b)
        ),
        Calibrator::Isotonic(c) => {
            let blocks: Vec<String> = c
                .blocks
                .iter()
                .map(|b| {
                    format!(
                        "{{\"mean_logit\":{},\"cases\":{},\"positives\":{},\"prob\":{}}}",
                        fmt_f(b.mean_logit),
                        b.cases,
                        b.positives,
                        fmt_f(b.prob)
                    )
                })
                .collect();
            format!(
                "\"calibration\":\"isotonic\",\"isotonic_raised\":{},\"isotonic\":[{}]",
                c.raised,
                blocks.join(",")
            )
        }
    };
    format!(
        "{{\"intercept\":{},\"lambda\":{},{},\"features\":{}}}",
        fmt_f(m.intercept),
        fmt_f(m.lambda),
        cal_json,
        feats,
    )
}

fn build_receipts_json(receipts: &[(String, f64)]) -> String {
    let mut out = String::from("[");
    for (i, (k, v)) in receipts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"feature\":{},\"log_odds\":{}}}",
            json_esc(k),
            fmt_f(*v)
        ));
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_spec_matches_registry_and_has_expected_section() {
        assert!(MODEL_METHOD_SPEC.contains(&format!("`{MODEL_METHOD}`")));
        assert!(MODEL_METHOD_V2_SPEC.starts_with(&format!("# Method `{MODEL_METHOD_V2}`")));
        for m in MODELS {
            assert!(model_method_spec(m.method).is_some(), "{}", m.id());
            let first = m.spec.lines().next().unwrap_or("");
            assert_eq!(first, format!("# Model `{}`", m.id()), "{}", m.name);
            assert!(m.spec.contains(&format!("`{}`", m.method)), "{}", m.name);
            assert!(m.spec.contains("## Expected before running"), "{}", m.name);
            assert_eq!(m.spec_sha256().len(), 64);
        }
    }

    #[test]
    fn track1_builder_respects_point_in_time_links_and_unconditional_deregistrations() {
        let events = vec![
            RawInsiderEvent {
                issuer_cik: 100,
                owner_cik: 1,
                transaction_date: "2024-03-01".into(),
                known_on: "2024-03-02".into(),
                is_buy: true,
                value_usd: 50_000.0,
                shares: 1_000.0,
                shares_after: 10_000.0,
                is_ceo_or_cfo: true,
                is_director: false,
                is_ten_pct: false,
                is_10b5_1: false,
                size_band_ord: 2.0,
            },
            // Same-day other buyer (owner 2) -> goes to same_day_other_buyers, NOT prior_90d!
            RawInsiderEvent {
                issuer_cik: 100,
                owner_cik: 2,
                transaction_date: "2024-03-01".into(),
                known_on: "2024-03-02".into(),
                is_buy: true,
                value_usd: 20_000.0,
                shares: 400.0,
                shares_after: 4_000.0,
                is_ceo_or_cfo: false,
                is_director: true,
                is_ten_pct: false,
                is_10b5_1: false,
                size_band_ord: 2.0,
            },
            // Future buyer 10 days later (owner 3) -> flips y = true for owner 1 & 2.
            RawInsiderEvent {
                issuer_cik: 100,
                owner_cik: 3,
                transaction_date: "2024-03-11".into(),
                known_on: "2024-03-12".into(),
                is_buy: true,
                value_usd: 30_000.0,
                shares: 500.0,
                shares_after: 5_000.0,
                is_ceo_or_cfo: false,
                is_director: true,
                is_ten_pct: false,
                is_10b5_1: false,
                size_band_ord: 2.0,
            },
            // Issuer 200: deregistered 15 days after buy -> stays y = false, counted in diagnostic!
            RawInsiderEvent {
                issuer_cik: 200,
                owner_cik: 10,
                transaction_date: "2024-03-01".into(),
                known_on: "2024-03-02".into(),
                is_buy: true,
                value_usd: 10_000.0,
                shares: 100.0,
                shares_after: 1_000.0,
                is_ceo_or_cfo: false,
                is_director: true,
                is_ten_pct: false,
                is_10b5_1: false,
                size_band_ord: 1.0,
            },
        ];

        // A future link discovered in 2024-06-01 merging owner 1 and owner 3
        // MUST NOT retroactively merge them on 2024-03-02!
        let links = vec![
            TimedInvestorLink {
                owner_cik: 1,
                investor_id: "inv:shared".into(),
                known_on: "2024-06-01".into(),
            },
            TimedInvestorLink {
                owner_cik: 3,
                investor_id: "inv:shared".into(),
                known_on: "2024-06-01".into(),
            },
        ];
        let mut deregs = HashMap::new();
        deregs.insert(200, vec!["2024-03-17".to_string()]);

        let ds = build_track1_samples(&events, &links, &deregs, "2016-01-01", "2024-05-01", false);
        assert_eq!(ds.samples.len(), 4);
        assert_eq!(ds.deregistered_30d, 1);

        let s1 = ds
            .samples
            .iter()
            .find(|s| s.case_ref == "100|1|2024-03-01|P")
            .unwrap();
        assert_eq!(
            s1.base_features[0], 0.0,
            "prior_90d must not include same-day"
        );
        assert_eq!(s1.base_features[1], 1.0, "same_day_other_buyers = 1");
        assert!(s1.y, "owner 3 was distinct as of 2024-03-02");

        let s200 = ds.samples.iter().find(|s| s.issuer_cik == 200).unwrap();
        assert!(!s200.y, "deregistered issuer stays y = false");
    }

    #[test]
    fn compute_live_decay_requires_min_cases_for_ece_and_uses_rolling_12m() {
        use oe_model::{
            Calibrator, EvaluationReport, LogisticModel, PlattCalibrator, SkillSummary, Verdict,
        };

        let dummy_model = LogisticModel {
            feature_names: vec!["x".into()],
            means: vec![0.0],
            stds: vec![1.0],
            weights: vec![0.0],
            intercept: 0.0,
            lambda: 1.0,
        };
        // Full model predicts ~0.9 (Platt shifted) so ECE is high when y alternates,
        // while baseline is calibrated to ~0.5 via base_calibrator.
        let report = EvaluationReport {
            folds: vec![],
            positive_folds: 0,
            total_folds: 0,
            pooled_walkforward: SkillSummary {
                n: 0,
                positives: 0,
                months: 0,
                companies: 0,
                ll_baseline: 0.0,
                ll_model: 0.0,
                delta_ll: 0.0,
                ll_skill: 0.0,
                skill_ci_low: None,
                skill_ci_high: None,
                delta_ci_low: None,
                delta_ci_high: None,
                brier_baseline: 0.0,
                brier_model: 0.0,
                brier_skill: 0.0,
                roc_auc: None,
                ece: 0.0,
            },
            lockbox: None,
            reliability: vec![],
            verdict: Verdict::NotShown,
            lockbox_opened: true,
            lockbox_withheld: None,
            survivors_only: false,
            final_model: dummy_model.clone(),
            final_baseline: dummy_model,
            calibrator: Calibrator::Platt(PlattCalibrator { a: 1.0, b: 2.0 }),
            base_calibrator: Calibrator::Platt(PlattCalibrator { a: 1.0, b: 0.0 }),
            predictions: vec![],
        };

        // 1. Only 40 post-lockbox cases in one quarter -> below LIVE_ECE_MIN_CASES (200),
        //    so tiny-sample ECE noise does NOT trigger No live edge.
        let small: Vec<Sample> = (0..40)
            .map(|i| Sample {
                case_ref: format!("s{i}"),
                issuer_cik: i as i64 + 1,
                known_on: "2026-11-02".into(),
                month: "2026-11".into(),
                y: i % 2 == 0,
                base_features: vec![0.0],
                full_features: vec![0.0],
            })
            .collect();
        assert!(!compute_live_decay(&small, &report, "2026-10-31"));

        // 2. 220 post-lockbox cases in one quarter with miscalibrated full model -> triggers ECE > 0.06.
        let large: Vec<Sample> = (0..220)
            .map(|i| Sample {
                case_ref: format!("l{i}"),
                issuer_cik: i as i64 + 1,
                known_on: "2026-11-05".into(),
                month: "2026-11".into(),
                y: i % 2 == 0,
                base_features: vec![0.0],
                full_features: vec![0.0],
            })
            .collect();
        assert!(compute_live_decay(&large, &report, "2026-10-31"));
    }
}
