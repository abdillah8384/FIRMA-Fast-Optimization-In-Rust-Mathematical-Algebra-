use std::path::Path;

use firma_syntax::ObjSense;
use rust_xlsxwriter::{Format, Workbook};

use crate::model::{CompiledModel, ConstraintOp, VarType};

fn sanitize_lp_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '[' | ']' | ',' | ' ' | '.' | '-' => '_',
            other => other,
        })
        .collect()
}

pub fn export_lp(model: &CompiledModel) -> String {
    let mut out = String::new();
    out.push_str("\\* FIRMA Standard CPLEX .LP Export *\\\n");
    out.push_str("\\* Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina *\\\n");
    out.push_str(&format!("\\* Model: {} | Class: {} *\\\n\n", model.name, model.problem_class.as_str()));

    out.push_str(match model.sense {
        ObjSense::Minimize => "Minimize\n",
        ObjSense::Maximize => "Maximize\n",
    });
    out.push_str(" obj: ");
    let mut terms = Vec::new();
    for (i, &c) in model.obj_linear.iter().enumerate() {
        if c.abs() > 1e-15 {
            let vname = sanitize_lp_name(&model.vars[i].name);
            terms.push(format!("{c:+.8} {vname}"));
        }
    }
    if terms.is_empty() {
        out.push_str("0");
    } else {
        out.push_str(&terms.join(" "));
    }
    if !model.obj_quad.is_empty() {
        let qterms: Vec<String> = model
            .obj_quad
            .iter()
            .map(|&(i, j, q)| {
                let vi = sanitize_lp_name(&model.vars[i].name);
                let vj = sanitize_lp_name(&model.vars[j].name);
                let coeff = if i == j { 2.0 * q } else { q };
                format!("{coeff:+.8} {vi} * {vj}")
            })
            .collect();
        out.push_str(&format!(" + [ {} ] / 2", qterms.join(" ")));
    }
    out.push_str("\n\nSubject To\n");

    for c in &model.constraints {
        let cname = sanitize_lp_name(&c.name);
        let lhs: Vec<String> = c
            .coeffs
            .iter()
            .filter(|(_, v)| v.abs() > 1e-15)
            .map(|&(i, v)| format!("{v:+.8} {}", sanitize_lp_name(&model.vars[i].name)))
            .collect();
        let op = match c.op {
            ConstraintOp::Le => "<=",
            ConstraintOp::Ge => ">=",
            ConstraintOp::Eq => "=",
        };
        out.push_str(&format!(" {cname}: {} {op} {:.8}\n", lhs.join(" "), c.rhs));
    }

    out.push_str("\nBounds\n");
    for v in &model.vars {
        let vn = sanitize_lp_name(&v.name);
        let lb = if v.lower <= -1e15 { "-inf".to_string() } else { format!("{:.8}", v.lower) };
        let ub = if v.upper >= 1e15 { "+inf".to_string() } else { format!("{:.8}", v.upper) };
        out.push_str(&format!(" {lb} <= {vn} <= {ub}\n"));
    }

    let binaries: Vec<String> = model
        .vars
        .iter()
        .filter(|v| v.var_type == VarType::Binary)
        .map(|v| sanitize_lp_name(&v.name))
        .collect();
    if !binaries.is_empty() {
        out.push_str("\nBinary\n ");
        out.push_str(&binaries.join(" "));
        out.push('\n');
    }

    let integers: Vec<String> = model
        .vars
        .iter()
        .filter(|v| v.var_type == VarType::Integer)
        .map(|v| sanitize_lp_name(&v.name))
        .collect();
    if !integers.is_empty() {
        out.push_str("\nGeneral\n ");
        out.push_str(&integers.join(" "));
        out.push('\n');
    }

    out.push_str("\nEnd\n");
    out
}

