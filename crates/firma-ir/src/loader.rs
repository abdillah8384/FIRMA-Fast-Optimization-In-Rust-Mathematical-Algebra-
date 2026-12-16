//! External `.frm` file loader and recursive `include` / `import` resolver.
//!
//! Supports:
//! - Top-level `include "other.frm"` and `import "other.frm" [as Alias]` to compose multiple
//!   `.frm` files, share models, chain sequential solves, and draw cross-model `plot` statements.
//! - In-model `include "shared_data.frm"` inside `model ... end` to splice shared `sets`,
//!   `params`, `vars`, or constraints from another `.frm` file.
//! - Automatic cycle detection, diamond-include deduplication, and rebasing of relative
//!   `csv(...)` / `xlsx(...)` data paths in included files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use firma_syntax::{
    parse_firma, IncludeDecl, ModelDecl, ModelItem, ParamValue, Program, SetExpr, SolveStmt,
};

use crate::compiler::CompileError;

/// Loads a `.frm` file from disk, parses it, and recursively resolves all `include`/`import`
/// directives relative to each file's directory.
pub fn load_program_file(path: &Path) -> Result<Program, CompileError> {
    let src = std::fs::read_to_string(path)
        .map_err(|e| CompileError(format!("cannot read {}: {e}", path.display())))?;
    let prog = parse_firma(&src)
        .map_err(|e| CompileError(format!("{}: syntax error, {e}", path.display())))?;
    let canon = canonical_or_clean(path);
    let mut visiting = HashSet::new();
    let mut loaded = HashSet::new();
    visiting.insert(canon.clone());
    let resolved = resolve_inner(&prog, path.parent(), &mut visiting, &mut loaded)?;
    visiting.remove(&canon);
    loaded.insert(canon);
    Ok(resolved)
}

/// Resolves all `include` / `import` directives in an already-parsed `Program`.
pub fn resolve_program_includes(
    program: &Program,
    base_dir: Option<&Path>,
) -> Result<Program, CompileError> {
    if program.includes.is_empty()
        && !program
            .models
            .iter()
            .any(|m| m.items.iter().any(|it| matches!(it, ModelItem::Include(_))))
    {
        return Ok(program.clone());
    }
    let mut visiting = HashSet::new();
    let mut loaded = HashSet::new();
    resolve_inner(program, base_dir, &mut visiting, &mut loaded)
}

fn canonical_or_clean(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn resolve_path(raw: &str, base_dir: Option<&Path>) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else if let Some(dir) = base_dir {
        dir.join(p)
    } else {
        p
    }
}

fn resolve_inner(
    program: &Program,
    base_dir: Option<&Path>,
    visiting: &mut HashSet<PathBuf>,
    loaded: &mut HashSet<PathBuf>,
) -> Result<Program, CompileError> {
    let mut models: Vec<ModelDecl> = Vec::new();
    let mut solves: Vec<SolveStmt> = Vec::new();
    let mut plots = Vec::new();

    // 1. Resolve top-level includes/imports first (so included models are available in order).
    for inc in &program.includes {
        let target = resolve_path(&inc.path, base_dir);
        let canon = canonical_or_clean(&target);
        if visiting.contains(&canon) {
            return Err(CompileError(format!(
                "Circular include detected: '{}'",
                target.display()
            )));
        }
        // Skip already-loaded file unless an explicit alias was requested.
        if loaded.contains(&canon) && inc.alias.is_none() {
            continue;
        }
        let src = std::fs::read_to_string(&target).map_err(|e| {
            CompileError(format!(
                "cannot include '{}' (resolved to {}): {e}",
                inc.path,
                target.display()
            ))
        })?;
        let mut child = parse_firma(&src).map_err(|e| {
            CompileError(format!("{}: syntax error, {e}", target.display()))
        })?;
        if let Some(child_dir) = target.parent() {
            rebase_data_paths(&mut child, child_dir);
        }
        visiting.insert(canon.clone());
        let mut child = resolve_inner(&child, target.parent(), visiting, loaded)?;
        visiting.remove(&canon);
        loaded.insert(canon);

        if let Some(alias) = &inc.alias {
            if child.models.len() == 1 {
                let orig = child.models[0].name.clone();
                child.models[0].name = alias.clone();
                for s in &mut child.solves {
                    if s.model == orig {
                        s.model = alias.clone();
                    }
                }
            } else if child.models.is_empty() {
                return Err(CompileError(format!(
                    "import \"{}\" as {}: included file defines no model to alias",
                    inc.path, alias
                )));
            } else {
                return Err(CompileError(format!(
                    "import \"{}\" as {}: included file defines {} models; omit `as` to import all by name",
                    inc.path,
                    alias,
                    child.models.len()
                )));
            }
        }

        for m in child.models {
            if models.iter().any(|existing| existing.name == m.name) {
                return Err(CompileError(format!(
                    "Duplicate model name '{}' from include '{}'",
                    m.name, inc.path
                )));
            }
            models.push(m);
        }
        solves.extend(child.solves);
        plots.extend(child.plots);
    }

    // 2. Append current file's own models (expanding any in-model `include` directives).
    for m in &program.models {
        let mut expanded = m.clone();
        expanded.items = expand_model_items(&m.items, base_dir, visiting)?;
        if models.iter().any(|existing| existing.name == expanded.name) {
            return Err(CompileError(format!(
                "Duplicate model name '{}'",
                expanded.name
            )));
        }
        models.push(expanded);
    }

    // 3. Merge solves: if the outer file explicitly solves a model that an included file also
    //    solved, keep the outer file's `solve` (with its solver/options) in place.
    let outer_solve_models: HashSet<&str> =
        program.solves.iter().map(|s| s.model.as_str()).collect();
    solves.retain(|s| !outer_solve_models.contains(s.model.as_str()));
    solves.extend(program.solves.iter().cloned());

    // 4. Plots: if the outer file defines its own `plot` statements, use those (avoiding
    //    cluttering or conflicting with standalone plots from included model files); otherwise
    //    keep the included plots.
    if !program.plots.is_empty() {
        plots = program.plots.clone();
    }

    Ok(Program {
        includes: Vec::new(),
        models,
        solves,
        plots,
    })
}

