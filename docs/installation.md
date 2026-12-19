# Installation

This guide shows how to install **FIRMA** (`firmac` CLI and **FIRMA Studio** desktop IDE) or build the Rust workspace from source, and verify that solvers are detected properly.

---

## Option 1 — Download prebuilt binaries (Windows x64)

1. Go to the [Releases](../../releases) page.
2. Download one or both of:
   - **`firmac-<version>-windows-x64.zip`** — the command-line compiler plus bundled solver libraries (`HiGHS 1.13`, `Ipopt 3.14` with MUMPS, and OpenBLAS).
   - **FIRMA Studio installer** — the desktop IDE for editing, solving, and plotting `.frm` models interactively.
3. Extract the `.zip` archive to a folder of your choice (for example, `C:\Tools\firma`).
4. *(Optional)* Add that folder to your Windows `PATH` so you can run `firmac` from any terminal.

Verify the installation:

```powershell
firmac --version
firmac solvers
```

---

## Option 2 — Build from source

### Prerequisites

- **Rust toolchain** (tested with Rust 1.100, edition 2021). Install via [rustup.rs](https://rustup.rs/).
- **Windows x64 solver libraries** are already included inside `solvers/bin` in this repository.

### Clone and build

```powershell
git clone https://github.com/abdillah8384/FIRMA-Fast-Optimization-In-Rust-for-Mathematics-and-Algebra-.git
cd FIRMA-Fast-Optimization-In-Rust-for-Mathematics-and-Algebra-

# Build the release CLI compiler (with full LTO optimization)
cargo build --release -p firma-cli
```

The compiled binary is written to:

```text
target\release\firmac.exe
```

### Verify the build

```powershell
target\release\firmac.exe run examples\01_unit_commitment_milp.frm
cargo test --workspace
```

---

## Checking available solvers

Run `firmac solvers` to list every bundled, native, external, and commercial solver visible to FIRMA:

```powershell
firmac solvers
```

If you have a licensed commercial solver (such as Gurobi, CPLEX, Xpress, COPT, MOSEK, KNITRO, or CONOPT), you can probe its shared library directly:

```powershell
firmac probe-plugin gurobi "C:\gurobi\win64\bin\gurobi110.dll"
```

See the [Solvers Guide](solvers.md) for the full compatibility table.

---

## Next steps

- **[Quickstart](quickstart.md)** — Write, check, solve, and plot your first `.frm` model.
- **[Modeling Guide](modeling.md)** — Learn sets, parameters, indexed constraints, and nonlinear syntax.
- **[Solvers](solvers.md)** — Understand auto-classification and solver options.
