//! Purged and embargoed expanding walk-forward evaluation, single-look lockbox
//! gating, pass/not-shown/kill verdicts, and live scorecard decay checks.

use crate::calibrate::{CalibrationKind, Calibrator};
use crate::logistic::{fit_logistic, LogisticModel, SignConstraint, DEFAULT_LAMBDAS};
use crate::metrics::{
    brier_score, brier_skill, ece_and_reliability, fnv1a_64, log_loss, log_loss_skill, roc_auc,
    two_way_bootstrap_skill, ReliabilityBin, SkillSummary,
};

/// One point-in-time observation ready for walk-forward / lockbox evaluation.
#[derive(Debug, Clone)]
pub struct Sample {
    pub case_ref: String,
    pub issuer_cik: i64,
    /// `YYYY-MM-DD`
    pub known_on: String,
    /// `YYYY-MM`
    pub month: String,
    pub y: bool,
    pub base_features: Vec<f64>,
    pub full_features: Vec<f64>,
}

/// Model evaluation & gating configuration from the pre-registered spec.
#[derive(Debug, Clone)]
pub struct EvalConfig {
    pub model_id: String,
    /// Calendar days in the label window (e.g. 30 for Track 1, 365 for Track 2).
    pub horizon_days: i32,
    /// Additional embargo calendar days (~30 calendar days = 21 trading days).
    pub embargo_days: i32,
    pub walkforward_years: Vec<i32>,
    pub lockbox_start: String,
    pub lockbox_end: String,
    pub k_comparisons: usize,
    pub pass_min_skill: f64,
    pub kill_below_skill: f64,
    pub min_positive_folds: usize,
    pub max_ece: f64,
    /// True for Track 2 on Stooq (`survivors only` — cannot reach `Pass`).
    pub survivors_only: bool,
    pub bootstrap_draws: usize,
    /// Platt (`model_method@1`) or isotonic (`model_method@2`) calibration.
    pub calibration: CalibrationKind,
    /// A spec's pre-registered condition for opening the lockbox, checked on this
    /// run's walk-forward result before the lockbox is looked at. `None`: no condition.
    pub lockbox_gate: Option<LockboxGate>,
}

/// When a spec allows its lockbox to be opened (decided before the run).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LockboxGate {
    /// Walk-forward years with positive `LL_skill` needed.
    pub min_positive_folds: usize,
    /// Highest pooled walk-forward ECE allowed.
    pub max_pooled_ece: f64,
}

impl LockboxGate {
    /// `None` if the walk-forward result meets the gate, else the reason it does not.
    pub fn check(
        &self,
        positive_folds: usize,
        total_folds: usize,
        pooled_ece: f64,
    ) -> Option<String> {
        let mut why = Vec::new();
        if positive_folds < self.min_positive_folds {
            why.push(format!(
                "positive skill in {positive_folds}/{total_folds} walk-forward years, the spec needs {}",
                self.min_positive_folds
            ));
        }
        if pooled_ece.is_nan() || pooled_ece > self.max_pooled_ece {
            why.push(format!(
                "pooled walk-forward ECE {pooled_ece:.4}, the spec allows at most {}",
                self.max_pooled_ece
            ));
        }
        (!why.is_empty()).then(|| why.join("; "))
    }
}

/// Final research model verdict (ADR 0016).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    NotShown,
    Kill,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::NotShown => "not_shown",
            Self::Kill => "kill",
        }
    }
}

/// Metrics for one expanding walk-forward calendar year.
#[derive(Debug, Clone)]
pub struct FoldResult {
    pub year: i32,
    pub train_n: usize,
    pub test_n: usize,
    pub positives: usize,
    pub ll_baseline: f64,
    pub ll_model: f64,
    pub ll_skill: f64,
    pub brier_skill: f64,
    pub roc_auc: Option<f64>,
    pub ece: f64,
}

/// One scored case with calibrated probability, interval, base rate, and receipts.
#[derive(Debug, Clone)]
pub struct CasePrediction {
    pub case_ref: String,
    pub issuer_cik: i64,
    pub known_on: String,
    pub split: String,
    pub prob: f64,
    /// The calibrated baseline arm's probability for the same case.
    pub base_prob: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub base_rate: f64,
    pub similar_n: usize,
    pub receipts: Vec<(String, f64)>,
}

