//! High-throughput out-of-core Big Data ingestion (chunked CSV/TSV, NDJSON/JSONL, connector specs).

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectorKind {
    CsvStream,
    NdjsonStream,
    RestJson,
    MqttBroker,
    OpcUaServer,
    KafkaTopic,
    SqlDatabase,
    ParquetLake,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataConnectorSpec {
    pub id: String,
    pub kind: ConnectorKind,
    pub uri: String,
    pub query_or_topic: Option<String>,
    pub group_by_column: Option<String>,
    pub value_columns: Vec<String>,
    pub batch_size: usize,
}

/// Welford's online algorithm for constant-memory mean, variance, min, max over billions of rows.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StreamingStats {
    pub count: u64,
    pub sum: f64,
    pub mean: f64,
    m2: f64,
    pub min: f64,
    pub max: f64,
}

impl StreamingStats {
    pub fn new() -> Self {
        Self {
            count: 0,
            sum: 0.0,
            mean: 0.0,
            m2: 0.0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
        }
    }

    pub fn push(&mut self, x: f64) {
        if !x.is_finite() {
            return;
        }
        self.count += 1;
        self.sum += x;
        if x < self.min {
            self.min = x;
        }
        if x > self.max {
            self.max = x;
        }
        let delta = x - self.mean;
        self.mean += delta / (self.count as f64);
        let delta2 = x - self.mean;
        self.m2 += delta * delta2;
    }