pub fn export_mps(model: &CompiledModel) -> String {
    let mut out = String::new();
    out.push_str("* FIRMA Standard MPS Export\n");
    out.push_str("* Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina\n");
    out.push_str(&format!("NAME          {}\n", model.name));
    out.push_str("ROWS\n");
    out.push_str(" N  OBJ\n");
    for (idx, c) in model.constraints.iter().enumerate() {
        let rtype = match c.op {
            ConstraintOp::Le => "L",
            ConstraintOp::Ge => "G",
            ConstraintOp::Eq => "E",
        };
        out.push_str(&format!(" {rtype}  R{idx:05}  * {}\n", c.name));
    }

    out.push_str("COLUMNS\n");
    let mut in_int = false;
    for (j, v) in model.vars.iter().enumerate() {
        let is_int = matches!(v.var_type, VarType::Binary | VarType::Integer);
        if is_int && !in_int {
            out.push_str("    MARK0000  'MARKER'                 'INTORG'\n");
            in_int = true;
        } else if !is_int && in_int {
            out.push_str("    MARK0001  'MARKER'                 'INTEND'\n");
            in_int = false;
        }
        let col = format!("C{j:05}");
        let sign = if model.sense == ObjSense::Minimize { 1.0 } else { -1.0 };
        let obj_c = sign * model.obj_linear[j];
        if obj_c.abs() > 1e-15 {
            out.push_str(&format!("    {col:<10}OBJ       {obj_c:.8}\n"));
        }
        for (i, c) in model.constraints.iter().enumerate() {
            for &(cj, val) in &c.coeffs {
                if cj == j && val.abs() > 1e-15 {
                    out.push_str(&format!("    {col:<10}R{i:05}    {val:.8}\n"));
                }
            }
        }
    }
    if in_int {
        out.push_str("    MARK0001  'MARKER'                 'INTEND'\n");
    }

    out.push_str("RHS\n");
    for (i, c) in model.constraints.iter().enumerate() {
        out.push_str(&format!("    RHS1      R{i:05}    {:.8}\n", c.rhs));
    }

    out.push_str("BOUNDS\n");
    for (j, v) in model.vars.iter().enumerate() {
        let col = format!("C{j:05}");
        if v.var_type == VarType::Binary {
            out.push_str(&format!(" BV BND1      {col}\n"));
        } else {
            if v.lower > -1e15 {
                out.push_str(&format!(" LO BND1      {col:<10}{:.8}\n", v.lower));
            } else {
                out.push_str(&format!(" MI BND1      {col}\n"));
            }
            if v.upper < 1e15 {
                out.push_str(&format!(" UP BND1      {col:<10}{:.8}\n", v.upper));
            }
        }
    }
    out.push_str("ENDATA\n");
    out
}

pub fn export_solution_csv(
    path: &Path,
    vars: &[(String, String, Vec<String>, String, f64, f64, f64)],
) -> Result<(), String> {
    let mut wtr = csv::Writer::from_path(path).map_err(|e| format!("CSV write error: {e}"))?;
    wtr.write_record(["Variable", "Base", "Indices", "Type", "Value", "Lower", "Upper"])
        .map_err(|e| format!("CSV header error: {e}"))?;
    for (name, base, idxs, vtype, val, lb, ub) in vars {
        wtr.write_record([
            name.as_str(),
            base.as_str(),
            &idxs.join(","),
            vtype.as_str(),
            &format!("{val:.8}"),
            &format!("{lb:.6}"),
            &format!("{ub:.6}"),
        ])
        .map_err(|e| format!("CSV record error: {e}"))?;
    }
    wtr.flush().map_err(|e| format!("CSV flush error: {e}"))?;
    Ok(())
}

