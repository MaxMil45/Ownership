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

    #[test]
    fn empirical_bayes_shrinkage_behaves_monotonically() {
        let s1 = beta_binomial_shrink(1.0, 1.0, 0.2, 10.0);
        let s2 = beta_binomial_shrink(10.0, 10.0, 0.2, 10.0);
        assert!(s1 > 0.2 && s1 < s2 && s2 < 1.0);
        let n1 = normal_normal_shrink(0.5, 0.25, 0.0, 0.05);
        assert!(n1 > 0.0 && n1 < 0.15);
    }
}
