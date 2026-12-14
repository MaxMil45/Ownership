//! Statistics for the lab: seeded random numbers, moving-block bootstrap,
//! normal distribution, Deflated Sharpe Ratio (Bailey and Lopez de Prado,
//! 2014), and small helpers.

/// SplitMix64: tiny, fast, good enough for resampling.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (n > 0), by rejection to avoid modulo bias.
    pub fn below(&mut self, n: usize) -> usize {
        assert!(n > 0);
        let n = n as u64;
        let zone = u64::MAX - (u64::MAX % n);
        loop {
            let x = self.next_u64();
            if x < zone {
                return (x % n) as usize;
            }
        }
    }

    /// Uniform in `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Standard normal (Box-Muller).
    pub fn normal(&mut self) -> f64 {
        let u1 = self.unit().max(1e-300);
        let u2 = self.unit();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

pub fn mean(x: &[f64]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    x.iter().sum::<f64>() / x.len() as f64
}

/// Sample standard deviation (n - 1).
pub fn stdev(x: &[f64]) -> f64 {
    if x.len() < 2 {
        return 0.0;
    }
    let m = mean(x);
    (x.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / (x.len() - 1) as f64).sqrt()
}

/// Population skewness and (non-excess) kurtosis.
pub fn skew_kurtosis(x: &[f64]) -> (f64, f64) {
    let n = x.len() as f64;
    if x.len() < 3 {
        return (0.0, 3.0);
    }
    let m = mean(x);
    let m2 = x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / n;
    if m2 <= 0.0 {
        return (0.0, 3.0);
    }
    let m3 = x.iter().map(|v| (v - m).powi(3)).sum::<f64>() / n;
    let m4 = x.iter().map(|v| (v - m).powi(4)).sum::<f64>() / n;
    (m3 / m2.powf(1.5), m4 / (m2 * m2))
}

/// Linear-interpolated quantile of `x` (need not be sorted), `q` in 0..=1.
pub fn quantile(x: &[f64], q: f64) -> f64 {
    if x.is_empty() {
        return f64::NAN;
    }
    let mut v: Vec<f64> = x.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let pos = q.clamp(0.0, 1.0) * (v.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    v[lo] + (v[hi] - v[lo]) * (pos - lo as f64)
}

pub fn median(x: &[f64]) -> f64 {
    quantile(x, 0.5)
}

/// Standard normal CDF. erf comes from the series
/// `erf(z) = 2/sqrt(pi) e^(-z^2) sum 2^n z^(2n+1) / (1 3 5 ... (2n+1))`,
/// whose terms are all positive (no cancellation); accurate to about 1e-14.
pub fn norm_cdf(x: f64) -> f64 {
    if x < -8.5 {
        return 0.0;
    }
    if x > 8.5 {
        return 1.0;
    }
    let z = (x / std::f64::consts::SQRT_2).abs();
    let mut term = z;
    let mut sum = z;
    let mut n = 0.0;
    while term > 1e-17 * sum {
        n += 1.0;
        term *= 2.0 * z * z / (2.0 * n + 1.0);
        sum += term;
        if n > 500.0 {
            break;
        }
    }
    let erf = 2.0 / std::f64::consts::PI.sqrt() * (-z * z).exp() * sum;
    let erf = erf.min(1.0);
    if x >= 0.0 {
        0.5 * (1.0 + erf)
    } else {
        0.5 * (1.0 - erf)
    }
}

/// Inverse of the standard normal CDF (Acklam's rational approximation, then
/// one Halley step against `norm_cdf`).
pub fn norm_inv(p: f64) -> f64 {
    assert!(p > 0.0 && p < 1.0);
    const A: [f64; 6] = [
        -3.969_683_028_665_376e1,
        2.209_460_984_245_205e2,
        -2.759_285_104_469_687e2,
        1.383_577_518_672_69e2,
        -3.066_479_806_614_716e1,
        2.506_628_277_459_239,
    ];
    const B: [f64; 5] = [
        -5.447_609_879_822_406e1,
        1.615_858_368_580_409e2,
        -1.556_989_798_598_866e2,
        6.680_131_188_771_972e1,
        -1.328_068_155_288_572e1,
    ];
    const C: [f64; 6] = [
        -7.784_894_002_430_293e-3,
        -3.223_964_580_411_365e-1,
        -2.400_758_277_161_838,
        -2.549_732_539_343_734,
        4.374_664_141_464_968,
        2.938_163_982_698_783,
    ];
    const D: [f64; 4] = [
        7.784_695_709_041_462e-3,
        3.224_671_290_700_398e-1,
        2.445_134_137_142_996,
        3.754_408_661_907_416,
    ];
    let plow = 0.02425;
    let x = if p < plow {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= 1.0 - plow {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    };
    // One refinement step.
    let e = norm_cdf(x) - p;
    let u = e * (2.0 * std::f64::consts::PI).sqrt() * (x * x / 2.0).exp();
    x - u / (1.0 + x * u / 2.0)
}

/// Result of a moving-block bootstrap of a mean.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Boot {
    pub mean: f64,
    pub lo: f64,
    pub hi: f64,
}

/// Circular moving-block bootstrap of the mean of `x`: `draws` resamples of
/// the same length from blocks of `block` consecutive values. Returns the
/// sample mean and the 2.5% / 97.5% quantiles of the resampled means.
pub fn block_bootstrap_mean(x: &[f64], block: usize, draws: usize, seed: u64) -> Boot {
    let n = x.len();
    if n == 0 {
        return Boot {
            mean: f64::NAN,
            lo: f64::NAN,
            hi: f64::NAN,
        };
    }
    let block = block.clamp(1, n);
    let mut rng = Rng::new(seed);
    let mut means = Vec::with_capacity(draws);
    for _ in 0..draws {
        let mut sum = 0.0;
        let mut count = 0usize;
        while count < n {
            let start = rng.below(n);
            for k in 0..block {
                if count == n {
                    break;
                }
                sum += x[(start + k) % n];
                count += 1;
            }
        }
        means.push(sum / n as f64);
    }
    Boot {
        mean: mean(x),
        lo: quantile(&means, 0.025),
        hi: quantile(&means, 0.975),
    }
}

/// Euler-Mascheroni constant.
const GAMMA: f64 = 0.577_215_664_901_532_9;

/// What the user has tried so far, for the deflated Sharpe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrialStats {
    /// Distinct strategies backtested on the development window (>= 1).
    pub n: usize,
    /// Variance of the (per-period) Sharpe ratios across those trials.
    pub sr_variance: f64,
}

/// Expected maximum Sharpe of `n` unskilled trials with Sharpe variance `v`.
pub fn expected_max_sharpe(n: usize, v: f64) -> f64 {
    if n <= 1 || v <= 0.0 {
        return 0.0;
    }
    let n = n as f64;
    v.sqrt()
        * ((1.0 - GAMMA) * norm_inv(1.0 - 1.0 / n)
            + GAMMA * norm_inv(1.0 - 1.0 / (n * std::f64::consts::E)))
}

/// Probabilistic Sharpe ratio: the probability that the true per-period
/// Sharpe exceeds `benchmark`, given the observed `sr` over `t` periods with
/// the returns' skewness and (non-excess) kurtosis.
pub fn probabilistic_sharpe(sr: f64, benchmark: f64, t: usize, skew: f64, kurt: f64) -> f64 {
    if t < 3 {
        return f64::NAN;
    }
    let denom = 1.0 - skew * sr + (kurt - 1.0) / 4.0 * sr * sr;
    if denom <= 0.0 {
        return f64::NAN;
    }
    norm_cdf((sr - benchmark) * ((t - 1) as f64).sqrt() / denom.sqrt())
}

/// Deflated Sharpe ratio: the probabilistic Sharpe against the expected
/// maximum of the user's trials.
pub fn deflated_sharpe(sr: f64, t: usize, skew: f64, kurt: f64, trials: TrialStats) -> f64 {
    let sr0 = expected_max_sharpe(trials.n, trials.sr_variance);
    probabilistic_sharpe(sr, sr0, t, skew, kurt)
}

pub fn max_drawdown(equity: &[f64]) -> f64 {
    let mut peak = f64::MIN;
    let mut worst = 0.0f64;
    for &e in equity {
        if e > peak {
            peak = e;
        }
        if peak > 0.0 {
            worst = worst.min(e / peak - 1.0);
        }
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_functions_match_known_values() {
        assert!((norm_cdf(0.0) - 0.5).abs() < 1e-7);
        assert!((norm_cdf(1.96) - 0.975_002_1).abs() < 1e-6);
        assert!((norm_cdf(-1.0) - 0.158_655_3).abs() < 1e-6);
        assert!((norm_inv(0.975) - 1.959_964).abs() < 1e-6);
        assert!((norm_inv(0.5)).abs() < 1e-9);
        assert!((norm_inv(0.001) + 3.090_232).abs() < 1e-5);
        for p in [0.01, 0.2, 0.5, 0.8, 0.99] {
            assert!((norm_cdf(norm_inv(p)) - p).abs() < 1e-6);
        }
    }

    #[test]
    fn deflated_sharpe_matches_a_hand_computation() {
        // One trial: the benchmark is 0, so DSR = PSR(0).
        let (sr, t, skew, kurt) = (0.2, 36, -0.5, 4.0);
        let denom: f64 = 1.0 - skew * sr + (kurt - 1.0) / 4.0 * sr * sr;
        let expected = norm_cdf(sr * ((t - 1) as f64).sqrt() / denom.sqrt());
        let got = deflated_sharpe(
            sr,
            t,
            skew,
            kurt,
            TrialStats {
                n: 1,
                sr_variance: 0.0,
            },
        );
        assert!((got - expected).abs() < 1e-12);
        // Many trials raise the bar: lower probability.
        let many = deflated_sharpe(
            sr,
            t,
            skew,
            kurt,
            TrialStats {
                n: 100,
                sr_variance: 0.01,
            },
        );
        assert!(many < got);
        // Bailey and Lopez de Prado: E[max] with N=100, V=0.01 is about 0.25.
        let e = expected_max_sharpe(100, 0.01);
        assert!((e - 0.2531).abs() < 0.002, "{e}");
    }

    #[test]
    fn bootstrap_is_seeded_and_centred() {
        let x: Vec<f64> = (0..60)
            .map(|i| if i % 2 == 0 { 0.01 } else { -0.005 })
            .collect();
        let a = block_bootstrap_mean(&x, 6, 500, 7);
        let b = block_bootstrap_mean(&x, 6, 500, 7);
        assert_eq!(a, b);
        assert!(a.lo <= a.mean && a.mean <= a.hi);
        let zero: Vec<f64> = vec![0.0; 24];
        let z = block_bootstrap_mean(&zero, 6, 100, 1);
        assert_eq!((z.lo, z.hi), (0.0, 0.0));
    }

    #[test]
    fn rng_is_uniform_enough() {
        let mut r = Rng::new(42);
        let mut counts = [0usize; 10];
        for _ in 0..100_000 {
            counts[r.below(10)] += 1;
        }
        for c in counts {
            assert!((9_500..10_500).contains(&c), "{c}");
        }
        let draws: Vec<f64> = (0..50_000).map(|_| r.normal()).collect();
        assert!(mean(&draws).abs() < 0.02);
        assert!((stdev(&draws) - 1.0).abs() < 0.02);
    }

    #[test]
    fn drawdown_and_quantiles() {
        assert!((max_drawdown(&[1.0, 1.2, 0.9, 1.1]) - (0.9 / 1.2 - 1.0)).abs() < 1e-12);
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 4.0, 5.0], 0.5), 3.0);
        assert_eq!(quantile(&[1.0, 2.0], 0.5), 1.5);
    }
}
