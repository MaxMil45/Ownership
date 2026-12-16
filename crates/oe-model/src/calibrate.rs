//! Calibration and empirical-Bayes shrinkage (`model_method@1`).

use crate::logistic::sigmoid;

/// Two-parameter Platt scaling (`sigmoid(a * raw_logit + b)`) fitted on
/// out-of-fold raw logits with light L2 shrinkage toward the identity `(1, 0)`.
#[derive(Debug, Clone, Copy)]
pub struct PlattCalibrator {
    pub a: f64,
    pub b: f64,
}

impl Default for PlattCalibrator {
    fn default() -> Self {
        Self { a: 1.0, b: 0.0 }
    }
}

impl PlattCalibrator {
    /// Fit Platt parameters on out-of-fold raw logits and binary outcomes.
    pub fn fit(raw_logits: &[f64], ys: &[bool]) -> Self {
        assert_eq!(raw_logits.len(), ys.len());
        let n = raw_logits.len();
        if n < 20 {
            return Self::default();
        }
        let pos = ys.iter().filter(|&&y| y).count();
        if pos == 0 || pos == n {
            return Self::default();
        }

        // Light L2 prior centred at (a = 1.0, b = 0.0) prevents overfitting.
        let reg = 0.5;
        let mut a = 1.0_f64;
        let mut b = 0.0_f64;
        for _ in 0..80 {
            let mut ga = reg * (a - 1.0);
            let mut gb = reg * b;
            let mut haa = reg;
            let mut hbb = reg;
            let mut hab = 0.0;
            for (&z, &y) in raw_logits.iter().zip(ys.iter()) {
                let p = sigmoid(a * z + b);
                let r = p - if y { 1.0 } else { 0.0 };
                let w = (p * (1.0 - p)).max(1e-6);
                ga += r * z;
                gb += r;
                haa += w * z * z;
                hbb += w;
                hab += w * z;
            }
            let det = haa * hbb - hab * hab;
            if det.abs() < 1e-12 {
                break;
            }
            let da = (-(hbb * ga - hab * gb) / det).clamp(-1.0, 1.0);
            let db = (-(-hab * ga + haa * gb) / det).clamp(-1.0, 1.0);
            a = (a + da).clamp(0.05, 5.0);
            b = (b + db).clamp(-5.0, 5.0);
            if da.abs() < 1e-7 && db.abs() < 1e-7 {
                break;
            }
        }
        Self { a, b }
    }

    /// Apply calibration to a raw model logit.
    #[inline]
    pub fn apply(&self, raw_logit: f64) -> f64 {
        sigmoid(self.a * raw_logit + self.b)
    }
}

/// Which calibration a method uses: Platt scaling (`model_method@1`) or
/// isotonic regression on out-of-fold logits (`model_method@2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CalibrationKind {
    #[default]
    Platt,
    Isotonic,
}

/// One isotonic block: its cases' mean raw logit, counts and probability.
#[derive(Debug, Clone, PartialEq)]
pub struct IsotonicBlock {
    pub mean_logit: f64,
    pub cases: usize,
    pub positives: usize,
    pub prob: f64,
}

/// Isotonic regression on raw logits (`model_method@2` §2): pool-adjacent-violators,
/// blocks merged up to `max(50, n / 100)` cases, block probability
/// `(positives + 0.5) / (cases + 1)`, linear interpolation in the logit between
/// block mean logits, flat beyond the ends. No blocks = identity (`sigmoid(z)`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IsotonicCalibrator {
    pub blocks: Vec<IsotonicBlock>,
    /// Blocks whose smoothed probability was raised to the block before it, so the
    /// map stays non-decreasing (only possible where raw rates are near 0 or 1).
    pub raised: usize,
}

/// Fewer out-of-fold cases than this: identity calibration (`model_method@2` §2).
pub const ISOTONIC_MIN_CASES: usize = 200;

