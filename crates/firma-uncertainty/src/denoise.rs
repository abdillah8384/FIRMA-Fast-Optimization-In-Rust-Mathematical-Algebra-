//! Real-time signal denoising, outlier rejection, and state estimation for noisy industrial streams.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DenoiseMethod {
    None,
    Ewma,
    Hampel,
    Kalman,
    MovingMedian,
    SavitzkyGolay,
    /// Industrial cascade: Hampel spike rejection followed by 1D Kalman state estimation.
    HampelKalman,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DenoiseConfig {
    pub method: DenoiseMethod,
    /// EWMA smoothing factor in (0, 1].
    pub alpha: f64,
    /// Half-window size for Hampel / MovingMedian filters.
    pub window: usize,
    /// Hampel outlier threshold in MAD units (typically 3.0).
    pub hampel_sigma: f64,
    /// Kalman process noise variance Q.
    pub kalman_q: f64,
    /// Kalman measurement noise variance R.
    pub kalman_r: f64,
}

impl Default for DenoiseConfig {
    fn default() -> Self {
        Self {
            method: DenoiseMethod::HampelKalman,
            alpha: 0.25,
            window: 3,
            hampel_sigma: 3.0,
            kalman_q: 1e-3,
            kalman_r: 0.05,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoiseStats {
    pub count: usize,
    pub mean: f64,
    pub std_dev: f64,
    pub median: f64,
    pub mad: f64,
    pub estimated_noise_std: f64,
    pub snr_db: f64,
    pub outlier_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DenoiseReport {
    pub method: DenoiseMethod,
    pub filtered: Vec<f64>,
    pub raw_stats: NoiseStats,
    pub filtered_stats: NoiseStats,
    pub outliers_replaced: usize,
}

/// Stateful 1D Kalman Filter for online Digital Twin / SCADA streams.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KalmanFilter1D {
    pub q: f64,
    pub r: f64,
    pub x_hat: f64,
    pub p: f64,
    initialized: bool,
}

impl KalmanFilter1D {
    pub fn new(q: f64, r: f64) -> Self {
        Self {
            q: q.max(1e-12),
            r: r.max(1e-12),
            x_hat: 0.0,
            p: 1.0,
            initialized: false,
        }
    }

    /// Incorporates a new noisy measurement `z` and returns the denoised state estimate.
    pub fn update(&mut self, z: f64) -> f64 {
        if !z.is_finite() {
            return self.x_hat;
        }
        if !self.initialized {
            self.x_hat = z;
            self.p = self.r;
            self.initialized = true;
            return self.x_hat;
        }
        // Predict
        let p_pred = self.p + self.q;
        // Update
        let k = p_pred / (p_pred + self.r);
        self.x_hat += k * (z - self.x_hat);
        self.p = (1.0 - k) * p_pred;
        self.x_hat
    }
}

/// Stateful Exponentially Weighted Moving Average filter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EwmaFilter {
    pub alpha: f64,
    value: Option<f64>,
}

impl EwmaFilter {
    pub fn new(alpha: f64) -> Self {
        Self {
            alpha: alpha.clamp(1e-4, 1.0),
            value: None,
        }
    }

    pub fn update(&mut self, z: f64) -> f64 {
        if !z.is_finite() {
            return self.value.unwrap_or(0.0);
        }
        let next = match self.value {
            Some(prev) => self.alpha * z + (1.0 - self.alpha) * prev,
            None => z,
        };
        self.value = Some(next);
        next
    }
}

/// Hampel outlier detector & median replacer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HampelFilter {
    pub half_window: usize,
    pub n_sigma: f64,
}

impl HampelFilter {
    pub fn new(half_window: usize, n_sigma: f64) -> Self {
        Self {
            half_window: half_window.max(1),
            n_sigma: n_sigma.max(0.5),
        }
    }