pub fn export_solution_xlsx(
    path: &Path,
    model_name: &str,
    solver_name: &str,
    status: &str,
    objective: Option<f64>,
    solve_time_ms: f64,
    vars: &[(String, String, Vec<String>, String, f64, f64, f64)],
) -> Result<(), String> {
    let mut wb = Workbook::new();
    let header_fmt = Format::new().set_bold();

    let summary = wb.add_worksheet();
    summary.set_name("Summary").map_err(|e| e.to_string())?;
    let rows = [
        ("Software", "FIRMA Studio — Fast Optimization in Rust for Mathematics and Algebra".to_string()),
        ("Developer", "Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina".to_string()),
        ("Model", model_name.to_string()),
        ("Solver", solver_name.to_string()),
        ("Status", status.to_string()),
        ("Objective Value", objective.map(|o| format!("{o:.8}")).unwrap_or_else(|| "N/A".into())),
        ("Solve Time (ms)", format!("{solve_time_ms:.3}")),
        ("Variables", vars.len().to_string()),
    ];
    for (r, (k, v)) in rows.iter().enumerate() {
        summary.write_string_with_format(r as u32, 0, *k, &header_fmt).map_err(|e| e.to_string())?;
        summary.write_string(r as u32, 1, v).map_err(|e| e.to_string())?;
    }

    let sol_sheet = wb.add_worksheet();
    sol_sheet.set_name("Solution").map_err(|e| e.to_string())?;
    for (c, h) in ["Variable", "Base", "Indices", "Type", "Optimal Value", "Lower Bound", "Upper Bound"].iter().enumerate() {
        sol_sheet.write_string_with_format(0, c as u16, *h, &header_fmt).map_err(|e| e.to_string())?;
    }
    for (idx, (name, base, idxs, vtype, val, lb, ub)) in vars.iter().enumerate() {
        let r = (idx + 1) as u32;
        sol_sheet.write_string(r, 0, name).map_err(|e| e.to_string())?;
        sol_sheet.write_string(r, 1, base).map_err(|e| e.to_string())?;
        sol_sheet.write_string(r, 2, &idxs.join(",")).map_err(|e| e.to_string())?;
        sol_sheet.write_string(r, 3, vtype).map_err(|e| e.to_string())?;
        sol_sheet.write_number(r, 4, *val).map_err(|e| e.to_string())?;
        if lb.abs() < 1e15 {
            sol_sheet.write_number(r, 5, *lb).map_err(|e| e.to_string())?;
        } else {
            sol_sheet.write_string(r, 5, "-inf").map_err(|e| e.to_string())?;
        }
        if ub.abs() < 1e15 {
            sol_sheet.write_number(r, 6, *ub).map_err(|e| e.to_string())?;
        } else {
            sol_sheet.write_string(r, 6, "+inf").map_err(|e| e.to_string())?;
        }
    }

    wb.save(path).map_err(|e| format!("Excel save error: {e}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Charts: standalone HTML page for `firmac run --plots charts.html`
// ---------------------------------------------------------------------------

/// Same mapping as `studio/src/plotSpec.ts` (PlotData -> Plotly figure); keep the two in step.
const PLOT_JS: &str = r##"
const PALETTE = ["#2557d6","#d97706","#059669","#dc2626","#0891b2","#65a30d","#ea580c","#7b766c","#1e46b0","#b45309"];
function plotToPlotly(p) {
  const opt = Object.fromEntries(p.options);
  const numericX = p.x.length > 0 && p.x.every(l => l !== "" && !isNaN(Number(l)));
  const scalar = p.x.length === 1 && p.x[0] === "";
  const series = scalar ? [{ name: p.title, values: p.series.map(s => s.values[0]) }] : p.series;
  const x = scalar ? p.series.map(s => s.name) : p.x;
  const color = i => PALETTE[i % PALETTE.length];
  const grid = "rgba(29,28,25,0.08)";
  const layout = {
    title: { text: p.title, font: { size: 15 } },
    font: { family: "Inter, Segoe UI, sans-serif", color: "#1d1c19", size: 12 },
    margin: { t: 56, r: 24, b: 64, l: 68 },
    xaxis: { title: { text: p.xlabel }, gridcolor: grid, automargin: true,
             type: numericX && ["line","area","step","scatter"].includes(p.kind) ? "linear" : "category" },
    yaxis: { title: { text: p.ylabel }, gridcolor: grid, automargin: true, type: opt.logy === "true" ? "log" : "linear" },
    legend: { orientation: "h", y: -0.22, x: 0 },
    showlegend: series.length > 1 || p.kind === "pie",
  };
  let data = [];
  switch (p.kind) {
    case "bar": case "stacked":
      data = series.map((s, i) => ({ type: "bar", name: s.name, x, y: s.values, marker: { color: color(i) } }));
      layout.barmode = p.kind === "stacked" ? "stack" : "group"; break;
    case "line": case "step":
      data = series.map((s, i) => ({ type: "scatter", mode: x.length > 60 ? "lines" : "lines+markers", name: s.name, x, y: s.values,
        line: { color: color(i), width: 2.2, shape: p.kind === "step" ? "hv" : "linear" } })); break;
    case "area":
      data = series.map((s, i) => ({ type: "scatter", mode: "lines", stackgroup: "one", name: s.name, x, y: s.values, line: { color: color(i), width: 1 } })); break;
    case "scatter":
      data = series.map((s, i) => ({ type: "scatter", mode: "markers", name: s.name, x, y: s.values, marker: { color: color(i), size: 8 } })); break;
    case "pie":
      data = [{ type: "pie", labels: x, values: series[0] ? series[0].values : [], hole: 0.35, marker: { colors: PALETTE } }];
      delete layout.xaxis; delete layout.yaxis; break;
    case "heatmap":
      data = [{ type: "heatmap", x, y: series.map(s => s.name), z: series.map(s => s.values), colorscale: opt.colorscale || "Viridis" }];
      layout.yaxis.type = "category"; layout.showlegend = false; break;
    case "histogram":
      data = series.map((s, i) => ({ type: "histogram", name: s.name, x: s.values, marker: { color: color(i) }, opacity: 0.8 }));
      layout.xaxis = { title: { text: p.ylabel || p.title }, gridcolor: grid };
      layout.yaxis = { title: { text: "count" }, gridcolor: grid }; layout.barmode = "overlay"; break;
  }
  return { data, layout };
}
"##;

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A self-contained HTML page with every chart (Plotly is loaded from its CDN).
/// Converts a single `PlotData` chart into an RFC-4180 CSV string suitable for Python (pandas),
/// MATLAB (`readtable`), Excel, or Origin.
pub fn plot_to_csv(p: &crate::model::PlotData) -> String {
    let esc = |s: &str| -> String {
        if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let x_header = if p.xlabel.trim().is_empty() { "x" } else { p.xlabel.trim() };
    let mut out = String::new();
    out.push_str(&esc(x_header));
    for s in &p.series {
        out.push(',');
        out.push_str(&esc(&s.name));
    }
    out.push('\n');
    let n_rows = p
        .x
        .len()
        .max(p.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
    for i in 0..n_rows {
        let x_val = p
            .x
            .get(i)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("{}", i + 1));
        out.push_str(&esc(&x_val));
        for s in &p.series {
            out.push(',');
            if let Some(Some(v)) = s.values.get(i) {
                out.push_str(&format!("{v}"));
            }
        }
        out.push('\n');
    }
    out
}

/// Writes one `.csv` file per chart into `dir` and returns the written paths.
pub fn write_plots_csv(
    plots: &[crate::model::PlotData],
    dir: &std::path::Path,
) -> Result<Vec<std::path::PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let mut paths = Vec::with_capacity(plots.len());
    for (idx, p) in plots.iter().enumerate() {
        let slug: String = p
            .title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
            .split('_')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("_");
        let base = if slug.is_empty() { format!("plot_{}", idx + 1) } else { slug };
        let path = dir.join(format!("{:02}_{base}.csv", idx + 1));
        std::fs::write(&path, plot_to_csv(p))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        paths.push(path);
    }
    Ok(paths)
}

pub fn plots_to_html(model_name: &str, subtitle: &str, plots: &[crate::model::PlotData]) -> String {
    let json = serde_json::to_string(plots).unwrap_or_else(|_| "[]".into()).replace("</", "<\\/");
    format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<title>{name} — FIRMA charts</title>
<script src="https://cdn.plot.ly/plotly-2.35.2.min.js"></script>
<style>
 body {{ margin: 0; font-family: Inter, "Segoe UI", sans-serif; background: #f1efea; color: #1d1c19; }}
 header {{ display: flex; justify-content: space-between; align-items: center; gap: 16px; padding: 18px 28px; background: #fdfcfa; color: #1d1c19; border-bottom: 1px solid #e6e3dc; }}
 header h1 {{ margin: 0; font-size: 20px; }} header p {{ margin: 4px 0 0; opacity: .85; font-size: 13px; }}
 main {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(560px, 1fr)); gap: 16px; padding: 20px 28px; }}
 .card {{ background: #fdfcfa; border: 1px solid #e6e3dc; border-radius: 12px; box-shadow: 0 1px 2px rgba(29,28,25,.04); overflow: hidden; }}
 .card-bar {{ display: flex; justify-content: flex-end; align-items: center; gap: 8px; padding: 8px 12px 0; }}
 .csv-btn {{ font: 500 12px/1 Inter, "Segoe UI", sans-serif; padding: 6px 11px; border-radius: 7px; border: 1px solid #d5d0c5; background: #f7f5f0; color: #1d1c19; cursor: pointer; transition: background .15s, border-color .15s; }}
 .csv-btn:hover {{ background: #ece8df; border-color: #b8b1a3; }}
 .chart {{ height: 400px; }}
</style></head>
<body>
<header>
  <div><h1>{name}</h1><p>{sub}</p></div>
  <button id="download-all-csv" class="csv-btn" title="Download CSV data for all charts">Download All CSV</button>
</header>
<main id="charts"></main>
<script>
{js}
const PLOTS = {json};
function csvEscape(v) {{
  const s = v === null || v === undefined ? "" : String(v);
  return /[",\r\n]/.test(s) ? '"' + s.replace(/"/g, '""') + '"' : s;
}}
function plotToCsv(p) {{
  const xLabel = (p.xlabel && p.xlabel.trim()) ? p.xlabel.trim() : "x";
  const header = [xLabel, ...p.series.map(s => s.name)].map(csvEscape).join(",");
  const nRows = Math.max(p.x.length, ...p.series.map(s => s.values.length), 0);
  const rows = [header];
  for (let i = 0; i < nRows; i++) {{
    const xVal = (p.x[i] !== undefined && p.x[i] !== "") ? p.x[i] : String(i + 1);
    const cols = [xVal, ...p.series.map(s => (s.values[i] === null || s.values[i] === undefined) ? "" : s.values[i])];
    rows.push(cols.map(csvEscape).join(","));
  }}
  return rows.join("\r\n") + "\r\n";
}}
function slugify(text, fallback) {{
  const s = (text || "").replace(/[^A-Za-z0-9]+/g, "_").replace(/^_+|_+$/g, "");
  return s || fallback;
}}
function downloadCsv(p, idx) {{
  const blob = new Blob([plotToCsv(p)], {{ type: "text/csv;charset=utf-8;" }});
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  const num = String(idx + 1).padStart(2, "0");
  a.href = url;
  a.download = `${{num}}_${{slugify(p.title, "plot_" + (idx + 1))}}.csv`;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}}
document.getElementById("download-all-csv").addEventListener("click", () => {{
  PLOTS.forEach((p, idx) => setTimeout(() => downloadCsv(p, idx), idx * 150));
}});
PLOTS.forEach((p, idx) => {{
  const card = document.createElement("div"); card.className = "card";
  const bar = document.createElement("div"); bar.className = "card-bar";
  const btn = document.createElement("button"); btn.className = "csv-btn";
  btn.textContent = "Download CSV";
  btn.title = "Download chart data as .csv for Python, MATLAB, or Excel";
  btn.addEventListener("click", () => downloadCsv(p, idx));
  bar.appendChild(btn);
  card.appendChild(bar);
  const div = document.createElement("div"); div.className = "chart"; card.appendChild(div);
  document.getElementById("charts").appendChild(card);
  const f = plotToPlotly(p);
  Plotly.newPlot(div, f.data, f.layout, {{ responsive: true, displaylogo: false }});
}});
</script>
</body></html>
"#,
        name = html_escape(model_name),
        sub = html_escape(subtitle),
        js = PLOT_JS,
        json = json
    )
}