impl IsotonicCalibrator {
    pub fn fit(raw_logits: &[f64], ys: &[bool]) -> Self {
        assert_eq!(raw_logits.len(), ys.len());
        // Drop non-finite logits so sorting and tie-grouping never spin on NaN.
        let mut order: Vec<usize> = (0..raw_logits.len())
            .filter(|&idx| raw_logits[idx].is_finite())
            .collect();
        let n = order.len();
        let pos = order.iter().filter(|&&idx| ys[idx]).count();
        if n < ISOTONIC_MIN_CASES || pos == 0 || pos == n {
            return Self::default();
        }
        order.sort_by(|&a, &b| raw_logits[a].total_cmp(&raw_logits[b]));

        // (sum of logits, cases, positives); ties of the logit start in one group.
        let mut stack: Vec<(f64, usize, usize)> = Vec::new();
        let mut i = 0;
        while i < n {
            let z = raw_logits[order[i]];
            let mut g = (0.0, 0usize, 0usize);
            while i < n && raw_logits[order[i]] == z {
                g.0 += z;
                g.1 += 1;
                g.2 += usize::from(ys[order[i]]);
                i += 1;
            }
            stack.push(g);
            // Pool while the block before is not below this one (non-decreasing rates).
            while stack.len() >= 2 {
                let b = stack[stack.len() - 1];
                let a = stack[stack.len() - 2];
                if a.2 as f64 * b.1 as f64 >= b.2 as f64 * a.1 as f64 {
                    stack.pop();
                    let last = stack.last_mut().unwrap();
                    *last = (a.0 + b.0, a.1 + b.1, a.2 + b.2);
                } else {
                    break;
                }
            }
        }

        // Merge, lowest first, until every block holds at least max(50, n / 100) cases.
        let min_cases = (n / 100).max(50);
        let mut merged: Vec<(f64, usize, usize)> = Vec::new();
        let mut acc: Option<(f64, usize, usize)> = None;
        for g in stack {
            let a = match acc {
                Some(a) => (a.0 + g.0, a.1 + g.1, a.2 + g.2),
                None => g,
            };
            if a.1 >= min_cases {
                merged.push(a);
                acc = None;
            } else {
                acc = Some(a);
            }
        }
        if let Some(a) = acc {
            match merged.last_mut() {
                Some(l) => *l = (l.0 + a.0, l.1 + a.1, l.2 + a.2),
                None => merged.push(a),
            }
        }

        let mut raised = 0;
        let mut blocks: Vec<IsotonicBlock> = Vec::with_capacity(merged.len());
        for (sum_z, cases, positives) in merged {
            let mut prob = (positives as f64 + 0.5) / (cases as f64 + 1.0);
            if let Some(prev) = blocks.last() {
                if prob < prev.prob {
                    prob = prev.prob;
                    raised += 1;
                }
            }
            blocks.push(IsotonicBlock {
                mean_logit: sum_z / cases as f64,
                cases,
                positives,
                prob,
            });
        }
        Self { blocks, raised }
    }

    pub fn apply(&self, raw_logit: f64) -> f64 {
        if !raw_logit.is_finite() {
            return if raw_logit.is_nan() {
                0.5
            } else if raw_logit.is_sign_positive() {
                self.blocks.last().map_or(1.0, |b| b.prob)
            } else {
                self.blocks.first().map_or(0.0, |b| b.prob)
            };
        }
        let b = &self.blocks;
        let (Some(first), Some(last)) = (b.first(), b.last()) else {
            return sigmoid(raw_logit);
        };
        if raw_logit <= first.mean_logit {
            return first.prob;
        }
        if raw_logit >= last.mean_logit {
            return last.prob;
        }
        // First block whose mean logit is above z; z lies between it and the one before.
        let hi = b.partition_point(|x| x.mean_logit <= raw_logit);
        if hi == 0 {
            return first.prob;
        }
        if hi >= b.len() {
            return last.prob;
        }
        let (lo, up) = (&b[hi - 1], &b[hi]);
        let span = up.mean_logit - lo.mean_logit;
        if !(span > 0.0 && span.is_finite()) {
            return lo.prob;
        }
        let t = (raw_logit - lo.mean_logit) / span;
        lo.prob + t * (up.prob - lo.prob)
    }
}

/// A fitted calibrator of either kind.
#[derive(Debug, Clone)]
pub enum Calibrator {
    Platt(PlattCalibrator),
    Isotonic(IsotonicCalibrator),
}

impl Default for Calibrator {
    fn default() -> Self {
        Self::Platt(PlattCalibrator::default())
    }
}

impl Calibrator {
    /// Fit the given kind on out-of-fold raw logits.
    pub fn fit(kind: CalibrationKind, raw_logits: &[f64], ys: &[bool]) -> Self {
        match kind {
            CalibrationKind::Platt => Self::Platt(PlattCalibrator::fit(raw_logits, ys)),
            CalibrationKind::Isotonic => Self::Isotonic(IsotonicCalibrator::fit(raw_logits, ys)),
        }
    }

    /// The identity of the given kind (too few cases to calibrate).
    pub fn identity(kind: CalibrationKind) -> Self {
        match kind {
            CalibrationKind::Platt => Self::Platt(PlattCalibrator::default()),
            CalibrationKind::Isotonic => Self::Isotonic(IsotonicCalibrator::default()),
        }
    }

