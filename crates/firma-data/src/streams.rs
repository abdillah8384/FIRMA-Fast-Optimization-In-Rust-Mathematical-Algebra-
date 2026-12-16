//! Real-Time Data Stream Window Engine with integrated Hampel/Kalman denoising
//! for Industrial Digital Twins, IoT/SCADA telemetry, and Online Optimization.

use std::collections::{HashMap, VecDeque};

use firma_uncertainty::{denoise_series, DenoiseConfig, DenoiseMethod};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamEvent {
    /// Epoch timestamp in milliseconds.
    pub timestamp_ms: u64,
    /// Map of FIRMA parameter name (e.g. `demand[NY]` or `load_mw`) to raw sensor/market value.
    pub values: HashMap<String, f64>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamWindowConfig {
    /// Maximum number of recent samples retained per parameter channel.
    pub window_size: usize,
    /// Denoising filter applied before exposing cleaned parameters to the optimizer.
    pub denoise: DenoiseConfig,
}

impl Default for StreamWindowConfig {
    fn default() -> Self {
        Self {
            window_size: 32,
            denoise: DenoiseConfig {
                method: DenoiseMethod::HampelKalman,
                ..Default::default()
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowSnapshot {
    pub events_ingested: u64,
    pub last_timestamp_ms: u64,
    /// Denoised latest value for each parameter (ready for FIRMA parameter binding).
    pub denoised_params: HashMap<String, f64>,
    /// Raw latest value for comparison / auditing.
    pub raw_params: HashMap<String, f64>,
    /// Estimated noise standard deviation per parameter (used to drive Robust Optimization δ!).
    pub noise_std_by_param: HashMap<String, f64>,
    pub outliers_rejected_total: usize,
}

/// Stateful sliding-window stream processor for online optimization pipelines.
#[derive(Debug, Clone)]
pub struct StreamPipeline {
    cfg: StreamWindowConfig,
    channels: HashMap<String, VecDeque<f64>>,
    events_ingested: u64,
    last_timestamp_ms: u64,
}

impl StreamPipeline {
    pub fn new(cfg: StreamWindowConfig) -> Self {
        Self {
            cfg,
            channels: HashMap::new(),
            events_ingested: 0,
            last_timestamp_ms: 0,
        }
    }

    pub fn ingest(&mut self, event: StreamEvent) -> WindowSnapshot {
        self.events_ingested += 1;
        self.last_timestamp_ms = event.timestamp_ms;
        let max_len = self.cfg.window_size.max(3);

        for (k, v) in event.values {
            let q = self.channels.entry(k).or_insert_with(|| VecDeque::with_capacity(max_len));
            if q.len() >= max_len {
                q.pop_front();
            }
            q.push_back(v);
        }

        self.snapshot()
    }

    pub fn snapshot(&self) -> WindowSnapshot {
        let mut denoised_params = HashMap::with_capacity(self.channels.len());
        let mut raw_params = HashMap::with_capacity(self.channels.len());
        let mut noise_std_by_param = HashMap::with_capacity(self.channels.len());
        let mut outliers_rejected_total = 0usize;

        for (k, q) in &self.channels {
            let slice: Vec<f64> = q.iter().copied().collect();
            let raw_last = slice.last().copied().unwrap_or(0.0);
            raw_params.insert(k.clone(), raw_last);

            let rep = denoise_series(&slice, &self.cfg.denoise);
            let clean_last = rep.filtered.last().copied().unwrap_or(raw_last);
            denoised_params.insert(k.clone(), clean_last);
            noise_std_by_param.insert(k.clone(), rep.raw_stats.estimated_noise_std);
            outliers_rejected_total += rep.outliers_replaced;
        }

        WindowSnapshot {
            events_ingested: self.events_ingested,
            last_timestamp_ms: self.last_timestamp_ms,
            denoised_params,
            raw_params,
            noise_std_by_param,
            outliers_rejected_total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_pipeline_cleans_noisy_telemetry() {
        let mut pipe = StreamPipeline::new(StreamWindowConfig::default());
        let samples = [50.1, 49.8, 50.3, 50.0, 180.0, 50.2, 49.9];
        let mut snap = pipe.snapshot();
        for (i, &val) in samples.iter().enumerate() {
            let mut m = HashMap::new();
            m.insert("load".to_string(), val);
            snap = pipe.ingest(StreamEvent {
                timestamp_ms: (i as u64 + 1) * 1000,
                values: m,
                source: Some("scada-01".into()),
            });
        }
        assert_eq!(snap.events_ingested, 7);
        assert!((snap.denoised_params["load"] - 50.0).abs() < 2.0);
        assert!(snap.outliers_rejected_total >= 1);
    }
}