/// Complete walk-forward + optional lockbox evaluation report.
#[derive(Debug, Clone)]
pub struct EvaluationReport {
    pub folds: Vec<FoldResult>,
    pub positive_folds: usize,
    pub total_folds: usize,
    pub pooled_walkforward: SkillSummary,
    pub lockbox: Option<SkillSummary>,
    pub reliability: Vec<ReliabilityBin>,
    pub verdict: Verdict,
    pub lockbox_opened: bool,
    /// The lockbox was asked for but kept closed: the spec's gate was not met.
    pub lockbox_withheld: Option<String>,
    pub survivors_only: bool,
    pub final_model: LogisticModel,
    pub final_baseline: LogisticModel,
    pub calibrator: Calibrator,
    /// Calibrator fitted on the baseline arm's out-of-fold logits (for like-for-like
    /// live scorecard comparisons).
    pub base_calibrator: Calibrator,
    pub predictions: Vec<CasePrediction>,
}

/// Live quarterly performance snapshot for the `"No live edge"` trigger.
#[derive(Debug, Clone)]
pub struct LiveQuarter {
    pub quarter: String,
    pub ll_model: f64,
    pub ll_baseline: f64,
    pub ece: f64,
    pub n: usize,
}

/// ADR 0016 live scorecard decay check: returns `true` ("No live edge") if the
/// last 2 consecutive quarters have worse log loss than baseline OR rolling
/// 12-month ECE exceeds `0.06`.
pub fn live_scorecard_no_edge(quarters: &[LiveQuarter], rolling_12m_ece: f64) -> bool {
    if rolling_12m_ece > 0.06 {
        return true;
    }
    if quarters.len() >= 2 {
        let a = &quarters[quarters.len() - 2];
        let b = &quarters[quarters.len() - 1];
        if a.n > 0 && b.n > 0 && a.ll_model > a.ll_baseline && b.ll_model > b.ll_baseline {
            return true;
        }
    }
    false
}

/// Pure-std Gregorian date shift `YYYY-MM-DD + delta_days`.
pub fn add_days_ymd(ymd: &str, delta_days: i32) -> String {
    let mut parts = ymd.split('-');
    let y: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1970);
    let m: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let d: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let days = days_from_civil(y, m, d) + i64::from(delta_days);
    let (ny, nm, nd) = civil_from_days(days);
    format!("{ny:04}-{nm:02}-{nd:02}")
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(m);
    let d = u64::from(d);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y as i32, m as u32, d as u32)
}

/// Fit model + out-of-fold calibrator strictly inside a training slice
/// (chronologically ordered). Uses 3 chronological inner blocks to obtain
/// out-of-fold raw logits for calibration without leaking the test fold.
fn fit_calibrated(
    train: &[&Sample],
    names: &[&str],
    constraints: &[SignConstraint],
    use_full: bool,
    kind: CalibrationKind,
) -> (LogisticModel, Calibrator) {
    let xs: Vec<Vec<f64>> = train
        .iter()
        .map(|s| {
            if use_full {
                s.full_features.clone()
            } else {
                s.base_features.clone()
            }
        })
        .collect();
    let ys: Vec<bool> = train.iter().map(|s| s.y).collect();
    let model = fit_logistic(&xs, &ys, names, constraints, DEFAULT_LAMBDAS);

    // Out-of-fold calibration on chronological blocks inside `train`.
    let n = xs.len();
    if n < 60 {
        return (model, Calibrator::identity(kind));
    }
    let mut oof_logits = Vec::new();
    let mut oof_ys = Vec::new();
    let block = n / 4;
    for k in 1..4 {
        let cut = k * block;
        let end = if k == 3 { n } else { (k + 1) * block };
        if cut < 20 || end <= cut {
            continue;
        }
        let sub_m = fit_logistic(&xs[..cut], &ys[..cut], names, constraints, &[model.lambda]);
        for i in cut..end {
            oof_logits.push(sub_m.predict_logit(&xs[i]));
            oof_ys.push(ys[i]);
        }
    }
    let cal = Calibrator::fit(kind, &oof_logits, &oof_ys);
    (model, cal)
}

