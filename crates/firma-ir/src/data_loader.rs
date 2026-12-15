use std::path::Path;

use calamine::{open_workbook_auto, Data, Reader};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnStats {
    pub name: String,
    pub is_numeric: bool,
    pub count: usize,
    pub numeric_count: usize,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub mean: Option<f64>,
    pub std_dev: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabularDataset {
    pub file_path: String,
    pub file_name: String,
    pub format: String,
    pub sheets: Vec<String>,
    pub active_sheet: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
    pub column_stats: Vec<ColumnStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataBinding {
    pub target_kind: String, // "set" or "param"
    pub target_name: String,
    pub file_path: String,
    pub sheet: Option<String>,
    pub column: String,
}

fn cell_to_string(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Float(f) => {
            if (f - f.round()).abs() < 1e-12 && f.abs() < 1e12 {
                format!("{}", f.round() as i64)
            } else {
                format!("{f}")
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => format!("{dt}"),
        Data::DateTimeIso(s) => s.clone(),
        Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#ERR:{e:?}"),
    }
}

fn compute_column_stats(headers: &[String], rows: &[Vec<String>]) -> Vec<ColumnStats> {
    headers
        .iter()
        .enumerate()
        .map(|(col_idx, name)| {
            let mut nums = Vec::new();
            let mut non_empty = 0usize;
            for r in rows {
                if let Some(val) = r.get(col_idx) {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        non_empty += 1;
                        if let Ok(v) = trimmed.replace(',', "").parse::<f64>() {
                            if v.is_finite() {
                                nums.push(v);
                            }
                        }
                    }
                }
            }
            let is_numeric = non_empty > 0 && nums.len() * 10 >= non_empty * 8;
            let (min, max, mean, std_dev) = if !nums.is_empty() {
                let min_v = nums.iter().copied().fold(f64::INFINITY, f64::min);
                let max_v = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let mean_v = nums.iter().sum::<f64>() / nums.len() as f64;
                let var = nums
                    .iter()
                    .map(|v| (v - mean_v).powi(2))
                    .sum::<f64>()
                    / nums.len() as f64;
                (Some(min_v), Some(max_v), Some(mean_v), Some(var.sqrt()))
            } else {
                (None, None, None, None)
            };
            ColumnStats {
                name: name.clone(),
                is_numeric,
                count: non_empty,
                numeric_count: nums.len(),
                min,
                max,
                mean,
                std_dev,
            }
        })
        .collect()
}

/// Reads a table with its column statistics (FIRMA Studio's data view).
pub fn load_tabular_file(path: &Path, sheet_opt: Option<&str>) -> Result<TabularDataset, String> {
    let mut ds = load_tabular_file_raw(path, sheet_opt)?;
    ds.column_stats = compute_column_stats(&ds.headers, &ds.rows);
    Ok(ds)
}

/// Reads a table without column statistics.
fn load_tabular_file_raw(
    path: &Path,
    sheet_opt: Option<&str>,
) -> Result<TabularDataset, String> {
    if !path.exists() {
        return Err(format!("Data file not found: {}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("dataset")
        .to_string();

    if ext == "csv" || ext == "tsv" || ext == "txt" {
        let delimiter = if ext == "tsv" { b'\t' } else { b',' };
        let mut rdr = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .flexible(true)
            .from_path(path)
            .map_err(|e| format!("Failed to read CSV '{}': {e}", path.display()))?;
        let headers: Vec<String> = rdr
            .headers()
            .map_err(|e| format!("Failed to read CSV headers: {e}"))?
            .iter()
            .map(|h| h.trim().to_string())
            .collect();
        let mut rows = Vec::new();
        for rec in rdr.records() {
            let rec = rec.map_err(|e| format!("CSV row error: {e}"))?;
            let row: Vec<String> = rec.iter().map(|c| c.trim().to_string()).collect();
            if row.iter().any(|c| !c.is_empty()) {
                rows.push(row);
            }
        }
        let total_rows = rows.len();
        let column_stats = Vec::new();
        Ok(TabularDataset {
            file_path: path.to_string_lossy().to_string(),
            file_name,
            format: ext.to_uppercase(),
            sheets: vec!["CSV".to_string()],
            active_sheet: "CSV".to_string(),
            headers,
            rows,
            total_rows,
            column_stats,
        })
    } else if matches!(ext.as_str(), "xlsx" | "xls" | "xlsm" | "xlsb" | "ods") {
        let mut wb = open_workbook_auto(path)
            .map_err(|e| format!("Failed to open Excel workbook '{}': {e}", path.display()))?;
        let sheets: Vec<String> = wb.sheet_names().to_vec();
        if sheets.is_empty() {
            return Err("Excel workbook contains no sheets".to_string());
        }
        let active_sheet = sheet_opt
            .and_then(|s| sheets.iter().find(|x| x.eq_ignore_ascii_case(s)).cloned())
            .unwrap_or_else(|| sheets[0].clone());
        let range = wb
            .worksheet_range(&active_sheet)
            .map_err(|e| format!("Failed to read Excel sheet '{active_sheet}': {e}"))?;
        let mut iter = range.rows();
        let headers: Vec<String> = match iter.next() {
            Some(first) => first
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let s = cell_to_string(c);
                    if s.is_empty() {
                        format!("Col_{}", i + 1)
                    } else {
                        s
                    }
                })
                .collect(),
            None => Vec::new(),
        };
        let mut rows = Vec::new();
        for r in iter {
            let row: Vec<String> = r.iter().map(cell_to_string).collect();
            if row.iter().any(|c| !c.is_empty()) {
                rows.push(row);
            }
        }
        let total_rows = rows.len();
        let column_stats = Vec::new();
        Ok(TabularDataset {
            file_path: path.to_string_lossy().to_string(),
            file_name,
            format: ext.to_uppercase(),
            sheets,
            active_sheet,
            headers,
            rows,
            total_rows,
            column_stats,
        })
    } else {
        Err(format!(
            "Unsupported tabular file format '.{ext}'. Supported: .csv, .tsv, .xlsx, .xls, .xlsm, .xlsb, .ods"
        ))
    }
}

/// Header and rows of a table, as read for model compilation.
struct RawTable {
    file_name: String,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

type TableKey = (std::path::PathBuf, Option<String>, Option<std::time::SystemTime>);

/// Tables read during this process, keyed by path, sheet and modification time: a model reads
/// many columns of the same file, and each file is parsed once (an edited file is re-read).
fn cached_table(path: &Path, sheet: Option<&str>) -> Result<std::sync::Arc<RawTable>, String> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<TableKey, Arc<RawTable>>>> = OnceLock::new();
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let key: TableKey = (path.to_path_buf(), sheet.map(|s| s.to_lowercase()), mtime);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(t) = cache.lock().unwrap().get(&key) {
        return Ok(t.clone());
    }
    let ds = load_tabular_file_raw(path, sheet)?;
    let table = Arc::new(RawTable { file_name: ds.file_name, headers: ds.headers, rows: ds.rows });
    let mut map = cache.lock().unwrap();
    map.retain(|k, _| k.0 != key.0 || k.1 != key.1); // drop older versions of this file
    map.insert(key, table.clone());
    Ok(table)
}

pub fn extract_column_strings(
    path: &Path,
    sheet: Option<&str>,
    column: &str,
) -> Result<Vec<String>, String> {
    let ds = cached_table(path, sheet)?;
    let col_idx = ds
        .headers
        .iter()
        .position(|h| h.eq_ignore_ascii_case(column))
        .ok_or_else(|| {
            format!(
                "Column '{column}' not found in '{}'. Available columns: {:?}",
                ds.file_name, ds.headers
            )
        })?;
    Ok(ds
        .rows
        .iter()
        .filter_map(|r| r.get(col_idx).cloned())
        .filter(|s| !s.is_empty())
        .collect())
}

pub fn extract_column_numbers(
    path: &Path,
    sheet: Option<&str>,
    column: &str,
) -> Result<Vec<f64>, String> {
    let strs = extract_column_strings(path, sheet, column)?;
    let mut vals = Vec::with_capacity(strs.len());
    for (idx, s) in strs.iter().enumerate() {
        let v = s.replace(',', "").parse::<f64>().map_err(|_| {
            format!("Non-numeric value '{s}' at row {} in column '{column}'", idx + 2)
        })?;
        vals.push(v);
    }
    Ok(vals)
}
