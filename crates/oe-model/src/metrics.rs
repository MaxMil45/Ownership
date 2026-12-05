//! Proper scoring rules, calibration curves, and two-way `(month × company)`
//! bootstrap uncertainty (`model_method@1`).

use std::collections::HashMap;

pub const PROB_EPS: f64 = 1e-6;

/// Mean binary log loss (nats).
pub fn log_loss(ys: &[bool], ps: &[f64]) -> f64 {
    assert_eq!(ys.len(), ps.len());
    if ys.is_empty() {
        return 0.0;
    }
    let sum: f64 = ys
        .iter()
        .zip(ps.iter())
        .map(|(&y, &p)| {
            let q = p.clamp(PROB_EPS, 1.0 - PROB_EPS);
            if y {
                -q.ln()
            } else {
                -(1.0 - q).ln()
            }
        })
        .sum();
    sum / ys.len() as f64
}

/// Relative log-loss skill `1 - LL_model / LL_baseline` (`model_method@1`).
/// Positive means the model improves on the baseline.
pub fn log_loss_skill(ll_model: f64, ll_baseline: f64) -> f64 {
    if ll_baseline <= 1e-12 {
        0.0
    } else {
        1.0 - (ll_model / ll_baseline)
    }
}

/// Mean Brier score.
pub fn brier_score(ys: &[bool], ps: &[f64]) -> f64 {
    assert_eq!(ys.len(), ps.len());
    if ys.is_empty() {
        return 0.0;
    }
    let sum: f64 = ys
        .iter()
        .zip(ps.iter())
        .map(|(&y, &p)| {
            let d = p.clamp(0.0, 1.0) - if y { 1.0 } else { 0.0 };
            d * d
        })
        .sum();
    sum / ys.len() as f64
}

/// Brier skill score `1 - Brier_model / Brier_baseline`.
pub fn brier_skill(brier_model: f64, brier_baseline: f64) -> f64 {
    if brier_baseline <= 1e-12 {
        0.0
    } else {
        1.0 - (brier_model / brier_baseline)
    }
}

/// Rank-based ROC AUC handling ties with midranks. Returns `None` if all labels
/// are identical.
pub fn roc_auc(ys: &[bool], ps: &[f64]) -> Option<f64> {
    assert_eq!(ys.len(), ps.len());
    let n_pos = ys.iter().filter(|&&y| y).count();
    let n_neg = ys.len() - n_pos;
    if n_pos == 0 || n_neg == 0 {
        return None;
    }
    let mut order: Vec<usize> = (0..ys.len()).collect();
    order.sort_by(|&a, &b| ps[a].total_cmp(&ps[b]));
    let mut rank_sum_pos = 0.0;
    let mut i = 0;
    while i < order.len() {
        let mut j = i + 1;
        while j < order.len() && (ps[order[j]] - ps[order[i]]).abs() == 0.0 {
            j += 1;
        }
        // 1-based midrank for [i, j)
        let midrank = (i + 1 + j) as f64 / 2.0;
        for &idx in &order[i..j] {
            if ys[idx] {
                rank_sum_pos += midrank;
            }
        }
        i = j;
    }
    let u = rank_sum_pos - (n_pos as f64 * (n_pos as f64 + 1.0) / 2.0);
    Some(u / (n_pos as f64 * n_neg as f64))
}

/// One equal-count reliability bin.
#[derive(Debug, Clone, PartialEq)]
pub struct ReliabilityBin {
    pub bin: usize,
    pub count: usize,
    pub mean_pred: f64,
    pub mean_obs: f64,
    pub min_pred: f64,
    pub max_pred: f64,
}