    pub fn std_dev(&self) -> f64 {
        if self.count < 2 {
            0.0
        } else {
            (self.m2 / (self.count as f64)).max(0.0).sqrt()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnAggregate {
    pub column: String,
    pub count: u64,
    pub sum: f64,
    pub mean: f64,
    pub std_dev: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupAggregate {
    pub key: String,
    pub row_count: u64,
    pub columns: HashMap<String, ColumnAggregate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BigDataSummary {
    pub source: String,
    pub format: String,
    pub rows_processed: u64,
    pub elapsed_ms: f64,
    pub throughput_rows_per_sec: f64,
    pub columns: Vec<ColumnAggregate>,
    pub groups: Vec<GroupAggregate>,
}

/// Streams a CSV/TSV file with O(1) memory per row, computing Welford statistics and optional group-by
/// aggregates suitable for directly binding into FIRMA `sets` and `params`.
pub fn aggregate_csv_stream(
    path: &Path,
    group_by: Option<&str>,
    value_cols: &[String],
) -> Result<BigDataSummary, String> {
    let t0 = Instant::now();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("csv")
        .to_lowercase();
    let delimiter = if ext == "tsv" { b'\t' } else { b',' };

    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .from_path(path)
        .map_err(|e| format!("Failed to open CSV stream '{}': {e}", path.display()))?;

    let headers: Vec<String> = rdr
        .headers()
        .map_err(|e| format!("CSV header error: {e}"))?
        .iter()
        .map(|s| s.trim().to_string())
        .collect();

    let group_idx = group_by.and_then(|g| headers.iter().position(|h| h == g));
    let target_indices: Vec<(usize, String)> = if value_cols.is_empty() {
        headers
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != group_idx)
            .map(|(i, h)| (i, h.clone()))
            .collect()
    } else {
        value_cols
            .iter()
            .filter_map(|vc| headers.iter().position(|h| h == vc).map(|i| (i, vc.clone())))
            .collect()
    };

    let mut global_stats: Vec<StreamingStats> = vec![StreamingStats::new(); target_indices.len()];
    let mut group_stats: HashMap<String, (u64, Vec<StreamingStats>)> = HashMap::new();
    let mut rows_processed = 0u64;

    let mut record = csv::StringRecord::new();
    while rdr
        .read_record(&mut record)
        .map_err(|e| format!("CSV stream read error at row {rows_processed}: {e}"))?
    {
        rows_processed += 1;
        let g_key = group_idx
            .and_then(|gi| record.get(gi))
            .map(|s| s.trim().to_string());

        let g_entry = g_key.map(|k| {
            group_stats
                .entry(k)
                .or_insert_with(|| (0, vec![StreamingStats::new(); target_indices.len()]))
        });
        if let Some((cnt, _)) = g_entry.as_ref() {
            let _ = cnt;
        }

        if let Some((cnt, g_vec)) = g_entry {
            *cnt += 1;
            for (slot, (col_idx, _)) in target_indices.iter().enumerate() {
                if let Some(cell) = record.get(*col_idx) {
                    if let Ok(v) = cell.trim().parse::<f64>() {
                        global_stats[slot].push(v);
                        g_vec[slot].push(v);
                    }
                }
            }
        } else {
            for (slot, (col_idx, _)) in target_indices.iter().enumerate() {
                if let Some(cell) = record.get(*col_idx) {
                    if let Ok(v) = cell.trim().parse::<f64>() {
                        global_stats[slot].push(v);
                    }
                }
            }
        }
    }

    Ok(finalize_summary(
        path.display().to_string(),
        ext.to_uppercase(),
        rows_processed,
        t0.elapsed().as_secs_f64() * 1000.0,
        &target_indices,
        global_stats,
        group_stats,
    ))
}

/// Streams an NDJSON / JSON-Lines file (`.ndjson` / `.jsonl`) with constant memory.
pub fn aggregate_ndjson_stream(
    path: &Path,
    group_by: Option<&str>,
    value_cols: &[String],
) -> Result<BigDataSummary, String> {
    let t0 = Instant::now();
    let file = File::open(path)
        .map_err(|e| format!("Failed to open NDJSON stream '{}': {e}", path.display()))?;
    let reader = BufReader::with_capacity(256 * 1024, file);

    let target_indices: Vec<(usize, String)> = value_cols
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s.clone()))
        .collect();
    let mut global_stats: Vec<StreamingStats> = vec![StreamingStats::new(); target_indices.len()];
    let mut group_stats: HashMap<String, (u64, Vec<StreamingStats>)> = HashMap::new();
    let mut rows_processed = 0u64;

    for line_res in reader.lines() {
        let line = line_res.map_err(|e| format!("NDJSON read error: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|e| format!("NDJSON parse error at row {rows_processed}: {e}"))?;
        let Some(obj) = val.as_object() else {
            continue;
        };
        rows_processed += 1;

        let g_key = group_by.and_then(|g| obj.get(g)).map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        });

        let g_entry = g_key.map(|k| {
            group_stats
                .entry(k)
                .or_insert_with(|| (0, vec![StreamingStats::new(); target_indices.len()]))
        });

        if let Some((cnt, g_vec)) = g_entry {
            *cnt += 1;
            for (slot, (_, name)) in target_indices.iter().enumerate() {
                if let Some(v) = obj.get(name).and_then(|x| x.as_f64()) {
                    global_stats[slot].push(v);
                    g_vec[slot].push(v);
                }
            }
        } else {
            for (slot, (_, name)) in target_indices.iter().enumerate() {
                if let Some(v) = obj.get(name).and_then(|x| x.as_f64()) {
                    global_stats[slot].push(v);
                }
            }
        }
    }

    Ok(finalize_summary(
        path.display().to_string(),
        "NDJSON".to_string(),
        rows_processed,
        t0.elapsed().as_secs_f64() * 1000.0,
        &target_indices,
        global_stats,
        group_stats,
    ))
}

fn finalize_summary(
    source: String,
    format: String,
    rows_processed: u64,
    elapsed_ms: f64,
    target_indices: &[(usize, String)],
    global_stats: Vec<StreamingStats>,
    group_stats: HashMap<String, (u64, Vec<StreamingStats>)>,
) -> BigDataSummary {
    let columns: Vec<ColumnAggregate> = target_indices
        .iter()
        .zip(global_stats.into_iter())
        .map(|((_, name), st)| ColumnAggregate {
            column: name.clone(),
            count: st.count,
            sum: st.sum,
            mean: st.mean,
            std_dev: st.std_dev(),
            min: if st.count > 0 { st.min } else { 0.0 },
            max: if st.count > 0 { st.max } else { 0.0 },
        })
        .collect();

    let mut groups: Vec<GroupAggregate> = group_stats
        .into_iter()
        .map(|(key, (row_count, stats))| {
            let mut cols = HashMap::new();
            for ((_, name), st) in target_indices.iter().zip(stats.into_iter()) {
                cols.insert(
                    name.clone(),
                    ColumnAggregate {
                        column: name.clone(),
                        count: st.count,
                        sum: st.sum,
                        mean: st.mean,
                        std_dev: st.std_dev(),
                        min: if st.count > 0 { st.min } else { 0.0 },
                        max: if st.count > 0 { st.max } else { 0.0 },
                    },
                );
            }
            GroupAggregate {
                key,
                row_count,
                columns: cols,
            }
        })
        .collect();
    groups.sort_by(|a, b| a.key.cmp(&b.key));

    let secs = (elapsed_ms / 1000.0).max(1e-6);
    BigDataSummary {
        source,
        format,
        rows_processed,
        elapsed_ms,
        throughput_rows_per_sec: (rows_processed as f64) / secs,
        columns,
        groups,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welford_streaming_stats_is_exact() {
        let mut st = StreamingStats::new();
        for v in [10.0, 20.0, 30.0, 40.0] {
            st.push(v);
        }
        assert_eq!(st.count, 4);
        assert!((st.mean - 25.0).abs() < 1e-12);
        assert!((st.min - 10.0).abs() < 1e-12);
        assert!((st.max - 40.0).abs() < 1e-12);
    }
}
