//! Fast parameter hot-patching for online optimization, Digital Twin telemetry updates,
//! and HPC hypercube scenario sweeps.

use std::collections::HashMap;

/// Replaces scalar parameter assignments (`name = <number>`) in a `.frm` source string
/// with live telemetry or scenario override values.
///
/// Supports both scalar params (`demand = 120`) and indexed entries inside map literals
/// (`{Seattle: 350, SanDiego: 600}` when override key is `a[Seattle]` or `Seattle`).
pub fn apply_param_overrides(source: &str, overrides: &HashMap<String, f64>) -> String {
    if overrides.is_empty() {
        return source.to_string();
    }

    let mut out_lines: Vec<String> = Vec::with_capacity(source.lines().count());
    for line in source.lines() {
        let mut current = line.to_string();
        let trimmed = current.trim();
        // Skip comments
        if trimmed.starts_with("//") || trimmed.starts_with('#') {
            out_lines.push(current);
            continue;
        }

        // Case 1: Scalar parameter line `  param_name = 123.45` (with optional trailing comment)
        if let Some(eq_pos) = current.find('=') {
            let lhs = current[..eq_pos].trim();
            // Avoid matching `==`, `<=`, `>=`, `:=`, or indexed defs like `a[I] = { ... }`
            let is_cmp = current[..eq_pos].ends_with('<')
                || current[..eq_pos].ends_with('>')
                || current[..eq_pos].ends_with('!')
                || current[..eq_pos].ends_with(':')
                || current[eq_pos + 1..].starts_with('=');
            if !is_cmp && !lhs.contains('[') && !lhs.contains(' ') {
                if let Some(&val) = overrides.get(lhs) {
                    let indent_len = current.len() - current.trim_start().len();
                    let indent = &current[..indent_len];
                    let comment = current[eq_pos + 1..]
                        .find("//")
                        .map(|c| &current[eq_pos + 1 + c..])
                        .unwrap_or("");
                    current = if comment.is_empty() {
                        format!("{indent}{lhs} = {val}")
                    } else {
                        format!("{indent}{lhs} = {val} {comment}")
                    };
                }
            }
        }

        // Case 2: Map-literal entry override `param[key]` -> replaces `key: <num>` inside `{ ... }`
        if current.contains('{') && current.contains('}') {
            for (k, &val) in overrides {
                if let Some((base, rest)) = k.split_once('[') {
                    let key = rest.trim_end_matches(']').trim();
                    let lhs_matches = current
                        .split('=')
                        .next()
                        .map(|l| l.trim().starts_with(base))
                        .unwrap_or(false);
                    if lhs_matches && !key.is_empty() {
                        current = replace_map_entry(&current, key, val);
                    }
                }
            }
        }

        out_lines.push(current);
    }

    out_lines.join("\n")
}

fn replace_map_entry(line: &str, key: &str, new_val: f64) -> String {
    let needle = format!("{key}:");
    let Some(pos) = line.find(&needle) else {
        return line.to_string();
    };
    let after_colon = pos + needle.len();
    let tail = &line[after_colon..];
    let end_rel = tail
        .find(|c: char| c == ',' || c == '}')
        .unwrap_or(tail.len());
    format!(
        "{}{} {}{}",
        &line[..pos],
        needle,
        new_val,
        &tail[end_rel..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_scalar_and_indexed_params() {
        let src = r#"
model Grid
sets
  I = {A, B}
params
  load = 100 // MW
  cap[I] = {A: 80, B: 90}
"#;
        let mut ov = HashMap::new();
        ov.insert("load".into(), 145.5);
        ov.insert("cap[A]".into(), 75.0);
        let patched = apply_param_overrides(src, &ov);
        assert!(patched.contains("load = 145.5 // MW"));
        assert!(patched.contains("A: 75, B: 90"));
    }
}
