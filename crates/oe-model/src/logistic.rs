//! L2-regularised logistic regression fitted by coordinate descent with
//! optional per-feature sign constraints (ADR 0016 / `model_method@1`).

use crate::metrics::log_loss;

/// Allowed sign for a standardised feature weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignConstraint {
    Any,
    NonNegative,
    NonPositive,
}

impl SignConstraint {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::NonNegative => "non_negative",
            Self::NonPositive => "non_positive",
        }
    }

    #[inline]
    fn project(self, w: f64) -> f64 {
        match self {
            Self::Any => w,
            Self::NonNegative => w.max(0.0),
            Self::NonPositive => w.min(0.0),
        }
    }
}

/// A fitted standardised logistic regression model.
#[derive(Debug, Clone)]
pub struct LogisticModel {
    pub feature_names: Vec<String>,
    pub intercept: f64,
    pub weights: Vec<f64>,
    pub means: Vec<f64>,
    pub stds: Vec<f64>,
    pub lambda: f64,
}

/// Numerically stable sigmoid.
#[inline]
pub fn sigmoid(z: f64) -> f64 {
    if z >= 0.0 {
        let e = (-z).exp();
        1.0 / (1.0 + e)
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

/// Numerically stable logit clamped to `[-13.8, 13.8]`.
#[inline]
pub fn logit(p: f64) -> f64 {
    let p = p.clamp(1e-6, 1.0 - 1e-6);
    (p / (1.0 - p)).ln()
}

impl LogisticModel {
    /// Constant base-rate fallback when training data is empty or degenerate.
    pub fn constant(names: &[&str], base_rate: f64) -> Self {
        let p = names.len();
        Self {
            feature_names: names.iter().map(|s| (*s).to_string()).collect(),
            intercept: logit(base_rate),
            weights: vec![0.0; p],
            means: vec![0.0; p],
            stds: vec![1.0; p],
            lambda: 1.0,
        }
    }

    /// Raw linear predictor `b + sum_j w_j * (x_j - mean_j) / std_j`.
    pub fn predict_logit(&self, x: &[f64]) -> f64 {
        let mut z = self.intercept;
        for j in 0..self.weights.len() {
            let v = x.get(j).copied().unwrap_or(0.0);
            let v = if v.is_finite() { v } else { self.means[j] };
            let std = self.stds[j];
            if std > 0.0 {
                z += self.weights[j] * ((v - self.means[j]) / std);
            }
        }
        z
    }

    /// Predicted probability `sigmoid(predict_logit(x))`.
    pub fn predict_proba(&self, x: &[f64]) -> f64 {
        sigmoid(self.predict_logit(x))
    }

    /// Per-feature log-odds contributions (`w_j * z_j`) for audit receipts.
    pub fn contributions(&self, x: &[f64]) -> Vec<(String, f64)> {
        let mut out = Vec::with_capacity(self.weights.len());
        for j in 0..self.weights.len() {
            let v = x.get(j).copied().unwrap_or(0.0);
            let v = if v.is_finite() { v } else { self.means[j] };
            let c = if self.stds[j] > 0.0 {
                self.weights[j] * ((v - self.means[j]) / self.stds[j])
            } else {
                0.0
            };
            out.push((self.feature_names[j].clone(), c));
        }
        out
    }
}

/// Default log-spaced L2 regularisation grid.
pub const DEFAULT_LAMBDAS: &[f64] = &[0.01, 0.1, 1.0, 5.0, 20.0, 100.0];

/// Fit L2-regularised logistic regression by coordinate descent, choosing
/// `lambda` on a chronological inner holdout (last 20% of the training rows)
/// when at least 40 rows are available.
pub fn fit_logistic(
    xs: &[Vec<f64>],
    ys: &[bool],
    names: &[&str],
    constraints: &[SignConstraint],
    lambdas: &[f64],
) -> LogisticModel {
    assert_eq!(xs.len(), ys.len());
    assert_eq!(names.len(), constraints.len());
    let n = xs.len();
    if n == 0 {
        return LogisticModel::constant(names, 0.5);
    }
    let pos = ys.iter().filter(|&&y| y).count();
    if pos == 0 || pos == n {
        let rate = (pos as f64 + 0.5) / (n as f64 + 1.0);
        return LogisticModel::constant(names, rate);
    }
    let grid = if lambdas.is_empty() {
        DEFAULT_LAMBDAS
    } else {
        lambdas
    };

    let best_lambda = if grid.len() == 1 || n < 40 {
        grid[grid.len() / 2]
    } else {
        let split = (n * 4) / 5;
        let val_pos = ys[split..].iter().filter(|&&y| y).count();
        let tr_pos = ys[..split].iter().filter(|&&y| y).count();
        if tr_pos == 0 || tr_pos == split || val_pos == 0 || val_pos == (n - split) {
            grid[grid.len() / 2]
        } else {
            let mut best_l = grid[0];
            let mut best_ll = f64::INFINITY;
            for &lam in grid {
                let m = fit_logistic_fixed(&xs[..split], &ys[..split], names, constraints, lam);
                let preds: Vec<f64> = xs[split..].iter().map(|x| m.predict_proba(x)).collect();
                let ll = log_loss(&ys[split..], &preds);
                if ll < best_ll {
                    best_ll = ll;
                    best_l = lam;
                }
            }
            best_l
        }
    };

    fit_logistic_fixed(xs, ys, names, constraints, best_lambda)
}

/// Fit L2-regularised logistic regression for a single fixed `lambda` via
/// coordinate descent with per-coordinate Newton steps and sign projection.
pub fn fit_logistic_fixed(
    xs: &[Vec<f64>],
    ys: &[bool],
    names: &[&str],
    constraints: &[SignConstraint],
    lambda: f64,
) -> LogisticModel {
    let n = xs.len();
    let p = names.len();
    let base_rate = ys.iter().filter(|&&y| y).count() as f64 / n.max(1) as f64;
    if n == 0 || p == 0 {
        return LogisticModel::constant(names, base_rate);
    }

    // Standardise features strictly within the provided training fold.
    let mut means = vec![0.0; p];
    let mut counts = vec![0usize; p];
    for row in xs {
        for j in 0..p {
            let v = row.get(j).copied().unwrap_or(f64::NAN);
            if v.is_finite() {
                means[j] += v;
                counts[j] += 1;
            }
        }
    }
    for j in 0..p {
        if counts[j] > 0 {
            means[j] /= counts[j] as f64;
        }
    }
    let mut stds = vec![0.0; p];
    for row in xs {
        for j in 0..p {
            let v = row.get(j).copied().unwrap_or(means[j]);
            let v = if v.is_finite() { v } else { means[j] };
            let d = v - means[j];
            stds[j] += d * d;
        }
    }
    for std in &mut stds {
        let s = (*std / n as f64).sqrt();
        *std = if s > 1e-12 { s } else { 0.0 };
    }

    // Column-major standardised matrix for cache-friendly coordinate updates.
    let mut cols: Vec<Vec<f64>> = vec![vec![0.0; n]; p];
    for (i, row) in xs.iter().enumerate() {
        for j in 0..p {
            if stds[j] > 0.0 {
                let v = row.get(j).copied().unwrap_or(means[j]);
                let v = if v.is_finite() { v } else { means[j] };
                cols[j][i] = (v - means[j]) / stds[j];
            }
        }
    }

    let y_num: Vec<f64> = ys.iter().map(|&b| if b { 1.0 } else { 0.0 }).collect();
    let mut intercept = logit(base_rate);
    let mut weights = vec![0.0; p];
    let mut eta = vec![intercept; n];

    // Coordinate descent over intercept + each feature weight.
    // Objective: sum_i [ ln(1 + exp(eta_i)) - y_i * eta_i ] + (lambda / 2) * sum_j w_j^2
    let lam = lambda.max(1e-6);
    const MAX_ITERS: usize = 200;
    const TOL: f64 = 1e-7;

    for _ in 0..MAX_ITERS {
        let mut max_step = 0.0_f64;

        // Intercept update (unpenalised).
        let mut g0 = 0.0;
        let mut h0 = 0.0;
        for i in 0..n {
            let pr = sigmoid(eta[i]);
            g0 += pr - y_num[i];
            h0 += (pr * (1.0 - pr)).max(1e-6);
        }
        let step0 = (-g0 / h0).clamp(-2.0, 2.0);
        if step0.abs() > 0.0 {
            intercept += step0;
            for e in &mut eta {
                *e += step0;
            }
            max_step = max_step.max(step0.abs());
        }

        // Feature coordinate updates with projection onto sign constraints.
        for j in 0..p {
            if stds[j] == 0.0 {
                continue;
            }
            let col = &cols[j];
            let w_old = weights[j];
            let mut gj = lam * w_old;
            let mut hj = lam;
            for i in 0..n {
                let z = col[i];
                if z == 0.0 {
                    continue;
                }
                let pr = sigmoid(eta[i]);
                gj += (pr - y_num[i]) * z;
                hj += (pr * (1.0 - pr)).max(1e-6) * z * z;
            }
            let raw_step = (-gj / hj).clamp(-2.0, 2.0);
            let w_new = constraints[j].project(w_old + raw_step);
            let delta = w_new - w_old;
            if delta.abs() > 0.0 {
                weights[j] = w_new;
                for i in 0..n {
                    eta[i] += delta * col[i];
                }
                max_step = max_step.max(delta.abs());
            }
        }

        if max_step < TOL {
            break;
        }
    }

    LogisticModel {
        feature_names: names.iter().map(|s| (*s).to_string()).collect(),
        intercept,
        weights,
        means,
        stds,
        lambda: lam,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinate_descent_recovers_signal_and_respects_sign_constraints() {
        // Synthetic dataset where x0 positively drives y, x1 negatively drives y.
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let mut s: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next_u = || {
            s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) as f64) / (u64::MAX as f64)
        };
        for _ in 0..600 {
            let x0 = (next_u() - 0.5) * 4.0;
            let x1 = (next_u() - 0.5) * 4.0;
            let p = sigmoid(-0.3 + 1.2 * x0 - 0.9 * x1);
            let y = next_u() < p;
            xs.push(vec![x0, x1]);
            ys.push(y);
        }

        let m = fit_logistic(
            &xs,
            &ys,
            &["pos_sig", "neg_sig"],
            &[SignConstraint::NonNegative, SignConstraint::NonPositive],
            DEFAULT_LAMBDAS,
        );
        assert!(m.weights[0] > 0.5, "w0={}", m.weights[0]);
        assert!(m.weights[1] < -0.3, "w1={}", m.weights[1]);

        // Now force NonNegative on the negatively correlated feature: weight MUST clamp to 0.0.
        let clamped = fit_logistic_fixed(
            &xs,
            &ys,
            &["pos_sig", "forced_nonneg"],
            &[SignConstraint::NonNegative, SignConstraint::NonNegative],
            1.0,
        );
        assert!(clamped.weights[0] > 0.5);
        assert_eq!(clamped.weights[1], 0.0);
    }
}
