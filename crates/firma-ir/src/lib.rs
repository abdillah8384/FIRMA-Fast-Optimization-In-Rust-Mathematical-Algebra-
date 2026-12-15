//! FIRMA IR Crate — Model Compilation, Data Loading (CSV/Excel), Automatic Reformulation, Exporters
//! Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

pub mod alloc;
pub mod compiler;
pub mod data_loader;
pub mod decompose;
pub mod export;
pub mod fxhash;
pub mod model;
pub mod nl;
pub mod nl_batch;

pub use compiler::{compile_program, CompileContext, CompileError};
pub use data_loader::{
    extract_column_numbers, extract_column_strings, load_tabular_file, ColumnStats, DataBinding,
    TabularDataset,
};
pub use export::{export_lp, export_mps, export_solution_csv, export_solution_xlsx, plots_to_html};
pub use model::*;
pub use nl::{NlFunc, NlpEvaluator, Op as NlOp, Tape};