/// Expected Calibration Error (ECE) and equal-count reliability bins (default 10).
pub fn ece_and_reliability(ys: &[bool], ps: &[f64], num_bins: usize) -> (f64, Vec<ReliabilityBin>) {
    assert_eq!(ys.len(), ps.len());
    let n = ys.len();
    if n == 0 || num_bins == 0 {
        return (0.0, Vec::new());
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| ps[a].total_cmp(&ps[b]));
    let b_count = num_bins.min(n);
    let mut bins = Vec::with_capacity(b_count);
    let mut ece = 0.0;
    for b in 0..b_count {
        let lo = (b * n) / b_count;
        let hi = ((b + 1) * n) / b_count;
        if lo >= hi {
            continue;
        }
        let slice = &order[lo..hi];
        let count = slice.len();
        let mean_pred = slice.iter().map(|&i| ps[i]).sum::<f64>() / count as f64;
        let mean_obs = slice
            .iter()
            .map(|&i| if ys[i] { 1.0 } else { 0.0 })
            .sum::<f64>()
            / count as f64;
        let min_pred = ps[slice[0]];
        let max_pred = ps[*slice.last().unwrap()];
        ece += (count as f64 / n as f64) * (mean_obs - mean_pred).abs();
        bins.push(ReliabilityBin {
            bin: b + 1,
            count,
            mean_pred,
            mean_obs,
            min_pred,
            max_pred,
        });
    }
    (ece, bins)
}

/// Summary metrics + Bonferroni-adjusted two-way `(month × company)` bootstrap CI.
#[derive(Debug, Clone)]
pub struct SkillSummary {
    pub n: usize,
    pub positives: usize,
    pub months: usize,
    pub companies: usize,
    pub ll_baseline: f64,
    pub ll_model: f64,
    pub delta_ll: f64,
    pub ll_skill: f64,
    pub skill_ci_low: Option<f64>,
    pub skill_ci_high: Option<f64>,
    pub delta_ci_low: Option<f64>,
    pub delta_ci_high: Option<f64>,
    pub brier_baseline: f64,
    pub brier_model: f64,
    pub brier_skill: f64,
    pub roc_auc: Option<f64>,
    pub ece: f64,
}