    pub fn apply(&self, data: &[f64]) -> (Vec<f64>, usize) {
        let n = data.len();
        if n == 0 {
            return (vec![], 0);
        }
        let mut out = data.to_vec();
        let mut replaced = 0usize;
        let mut buf = Vec::with_capacity(2 * self.half_window + 1);
        for i in 0..n {
            let lo = i.saturating_sub(self.half_window);
            let hi = (i + self.half_window + 1).min(n);
            buf.clear();
            buf.extend(data[lo..hi].iter().copied().filter(|v| v.is_finite()));
            if buf.is_empty() {
                continue;
            }
            let med = median_slice(&mut buf);
            let mut devs: Vec<f64> = buf.iter().map(|v| (v - med).abs()).collect();
            let mad = median_slice(&mut devs);
            let sigma = 1.4826 * mad;
            let xi = data[i];
            if !xi.is_finite() || (sigma > 1e-12 && (xi - med).abs() > self.n_sigma * sigma) {
                out[i] = med;
                replaced += 1;
            }
        }
        (out, replaced)
    }
}

fn median_slice(vals: &mut [f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let m = vals.len();
    if m % 2 == 1 {
        vals[m / 2]
    } else {
        0.5 * (vals[m / 2 - 1] + vals[m / 2])
    }
}

pub fn estimate_noise_stats(data: &[f64]) -> NoiseStats {
    let finite: Vec<f64> = data.iter().copied().filter(|v| v.is_finite()).collect();
    let count = finite.len();
    if count == 0 {
        return NoiseStats {
            count: 0,
            mean: 0.0,
            std_dev: 0.0,
            median: 0.0,
            mad: 0.0,
            estimated_noise_std: 0.0,
            snr_db: 0.0,
            outlier_count: 0,
        };
    }
    let mean = finite.iter().sum::<f64>() / count as f64;
    let var = finite.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / count as f64;
    let std_dev = var.sqrt();
    let mut sorted = finite.clone();
    let median = median_slice(&mut sorted);
    let mut devs: Vec<f64> = finite.iter().map(|v| (v - median).abs()).collect();
    let mad = median_slice(&mut devs);
    let robust_sigma = 1.4826 * mad;

    // First-difference noise estimator: std(diff) / sqrt(2)
    let estimated_noise_std = if count >= 2 {
        let mut diffs: Vec<f64> = finite.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let diff_mad = median_slice(&mut diffs);
        (1.4826 * diff_mad) / std::f64::consts::SQRT_2
    } else {
        0.0
    };

    let signal_power = finite.iter().map(|v| v * v).sum::<f64>() / count as f64;
    let noise_power = (estimated_noise_std * estimated_noise_std).max(1e-18);
    let snr_db = 10.0 * (signal_power.max(1e-18) / noise_power).log10();

    let outlier_count = if robust_sigma > 1e-12 {
        finite.iter().filter(|&&v| (v - median).abs() > 3.0 * robust_sigma).count()
    } else {
        0
    };

    NoiseStats {
        count,
        mean,
        std_dev,
        median,
        mad,
        estimated_noise_std,
        snr_db,
        outlier_count,
    }
}

/// Applies the configured denoising pipeline to a time series / telemetry vector.
pub fn denoise_series(data: &[f64], cfg: &DenoiseConfig) -> DenoiseReport {
    let raw_stats = estimate_noise_stats(data);
    let mut outliers_replaced = 0usize;

    let filtered = match cfg.method {
        DenoiseMethod::None => data.to_vec(),
        DenoiseMethod::Ewma => {
            let mut f = EwmaFilter::new(cfg.alpha);
            data.iter().map(|&v| f.update(v)).collect()
        }
        DenoiseMethod::Hampel => {
            let hf = HampelFilter::new(cfg.window, cfg.hampel_sigma);
            let (out, rep) = hf.apply(data);
            outliers_replaced = rep;
            out
        }
        DenoiseMethod::Kalman => {
            let mut kf = KalmanFilter1D::new(cfg.kalman_q, cfg.kalman_r);
            data.iter().map(|&v| kf.update(v)).collect()
        }
        DenoiseMethod::MovingMedian => {
            let hw = cfg.window.max(1);
            let n = data.len();
            let mut out = Vec::with_capacity(n);
            let mut buf = Vec::with_capacity(2 * hw + 1);
            for i in 0..n {
                let lo = i.saturating_sub(hw);
                let hi = (i + hw + 1).min(n);
                buf.clear();
                buf.extend(data[lo..hi].iter().copied().filter(|v| v.is_finite()));
                out.push(median_slice(&mut buf));
            }
            out
        }
        DenoiseMethod::SavitzkyGolay => {
            // 5-point quadratic Savitzky-Golay filter: [-3, 12, 17, 12, -3] / 35
            let n = data.len();
            if n < 5 {
                data.to_vec()
            } else {
                let mut out = data.to_vec();
                for i in 2..(n - 2) {
                    out[i] = (-3.0 * data[i - 2]
                        + 12.0 * data[i - 1]
                        + 17.0 * data[i]
                        + 12.0 * data[i + 1]
                        - 3.0 * data[i + 2])
                        / 35.0;
                }
                out
            }
        }
        DenoiseMethod::HampelKalman => {
            let hf = HampelFilter::new(cfg.window, cfg.hampel_sigma);
            let (cleaned, rep) = hf.apply(data);
            outliers_replaced = rep;
            let mut kf = KalmanFilter1D::new(cfg.kalman_q, cfg.kalman_r);
            cleaned.iter().map(|&v| kf.update(v)).collect()
        }
    };

    let filtered_stats = estimate_noise_stats(&filtered);
    DenoiseReport {
        method: cfg.method,
        filtered,
        raw_stats,
        filtered_stats,
        outliers_replaced,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hampel_kalman_rejects_sensor_spike_and_reduces_noise() {
        let mut raw = vec![100.0, 100.4, 99.7, 100.2, 250.0, 99.8, 100.1, 100.3, 99.9, 100.0];
        let rep = denoise_series(&raw, &DenoiseConfig::default());
        assert_eq!(rep.outliers_replaced, 1);
        assert!((rep.filtered[4] - 100.0).abs() < 2.0);
        raw[4] = 100.0;
        assert!(rep.filtered_stats.std_dev <= rep.raw_stats.std_dev);
    }
}