/// Expands `ModelItem::Include` inside a `model ... end` body by splicing items from the
/// referenced `.frm` file (supports either a `model ... end` file or a bare fragment file with
/// `sets`/`params`/`vars`/`subject to`).
fn expand_model_items(
    items: &[ModelItem],
    base_dir: Option<&Path>,
    visiting: &mut HashSet<PathBuf>,
) -> Result<Vec<ModelItem>, CompileError> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            ModelItem::Include(IncludeDecl { path, .. }) => {
                let target = resolve_path(path, base_dir);
                let canon = canonical_or_clean(&target);
                if visiting.contains(&canon) {
                    return Err(CompileError(format!(
                        "Circular include detected: '{}'",
                        target.display()
                    )));
                }
                let src = std::fs::read_to_string(&target).map_err(|e| {
                    CompileError(format!(
                        "cannot include '{}' (resolved to {}): {e}",
                        path,
                        target.display()
                    ))
                })?;
                let mut parsed = match parse_firma(&src) {
                    Ok(p) => p,
                    Err(_) => {
                        let wrapped = format!("model __fragment__\n{src}\nend\n");
                        parse_firma(&wrapped).map_err(|e| {
                            CompileError(format!("{}: syntax error, {e}", target.display()))
                        })?
                    }
                };
                if let Some(child_dir) = target.parent() {
                    rebase_data_paths(&mut parsed, child_dir);
                }
                visiting.insert(canon.clone());
                for m in &parsed.models {
                    let expanded = expand_model_items(&m.items, target.parent(), visiting)?;
                    out.extend(expanded);
                }
                visiting.remove(&canon);
            }
            other => out.push(other.clone()),
        }
    }
    Ok(out)
}

/// Rebases relative `csv(...)` / `xlsx(...)` / `load` file paths in an included program so they
/// still resolve relative to the included file's own directory.
fn rebase_data_paths(program: &mut Program, dir: &Path) {
    let rebase = |file: &mut String| {
        let p = Path::new(file.as_str());
        if !p.is_absolute() {
            *file = dir.join(p).to_string_lossy().into_owned();
        }
    };
    fn walk_items(items: &mut [ModelItem], rebase: &dyn Fn(&mut String)) {
        for item in items {
            match item {
                ModelItem::DataLoad(d) => rebase(&mut d.path),
                ModelItem::Set(s) => {
                    if let Some(SetExpr::FromData(r)) = &mut s.value {
                        rebase(&mut r.file);
                    }
                }
                ModelItem::Param(p) => {
                    if let Some(ParamValue::FromData(r)) = &mut p.value {
                        rebase(&mut r.file);
                    }
                }
                ModelItem::Stage(st) => walk_items(&mut st.items, rebase),
                ModelItem::Follower(fl) => walk_items(&mut fl.items, rebase),
                _ => {}
            }
        }
    }
    for m in &mut program.models {
        walk_items(&mut m.items, &rebase);
    }
}