/// Wilson-style interval around a calibrated probability given effective `similar_n`.
fn prob_interval(p: f64, n_eff: usize) -> (f64, f64) {
    let n = (n_eff.max(10)) as f64;
    let z = 1.96_f64;
    let denom = 1.0 + z * z / n;
    let centre = (p + z * z / (2.0 * n)) / denom;
    let half = (z * ((p * (1.0 - p) + z * z / (4.0 * n)) / n).sqrt()) / denom;
    (
        (centre - half).clamp(0.0, 1.0),
        (centre + half).clamp(0.0, 1.0),
    )
}

/// Run purged + embargoed expanding walk-forward evaluation and (when
/// `open_lockbox` is true) single-look lockbox evaluation.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_model(
    samples: &[Sample],
    base_names: &[&str],
    base_constraints: &[SignConstraint],
    full_names: &[&str],
    full_constraints: &[SignConstraint],
    cfg: &EvalConfig,
    open_lockbox: bool,
) -> EvaluationReport {
    let mut sorted: Vec<&Sample> = samples.iter().collect();
    sorted.sort_by(|a, b| {
        a.known_on
            .cmp(&b.known_on)
            .then_with(|| a.case_ref.cmp(&b.case_ref))
    });

    let purge_gap = cfg.horizon_days.max(0) + cfg.embargo_days.max(0);
    let mut folds = Vec::new();
    let mut wf_ys = Vec::new();
    let mut wf_pm = Vec::new();
    let mut wf_pb = Vec::new();
    let mut wf_months = Vec::new();
    let mut wf_companies = Vec::new();
    let mut predictions = Vec::new();

    for &year in &cfg.walkforward_years {
        let test_start = format!("{year:04}-01-01");
        let test_end = format!("{year:04}-12-31");
        let train_cutoff = add_days_ymd(&test_start, -(purge_gap + 1));

        let train: Vec<&Sample> = sorted
            .iter()
            .copied()
            .filter(|s| s.known_on <= train_cutoff)
            .collect();
        let test: Vec<&Sample> = sorted
            .iter()
            .copied()
            .filter(|s| s.known_on >= test_start && s.known_on <= test_end)
            .collect();
        if train.len() < 20 || test.is_empty() {
            continue;
        }

        let (base_m, base_cal) =
            fit_calibrated(&train, base_names, base_constraints, false, cfg.calibration);
        let (full_m, full_cal) =
            fit_calibrated(&train, full_names, full_constraints, true, cfg.calibration);
        let base_rate = train.iter().filter(|s| s.y).count() as f64 / train.len().max(1) as f64;

        let mut f_ys = Vec::with_capacity(test.len());
        let mut f_pm = Vec::with_capacity(test.len());
        let mut f_pb = Vec::with_capacity(test.len());
        for s in &test {
            let pb = base_cal.apply(base_m.predict_logit(&s.base_features));
            let pm = full_cal.apply(full_m.predict_logit(&s.full_features));
            f_ys.push(s.y);
            f_pb.push(pb);
            f_pm.push(pm);
            wf_ys.push(s.y);
            wf_pb.push(pb);
            wf_pm.push(pm);
            wf_months.push(s.month.clone());
            wf_companies.push(s.issuer_cik);

            let (ci_low, ci_high) = prob_interval(pm, train.len() / 10);
            predictions.push(CasePrediction {
                case_ref: s.case_ref.clone(),
                issuer_cik: s.issuer_cik,
                known_on: s.known_on.clone(),
                split: format!("wf_{year}"),
                prob: pm,
                base_prob: pb,
                ci_low,
                ci_high,
                base_rate,
                similar_n: train.len(),
                receipts: full_m.contributions(&s.full_features),
            });
        }

        let ll_b = log_loss(&f_ys, &f_pb);
        let ll_m = log_loss(&f_ys, &f_pm);
        let br_b = brier_score(&f_ys, &f_pb);
        let br_m = brier_score(&f_ys, &f_pm);
        let (ece, _) = ece_and_reliability(&f_ys, &f_pm, 10);
        folds.push(FoldResult {
            year,
            train_n: train.len(),
            test_n: test.len(),
            positives: f_ys.iter().filter(|&&y| y).count(),
            ll_baseline: ll_b,
            ll_model: ll_m,
            ll_skill: log_loss_skill(ll_m, ll_b),
            brier_skill: brier_skill(br_m, br_b),
            roc_auc: roc_auc(&f_ys, &f_pm),
            ece,
        });
    }

    let seed = fnv1a_64(&cfg.model_id);
    let pooled_walkforward = two_way_bootstrap_skill(
        &wf_ys,
        &wf_pm,
        &wf_pb,
        &wf_months,
        &wf_companies,
        cfg.k_comparisons,
        cfg.bootstrap_draws,
        seed,
    );
    let positive_folds = folds.iter().filter(|f| f.ll_skill > 0.0).count();
    let total_folds = folds.len();

    // Train final model strictly on pre-lockbox data (purged + embargoed).
    let pre_lockbox_cutoff = add_days_ymd(&cfg.lockbox_start, -(purge_gap + 1));
    let pre_lockbox_train: Vec<&Sample> = sorted
        .iter()
        .copied()
        .filter(|s| s.known_on <= pre_lockbox_cutoff)
        .collect();
    let (final_baseline, base_cal) = fit_calibrated(
        &pre_lockbox_train,
        base_names,
        base_constraints,
        false,
        cfg.calibration,
    );
    let (final_model, calibrator) = fit_calibrated(
        &pre_lockbox_train,
        full_names,
        full_constraints,
        true,
        cfg.calibration,
    );

    let mut lockbox_summary = None;
    let (wf_ece, mut reliability) = ece_and_reliability(&wf_ys, &wf_pm, 10);
    let lockbox_withheld = if open_lockbox {
        cfg.lockbox_gate
            .and_then(|g| g.check(positive_folds, total_folds, wf_ece))
    } else {
        None
    };
    let open_lockbox = open_lockbox && lockbox_withheld.is_none();

    if open_lockbox {
        let lb_test: Vec<&Sample> = sorted
            .iter()
            .copied()
            .filter(|s| s.known_on >= cfg.lockbox_start && s.known_on <= cfg.lockbox_end)
            .collect();
        if !lb_test.is_empty() && pre_lockbox_train.len() >= 20 {
            let base_rate = pre_lockbox_train.iter().filter(|s| s.y).count() as f64
                / pre_lockbox_train.len().max(1) as f64;
            let mut lb_ys = Vec::with_capacity(lb_test.len());
            let mut lb_pm = Vec::with_capacity(lb_test.len());
            let mut lb_pb = Vec::with_capacity(lb_test.len());
            let mut lb_months = Vec::with_capacity(lb_test.len());
            let mut lb_companies = Vec::with_capacity(lb_test.len());

            for s in &lb_test {
                let pb = base_cal.apply(final_baseline.predict_logit(&s.base_features));
                let pm = calibrator.apply(final_model.predict_logit(&s.full_features));
                lb_ys.push(s.y);
                lb_pb.push(pb);
                lb_pm.push(pm);
                lb_months.push(s.month.clone());
                lb_companies.push(s.issuer_cik);

                let (ci_low, ci_high) = prob_interval(pm, pre_lockbox_train.len() / 10);
                predictions.push(CasePrediction {
                    case_ref: s.case_ref.clone(),
                    issuer_cik: s.issuer_cik,
                    known_on: s.known_on.clone(),
                    split: "lockbox".to_string(),
                    prob: pm,
                    base_prob: pb,
                    ci_low,
                    ci_high,
                    base_rate,
                    similar_n: pre_lockbox_train.len(),
                    receipts: final_model.contributions(&s.full_features),
                });
            }

            let (_, lb_rel) = ece_and_reliability(&lb_ys, &lb_pm, 10);
            reliability = lb_rel;
            lockbox_summary = Some(two_way_bootstrap_skill(
                &lb_ys,
                &lb_pm,
                &lb_pb,
                &lb_months,
                &lb_companies,
                cfg.k_comparisons,
                cfg.bootstrap_draws,
                seed ^ 0x517c_c1b7_2722_0a95,
            ));
        }
    }

    // Decide Verdict according to `model_method@1`.
    let verdict = decide_verdict(cfg, positive_folds, total_folds, lockbox_summary.as_ref());

    let actually_opened = lockbox_summary.is_some();
    EvaluationReport {
        folds,
        positive_folds,
        total_folds,
        pooled_walkforward,
        lockbox: lockbox_summary,
        reliability,
        verdict,
        lockbox_opened: actually_opened,
        lockbox_withheld,
        survivors_only: cfg.survivors_only,
        final_model,
        final_baseline,
        calibrator,
        base_calibrator: base_cal,
        predictions,
    }
}

