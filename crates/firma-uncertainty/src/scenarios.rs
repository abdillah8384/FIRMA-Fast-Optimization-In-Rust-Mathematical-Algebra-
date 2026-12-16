//! Stochastic Scenario Generation (Monte Carlo, Latin Hypercube, Empirical Bootstrap)
//! and Fast K-Medoids Scenario Reduction for Big-Data Stochastic Optimization.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistributionKind {
    Normal,
    LogNormal,
    Uniform,
    EmpiricalBootstrap,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioConfig {
    pub num_scenarios: usize,
    pub distribution: DistributionKind,
    /// Use Latin Hypercube Sampling (stratified) for lower variance than plain Monte Carlo.
    pub latin_hypercube: bool,
    pub seed: u64,
    /// Optional target reduced scenario count (if Some(k) < num_scenarios, runs K-Medoids reduction).
    pub reduce_to: Option<usize>,
}

impl Default for ScenarioConfig {
    fn default() -> Self {
        Self {
            num_scenarios: 200,
            distribution: DistributionKind::Normal,
            latin_hypercube: true,
            seed: 42,
            reduce_to: Some(20),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scenario {
    pub id: usize,
    pub probability: f64,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioSet {
    pub parameter_names: Vec<String>,
    pub scenarios: Vec<Scenario>,
    pub original_count: usize,
    pub reduced: bool,
}

/// Reproducible SplitMix64 PRNG (zero external dependencies).
pub struct ScenarioGenerator {
    state: u64,
}

impl ScenarioGenerator {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in (0, 1)
    pub fn next_f64(&mut self) -> f64 {
        let u = (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
        u.clamp(1e-12, 1.0 - 1e-12)
    }

    /// Standard Normal N(0, 1) via Box-Muller transform.
    pub fn next_normal(&mut self) -> f64 {
        let u1 = self.next_f64();
        let u2 = self.next_f64();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }

    fn shuffle(&mut self, slice: &mut [usize]) {
        for i in (1..slice.len()).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            slice.swap(i, j);
        }
    }
}

/// Acklam's rational approximation of the inverse standard normal CDF Φ⁻¹(p).
pub fn inverse_normal_cdf(p: f64) -> f64 {
    let p = p.clamp(1e-12, 1.0 - 1e-12);
    const A: [f64; 6] = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.383577518672690e+02,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    const P_LOW: f64 = 0.02425;
    const P_HIGH: f64 = 1.0 - P_LOW;

    if p < P_LOW {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= P_HIGH {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    }
}

/// Generates a `ScenarioSet` for parameters with nominal `means` and uncertainty `stds` (or half-widths).
pub fn generate_scenarios(
    parameter_names: Vec<String>,
    means: &[f64],
    stds: &[f64],
    empirical_samples: Option<&[Vec<f64>]>,
    cfg: &ScenarioConfig,
) -> ScenarioSet {
    let n = cfg.num_scenarios.max(1);
    let d = means.len().min(stds.len());
    let mut rng = ScenarioGenerator::new(cfg.seed);

    let mut matrix = vec![vec![0.0; d]; n];

    if cfg.distribution == DistributionKind::EmpiricalBootstrap {
        if let Some(hist) = empirical_samples {
            if !hist.is_empty() {
                for row in &mut matrix {
                    let pick = (rng.next_u64() as usize) % hist.len();
                    for j in 0..d {
                        row[j] = hist[pick].get(j).copied().unwrap_or(means[j]);
                    }
                }
            }
        }
    } else if cfg.latin_hypercube {
        for j in 0..d {
            let mut perm: Vec<usize> = (0..n).collect();
            rng.shuffle(&mut perm);
            for (i, &bucket) in perm.iter().enumerate() {
                let u = ((bucket as f64) + rng.next_f64()) / (n as f64);
                matrix[i][j] = map_quantile(u, means[j], stds[j], cfg.distribution);
            }
        }
    } else {
        for row in &mut matrix {
            for j in 0..d {
                let u = rng.next_f64();
                row[j] = map_quantile(u, means[j], stds[j], cfg.distribution);
            }
        }
    }

    let prob = 1.0 / n as f64;
    let scenarios: Vec<Scenario> = matrix
        .into_iter()
        .enumerate()
        .map(|(id, values)| Scenario {
            id,
            probability: prob,
            values,
        })
        .collect();

    let mut set = ScenarioSet {
        parameter_names,
        scenarios,
        original_count: n,
        reduced: false,
    };

    if let Some(k) = cfg.reduce_to {
        if k > 0 && k < set.scenarios.len() {
            set = reduce_scenarios_kmedoids(&set, k);
        }
    }
    set
}

fn map_quantile(u: f64, mean: f64, std: f64, dist: DistributionKind) -> f64 {
    match dist {
        DistributionKind::Normal => mean + std * inverse_normal_cdf(u),
        DistributionKind::LogNormal => {
            let mu = mean.max(1e-9).ln();
            let sigma = (std / mean.abs().max(1e-9)).clamp(1e-6, 2.0);
            (mu + sigma * inverse_normal_cdf(u)).exp()
        }
        DistributionKind::Uniform => mean + (2.0 * u - 1.0) * std,
        DistributionKind::EmpiricalBootstrap => mean + std * inverse_normal_cdf(u),
    }
}

fn sq_dist(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| (x - y).powi(2)).sum()
}

/// Fast greedy farthest-point initialization + Voronoi probability-mass redistribution
/// (Kantorovich / K-Medoids scenario reduction).
pub fn reduce_scenarios_kmedoids(set: &ScenarioSet, k: usize) -> ScenarioSet {
    let n = set.scenarios.len();
    if k == 0 || k >= n {
        return set.clone();
    }
    // 1. Greedy farthest-point seeding (deterministic, well-spread medoids)
    let mut medoids = Vec::with_capacity(k);
    medoids.push(0usize);
    let mut min_d = vec![f64::INFINITY; n];
    for _ in 1..k {
        let last = *medoids.last().unwrap();
        let mut best_idx = 0;
        let mut best_dist = -1.0;
        for i in 0..n {
            let d = sq_dist(&set.scenarios[i].values, &set.scenarios[last].values);
            if d < min_d[i] {
                min_d[i] = d;
            }
            if min_d[i] > best_dist {
                best_dist = min_d[i];
                best_idx = i;
            }
        }
        medoids.push(best_idx);
    }

    // 2. Assign every original scenario to its nearest medoid and sum probabilities
    let mut weights = vec![0.0_f64; k];
    for s in &set.scenarios {
        let mut best_m = 0;
        let mut best_d = f64::INFINITY;
        for (mi, &m_idx) in medoids.iter().enumerate() {
            let d = sq_dist(&s.values, &set.scenarios[m_idx].values);
            if d < best_d {
                best_d = d;
                best_m = mi;
            }
        }
        weights[best_m] += s.probability;
    }

    let reduced_scenarios: Vec<Scenario> = medoids
        .into_iter()
        .enumerate()
        .map(|(new_id, orig_idx)| Scenario {
            id: new_id,
            probability: weights[new_id],
            values: set.scenarios[orig_idx].values.clone(),
        })
        .collect();

    ScenarioSet {
        parameter_names: set.parameter_names.clone(),
        scenarios: reduced_scenarios,
        original_count: set.original_count,
        reduced: true,
    }
}

/// Computes empirical (VaR_alpha, CVaR_alpha) for a loss/cost vector at confidence `alpha` in (0, 1).
pub fn compute_cvar(losses: &[f64], alpha: f64) -> (f64, f64) {
    if losses.is_empty() {
        return (0.0, 0.0);
    }
    let mut sorted = losses.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let idx = ((alpha.clamp(0.0, 1.0) * n as f64).ceil() as usize)
        .saturating_sub(1)
        .min(n - 1);
    let var = sorted[idx];
    let tail = &sorted[idx..];
    let cvar = tail.iter().sum::<f64>() / tail.len() as f64;
    (var, cvar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lhs_and_kmedoids_preserve_probability_mass() {
        let set = generate_scenarios(
            vec!["demand".into(), "price".into()],
            &[100.0, 50.0],
            &[10.0, 5.0],
            None,
            &ScenarioConfig {
                num_scenarios: 200,
                reduce_to: Some(15),
                ..Default::default()
            },
        );
        assert!(set.reduced);
        assert_eq!(set.scenarios.len(), 15);
        let p_sum: f64 = set.scenarios.iter().map(|s| s.probability).sum();
        assert!((p_sum - 1.0).abs() < 1e-10);
    }

    #[test]
    fn cvar_exceeds_var() {
        let losses: Vec<f64> = (1..=100).map(|i| i as f64).collect();
        let (var, cvar) = compute_cvar(&losses, 0.95);
        assert!(var >= 95.0);
        assert!(cvar >= var);
    }
}