/// Deterministic FNV-1a 64-bit hash used to seed bootstraps from `model_id`.
pub fn fnv1a_64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn index(&mut self, len: usize) -> usize {
        (self.next_u64() as usize) % len
    }
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * q.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Compute full proper-scoring summary and Bonferroni-adjusted two-way
/// `(month × company)` bootstrap CIs for `LL_skill` and `ΔLL`.
#[allow(clippy::too_many_arguments)]
pub fn two_way_bootstrap_skill(
    ys: &[bool],
    p_model: &[f64],
    p_base: &[f64],
    months: &[String],
    companies: &[i64],
    k_comparisons: usize,
    draws: usize,
    seed: u64,
) -> SkillSummary {
    let n = ys.len();
    assert_eq!(n, p_model.len());
    assert_eq!(n, p_base.len());
    assert_eq!(n, months.len());
    assert_eq!(n, companies.len());

    let positives = ys.iter().filter(|&&y| y).count();
    let ll_base = log_loss(ys, p_base);
    let ll_mod = log_loss(ys, p_model);
    let delta_ll = ll_base - ll_mod;
    let ll_sk = log_loss_skill(ll_mod, ll_base);
    let br_base = brier_score(ys, p_base);
    let br_mod = brier_score(ys, p_model);
    let br_sk = brier_skill(br_mod, br_base);
    let auc = roc_auc(ys, p_model);
    let (ece, _) = ece_and_reliability(ys, p_model, 10);

    // Map unique months and companies to dense indices.
    let mut m_map: HashMap<&str, usize> = HashMap::new();
    let mut c_map: HashMap<i64, usize> = HashMap::new();
    let mut m_idx = Vec::with_capacity(n);
    let mut c_idx = Vec::with_capacity(n);
    for (m, &c) in months.iter().zip(companies.iter()) {
        let next_m = m_map.len();
        let mi = *m_map.entry(m.as_str()).or_insert(next_m);
        let next_c = c_map.len();
        let ci = *c_map.entry(c).or_insert(next_c);
        m_idx.push(mi);
        c_idx.push(ci);
    }
    let n_months = m_map.len();
    let n_companies = c_map.len();

    // Per-observation log losses so each bootstrap draw is O(N) arithmetic.
    let loss_m: Vec<f64> = ys
        .iter()
        .zip(p_model.iter())
        .map(|(&y, &p)| {
            let q = p.clamp(PROB_EPS, 1.0 - PROB_EPS);
            if y {
                -q.ln()
            } else {
                -(1.0 - q).ln()
            }
        })
        .collect();
    let loss_b: Vec<f64> = ys
        .iter()
        .zip(p_base.iter())
        .map(|(&y, &p)| {
            let q = p.clamp(PROB_EPS, 1.0 - PROB_EPS);
            if y {
                -q.ln()
            } else {
                -(1.0 - q).ln()
            }
        })
        .collect();

    let (skill_ci_low, skill_ci_high, delta_ci_low, delta_ci_high) =
        if n >= 20 && n_months >= 2 && n_companies >= 10 && draws > 0 {
            let mut rng = SplitMix64(seed);
            let mut wm = vec![0u32; n_months];
            let mut wc = vec![0u32; n_companies];
            let mut skills = Vec::with_capacity(draws);
            let mut deltas = Vec::with_capacity(draws);
            for _ in 0..draws {
                wm.fill(0);
                wc.fill(0);
                for _ in 0..n_months {
                    wm[rng.index(n_months)] += 1;
                }
                for _ in 0..n_companies {
                    wc[rng.index(n_companies)] += 1;
                }
                let mut sum_w = 0.0;
                let mut sum_lm = 0.0;
                let mut sum_lb = 0.0;
                for i in 0..n {
                    let w = (wm[m_idx[i]] * wc[c_idx[i]]) as f64;
                    if w > 0.0 {
                        sum_w += w;
                        sum_lm += w * loss_m[i];
                        sum_lb += w * loss_b[i];
                    }
                }
                if sum_w > 0.0 {
                    let lm = sum_lm / sum_w;
                    let lb = sum_lb / sum_w;
                    skills.push(log_loss_skill(lm, lb));
                    deltas.push(lb - lm);
                }
            }
            if skills.is_empty() {
                (None, None, None, None)
            } else {
                skills.sort_by(f64::total_cmp);
                deltas.sort_by(f64::total_cmp);
                let k = k_comparisons.max(1) as f64;
                let alpha = (0.05 / k).clamp(1e-4, 0.25);
                (
                    Some(percentile(&skills, alpha / 2.0)),
                    Some(percentile(&skills, 1.0 - alpha / 2.0)),
                    Some(percentile(&deltas, alpha / 2.0)),
                    Some(percentile(&deltas, 1.0 - alpha / 2.0)),
                )
            }
        } else {
            (None, None, None, None)
        };

    SkillSummary {
        n,
        positives,
        months: n_months,
        companies: n_companies,
        ll_baseline: ll_base,
        ll_model: ll_mod,
        delta_ll,
        ll_skill: ll_sk,
        skill_ci_low,
        skill_ci_high,
        delta_ci_low,
        delta_ci_high,
        brier_baseline: br_base,
        brier_model: br_mod,
        brier_skill: br_sk,
        roc_auc: auc,
        ece,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_and_two_way_bootstrap_detect_real_skill() {
        let mut ys = Vec::new();
        let mut pm = Vec::new();
        let mut pb = Vec::new();
        let mut months = Vec::new();
        let mut companies = Vec::new();
        for i in 0..400 {
            let y = i % 3 == 0;
            ys.push(y);
            pb.push(0.33);
            pm.push(if y { 0.60 } else { 0.20 });
            months.push(format!("2024-{:02}", (i % 12) + 1));
            companies.push((i % 40) as i64 + 1);
        }
        let s = two_way_bootstrap_skill(&ys, &pm, &pb, &months, &companies, 1, 300, 42);
        assert!(s.ll_skill > 0.10, "skill={}", s.ll_skill);
        assert!(s.skill_ci_low.unwrap() > 0.05);
        assert!(s.roc_auc.unwrap() > 0.9);
        assert_eq!(s.months, 12);
        assert_eq!(s.companies, 40);
    }
}