fn decide_verdict(
    cfg: &EvalConfig,
    positive_folds: usize,
    total_folds: usize,
    lockbox: Option<&SkillSummary>,
) -> Verdict {
    // Walk-forward alone can never pass (must stay NotShown until lockbox is opened).
    let Some(lb) = lockbox else {
        return Verdict::NotShown;
    };
    let kill_fold_cap = total_folds / 2; // e.g., <= 3/6 for 6 folds
    let ci_pos = lb.skill_ci_low.is_some_and(|lo| lo > 0.0);
    if lb.ll_skill < cfg.kill_below_skill || !ci_pos || positive_folds <= kill_fold_cap {
        return Verdict::Kill;
    }
    // Track 2 on Stooq (`survivors_only`) cannot be promoted to Pass.
    if cfg.survivors_only {
        return Verdict::NotShown;
    }
    if lb.ll_skill >= cfg.pass_min_skill
        && ci_pos
        && positive_folds >= cfg.min_positive_folds
        && lb.ece <= cfg.max_ece
    {
        Verdict::Pass
    } else {
        Verdict::NotShown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logistic::sigmoid;

    #[test]
    fn add_days_handles_leap_years_and_rollovers() {
        assert_eq!(add_days_ymd("2024-02-28", 1), "2024-02-29");
        assert_eq!(add_days_ymd("2024-03-01", -1), "2024-02-29");
        assert_eq!(add_days_ymd("2025-01-01", -61), "2024-11-01");
    }

    #[test]
    fn live_scorecard_flags_two_bad_quarters_or_high_ece() {
        let ok = vec![
            LiveQuarter {
                quarter: "2026Q1".into(),
                ll_model: 0.40,
                ll_baseline: 0.45,
                ece: 0.02,
                n: 100,
            },
            LiveQuarter {
                quarter: "2026Q2".into(),
                ll_model: 0.46,
                ll_baseline: 0.45,
                ece: 0.02,
                n: 100,
            },
        ];
        assert!(!live_scorecard_no_edge(&ok, 0.03));
        assert!(live_scorecard_no_edge(&ok, 0.07));
        let bad = vec![
            LiveQuarter {
                quarter: "2026Q1".into(),
                ll_model: 0.46,
                ll_baseline: 0.45,
                ece: 0.02,
                n: 100,
            },
            LiveQuarter {
                quarter: "2026Q2".into(),
                ll_model: 0.47,
                ll_baseline: 0.45,
                ece: 0.02,
                n: 100,
            },
        ];
        assert!(live_scorecard_no_edge(&bad, 0.02));
    }

    #[test]
    fn walkforward_and_lockbox_pass_on_true_signal_and_kill_on_noise() {
        let mut s: u64 = 0xfeed_face_cafe_babe;
        let mut next_u = || {
            s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) as f64) / (u64::MAX as f64)
        };

        let mut samples = Vec::new();
        let mut noise_samples = Vec::new();
        for year in 2017..=2025 {
            for m in 1..=12 {
                for k in 0..25 {
                    let b = (next_u() - 0.5) * 2.0;
                    let sig = (next_u() - 0.5) * 3.0;
                    let p_true = sigmoid(-0.4 + 0.3 * b + 1.1 * sig);
                    let y = next_u() < p_true;
                    let p_noise = sigmoid(-0.4 + 0.3 * b);
                    let y_noise = next_u() < p_noise;
                    let day = (k % 28) + 1;
                    let known_on = format!("{year:04}-{m:02}-{day:02}");
                    let month = format!("{year:04}-{m:02}");
                    let cik = ((year * 31 + m * 7 + k) % 45) as i64 + 1;
                    samples.push(Sample {
                        case_ref: format!("s|{year}|{m}|{k}"),
                        issuer_cik: cik,
                        known_on: known_on.clone(),
                        month: month.clone(),
                        y,
                        base_features: vec![b],
                        full_features: vec![b, sig],
                    });
                    noise_samples.push(Sample {
                        case_ref: format!("n|{year}|{m}|{k}"),
                        issuer_cik: cik,
                        known_on,
                        month,
                        y: y_noise,
                        base_features: vec![b],
                        full_features: vec![b, sig],
                    });
                }
            }
        }

        let cfg = EvalConfig {
            model_id: "test.model@1".into(),
            calibration: CalibrationKind::Platt,
            lockbox_gate: None,
            horizon_days: 30,
            embargo_days: 30,
            walkforward_years: vec![2019, 2020, 2021, 2022, 2023, 2024],
            lockbox_start: "2025-01-01".into(),
            lockbox_end: "2025-12-31".into(),
            k_comparisons: 1,
            pass_min_skill: 0.02,
            kill_below_skill: 0.01,
            min_positive_folds: 5,
            max_ece: 0.10,
            survivors_only: false,
            bootstrap_draws: 200,
        };

        // Without opening lockbox -> NotShown
        let wf_only = evaluate_model(
            &samples,
            &["base"],
            &[SignConstraint::Any],
            &["base", "sig"],
            &[SignConstraint::Any, SignConstraint::NonNegative],
            &cfg,
            false,
        );
        assert_eq!(wf_only.verdict, Verdict::NotShown);
        assert_eq!(wf_only.positive_folds, 6);

        // With lockbox opened -> Pass
        let passed = evaluate_model(
            &samples,
            &["base"],
            &[SignConstraint::Any],
            &["base", "sig"],
            &[SignConstraint::Any, SignConstraint::NonNegative],
            &cfg,
            true,
        );
        assert_eq!(
            passed.verdict,
            Verdict::Pass,
            "lockbox={:?} pos_folds={}/{} model_w={:?} cal={:?}",
            passed.lockbox,
            passed.positive_folds,
            passed.total_folds,
            passed.final_model.weights,
            passed.calibrator
        );
        assert!(passed.lockbox.as_ref().unwrap().ll_skill > 0.05);

        // The same signal under isotonic calibration (`model_method@2`) also passes.
        let iso_cfg = EvalConfig {
            calibration: CalibrationKind::Isotonic,
            ..cfg.clone()
        };
        let iso = evaluate_model(
            &samples,
            &["base"],
            &[SignConstraint::Any],
            &["base", "sig"],
            &[SignConstraint::Any, SignConstraint::NonNegative],
            &iso_cfg,
            true,
        );
        assert_eq!(iso.verdict, Verdict::Pass, "isotonic: {:?}", iso.lockbox);
        assert!(matches!(iso.calibrator, Calibrator::Isotonic(ref c) if !c.blocks.is_empty()));

        // A pre-registered gate the walk-forward result does not meet keeps the lockbox
        // closed even when the run asks for it; one it meets opens it.
        let strict = EvalConfig {
            lockbox_gate: Some(LockboxGate {
                min_positive_folds: 6,
                max_pooled_ece: 0.0,
            }),
            ..iso_cfg.clone()
        };
        let held = evaluate_model(
            &samples,
            &["base"],
            &[SignConstraint::Any],
            &["base", "sig"],
            &[SignConstraint::Any, SignConstraint::NonNegative],
            &strict,
            true,
        );
        assert!(!held.lockbox_opened && held.lockbox.is_none());
        assert_eq!(held.verdict, Verdict::NotShown);
        assert!(held.lockbox_withheld.as_deref().unwrap().contains("ECE"));
        assert!(!held.predictions.iter().any(|p| p.split == "lockbox"));
        let loose = EvalConfig {
            lockbox_gate: Some(LockboxGate {
                min_positive_folds: 5,
                max_pooled_ece: 1.0,
            }),
            ..iso_cfg
        };
        let opened = evaluate_model(
            &samples,
            &["base"],
            &[SignConstraint::Any],
            &["base", "sig"],
            &[SignConstraint::Any, SignConstraint::NonNegative],
            &loose,
            true,
        );
        assert!(opened.lockbox_opened && opened.lockbox_withheld.is_none());
        assert_eq!(opened.verdict, Verdict::Pass);

        // On pure noise -> Kill
        let killed = evaluate_model(
            &noise_samples,
            &["base"],
            &[SignConstraint::Any],
            &["base", "sig"],
            &[SignConstraint::Any, SignConstraint::NonNegative],
            &cfg,
            true,
        );
        assert_eq!(killed.verdict, Verdict::Kill);

        // Survivors-only caps Pass at NotShown
        let mut surv_cfg = cfg.clone();
        surv_cfg.survivors_only = true;
        let capped = evaluate_model(
            &samples,
            &["base"],
            &[SignConstraint::Any],
            &["base", "sig"],
            &[SignConstraint::Any, SignConstraint::NonNegative],
            &surv_cfg,
            true,
        );
        assert_eq!(capped.verdict, Verdict::NotShown);
    }
}