    #[inline]
    pub fn apply(&self, raw_logit: f64) -> f64 {
        match self {
            Self::Platt(c) => c.apply(raw_logit),
            Self::Isotonic(c) => c.apply(raw_logit),
        }
    }
}

/// Beta-binomial empirical-Bayes posterior mean:
/// `(successes + prior_strength * prior_mean) / (trials + prior_strength)`.
pub fn beta_binomial_shrink(
    successes: f64,
    trials: f64,
    prior_mean: f64,
    prior_strength: f64,
) -> f64 {
    let denom = trials.max(0.0) + prior_strength.max(0.0);
    if denom <= 0.0 {
        return prior_mean.clamp(0.0, 1.0);
    }
    ((successes.max(0.0) + prior_strength.max(0.0) * prior_mean.clamp(0.0, 1.0)) / denom)
        .clamp(0.0, 1.0)
}

/// Normal-normal empirical-Bayes shrinkage toward `prior_mean`.
pub fn normal_normal_shrink(observed: f64, var_obs: f64, prior_mean: f64, prior_var: f64) -> f64 {
    if prior_var <= 0.0 {
        return prior_mean;
    }
    if var_obs <= 0.0 {
        return observed;
    }
    let w = prior_var / (prior_var + var_obs);
    w * observed + (1.0 - w) * prior_mean
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::log_loss;

    #[test]
    fn platt_scaling_fixes_overconfident_logits() {
        let mut logits = Vec::new();
        let mut ys = Vec::new();
        let mut s: u64 = 1234567;
        let mut next_u = || {
            s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) as f64) / (u64::MAX as f64)
        };
        for _ in 0..500 {
            let z_true = (next_u() - 0.5) * 2.0;
            let y = next_u() < sigmoid(z_true);
            // Overconfident model multiplies true logit by 3 and shifts by +0.8.
            logits.push(3.0 * z_true + 0.8);
            ys.push(y);
        }
        let raw_ps: Vec<f64> = logits.iter().map(|&z| sigmoid(z)).collect();
        let cal = PlattCalibrator::fit(&logits, &ys);
        let cal_ps: Vec<f64> = logits.iter().map(|&z| cal.apply(z)).collect();
        assert!(log_loss(&ys, &cal_ps) < log_loss(&ys, &raw_ps) - 0.1);
        assert!(cal.a < 0.6, "expected shrinkage a < 0.6, got {}", cal.a);
    }

    /// An S-shaped truth (too low in the middle, too high at the top), as in
    /// `insider.sale_follows_notice@1`: Platt cannot follow it, isotonic can.
    #[test]
    fn isotonic_follows_an_s_shaped_curve_that_platt_cannot() {
        use crate::metrics::ece_and_reliability;
        let mut s: u64 = 99;
        let mut next_u = || {
            s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) as f64) / (u64::MAX as f64)
        };
        let truth = |z: f64| {
            let p: f64 = sigmoid(z);
            (0.5 + (p - 0.5).signum() * (2.0 * (p - 0.5).abs()).powf(0.4) / 2.0).clamp(0.01, 0.97)
        };
        let mut logits = Vec::new();
        let mut ys = Vec::new();
        for _ in 0..20_000 {
            let z = (next_u() - 0.3) * 12.0;
            logits.push(z);
            ys.push(next_u() < truth(z));
        }
        let platt = PlattCalibrator::fit(&logits, &ys);
        let iso = IsotonicCalibrator::fit(&logits, &ys);
        let pp: Vec<f64> = logits.iter().map(|&z| platt.apply(z)).collect();
        let pi: Vec<f64> = logits.iter().map(|&z| iso.apply(z)).collect();
        let (ece_p, _) = ece_and_reliability(&ys, &pp, 10);
        let (ece_i, _) = ece_and_reliability(&ys, &pi, 10);
        assert!(ece_i < 0.01, "isotonic ECE {ece_i}");
        assert!(ece_p > 2.0 * ece_i, "platt {ece_p} vs isotonic {ece_i}");
        assert!(log_loss(&ys, &pi) < log_loss(&ys, &pp));
    }

    #[test]
    fn isotonic_blocks_are_large_enough_monotone_and_never_certain() {
        let mut logits = Vec::new();
        let mut ys = Vec::new();
        for i in 0..1_000 {
            let z = (i as f64 - 500.0) / 50.0;
            logits.push(z);
            // A violation at the bottom and certain outcomes at both ends.
            ys.push(if i < 100 { i % 2 == 0 } else { i >= 600 });
        }
        let c = IsotonicCalibrator::fit(&logits, &ys);
        assert!(c.blocks.len() >= 2);
        for b in &c.blocks {
            assert!(b.cases >= 50, "{b:?}");
            assert!(b.prob > 0.0 && b.prob < 1.0);
        }
        let mut prev = 0.0;
        for k in -700..700 {
            let p = c.apply(k as f64 / 50.0);
            assert!(p >= prev - 1e-12, "not monotone at {k}");
            prev = p;
        }
        assert_eq!(c.blocks.iter().map(|b| b.cases).sum::<usize>(), 1_000);
        // Too few cases, or one class only: identity.
        assert!(IsotonicCalibrator::fit(&logits[..150], &ys[..150])
            .blocks
            .is_empty());
        assert!(IsotonicCalibrator::fit(&logits[700..], &ys[700..])
            .blocks
            .is_empty());
        assert_eq!(IsotonicCalibrator::default().apply(0.0), 0.5);
    }

    /// Golden values shared with `research/tests/test_method.py`: the Python port of the
    /// calibrator (`oe_research.calibrate.Isotonic`) must give the same blocks.
    #[test]
    fn isotonic_golden_values_shared_with_the_python_port() {
        let n = 2000;
        let mut state: u64 = 7;
        let mut logits = Vec::new();
        let mut ys = Vec::new();
        for i in 0..n {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            let u = ((z ^ (z >> 31)) as f64) / (u64::MAX as f64);
            let x = (i as f64 - 1000.0) / 250.0;
            logits.push(x);
            ys.push(u < 1.0 / (1.0 + (-0.8 * x).exp()));
        }
        let c = IsotonicCalibrator::fit(&logits, &ys);
        let cases: Vec<usize> = c.blocks.iter().map(|b| b.cases).collect();
        assert_eq!(
            cases,
            [172, 190, 66, 71, 157, 107, 77, 91, 100, 121, 132, 92, 54, 230, 124, 161, 55]
        );
        let probs = [
            0.026011560694,
            0.075916230366,
            0.126865671642,
            0.159722222222,
            0.205696202532,
            0.300925925926,
            0.378205128205,
            0.440217391304,
            0.5,
            0.602459016393,
            0.68045112782,
            0.768817204301,
            0.809090909091,
            0.872294372294,
            0.924,
            0.978395061728,
            0.991071428571,
        ];
        let means = [
            -3.658, -2.934, -2.422, -2.148, -1.692, -1.164, -0.796, -0.46, -0.078, 0.364, 0.87,
            1.318, 1.61, 2.178, 2.886, 3.456, 3.888,
        ];
        for (b, (p, m)) in c.blocks.iter().zip(probs.iter().zip(means.iter())) {
            assert!((b.prob - p).abs() < 1e-11, "{b:?}");
            assert!((b.mean_logit - m).abs() < 1e-11, "{b:?}");
        }
        let applied = [
            (-5.0, 0.026011560694),
            (-1.234, 0.288300773203),
            (0.0, 0.518081002893),
            (0.77, 0.665037667063),
            (3.9, 0.991071428571),
        ];
        for (z, p) in applied {
            assert!((c.apply(z) - p).abs() < 1e-11, "{z}");
        }
    }

    #[test]
    fn empirical_bayes_shrinkage_behaves_monotonically() {
        let s1 = beta_binomial_shrink(1.0, 1.0, 0.2, 10.0);
        let s2 = beta_binomial_shrink(10.0, 10.0, 0.2, 10.0);
        assert!(s1 > 0.2 && s1 < s2 && s2 < 1.0);
        let n1 = normal_normal_shrink(0.5, 0.25, 0.0, 0.05);
        assert!(n1 > 0.0 && n1 < 0.15);
    }

    #[test]
    fn isotonic_handles_nan_without_spinning_or_panicking() {
        let mut logits = Vec::with_capacity(220);
        let mut ys = Vec::with_capacity(220);
        for i in 0..210 {
            logits.push((i as f64 - 105.0) / 30.0);
            ys.push(i >= 105);
        }
        logits.extend([f64::NAN, f64::INFINITY, f64::NEG_INFINITY]);
        ys.extend([true, false, true]);
        let cal = IsotonicCalibrator::fit(&logits, &ys);
        assert!(!cal.blocks.is_empty());
        assert!(cal.apply(f64::NAN).is_finite());
        assert!((0.0..=1.0).contains(&cal.apply(f64::INFINITY)));
        assert!((0.0..=1.0).contains(&cal.apply(f64::NEG_INFINITY)));
    }
}
