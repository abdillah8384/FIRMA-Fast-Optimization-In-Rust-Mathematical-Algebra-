use serde::{Deserialize, Serialize};

use crate::token::Span;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncludeDecl {
    pub path: String,
    /// Optional alias for the included file's model: `import "model_a.frm" as A`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Program {
    /// External `.frm` files included via `include "file.frm"` or `import "file.frm" [as Alias]`.
    #[serde(default)]
    pub includes: Vec<IncludeDecl>,
    pub models: Vec<ModelDecl>,
    pub solves: Vec<SolveStmt>,
    /// `plot ...;` statements, drawn after the solve (or before it when they only use data).
    #[serde(default)]
    pub plots: Vec<PlotStmt>,
}

/// `plot <kind> <expr> [as "label"], ... [over i [in I]] [by j [in J]] [{ title: "..." }];`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotStmt {
    pub kind: String,
    pub series: Vec<PlotSeriesExpr>,
    pub over: Option<IndexBinding>,
    pub by: Option<IndexBinding>,
    pub options: Vec<(String, OptionValue)>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotSeriesExpr {
    pub expr: Expr,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDecl {
    pub name: String,
    pub items: Vec<ModelItem>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ModelItem {
    Include(IncludeDecl),
    DataLoad(DataLoadDecl),
    Set(SetDecl),
    Param(ParamDecl),
    Var(VarDecl),
    Objective(ObjectiveDecl),
    SubjectTo(Vec<ConstraintDecl>),
    Stage(StageDecl),
    Follower(FollowerDecl),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataLoadDecl {
    pub path: String,
    pub sheet: Option<String>,
    pub alias: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataSourceRef {
    pub file: String,
    pub sheet: Option<String>,
    pub column: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetDecl {
    pub name: String,
    pub value: Option<SetExpr>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SetExpr {
    Range(Box<Expr>, Box<Expr>),
    Literal(Vec<SetElement>),
    FromData(DataSourceRef),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SetElement {
    Str(String),
    Int(i64),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParamDecl {
    pub name: String,
    pub domains: Vec<IndexDomain>,
    pub value: Option<ParamValue>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ParamValue {
    Scalar(Expr),
    Vector(Vec<Expr>),
    Matrix(Vec<Vec<Expr>>),
    FromData(DataSourceRef),
    /// `a[I] = {seattle: 350, san_diego: 600}` or `d[I,J] = {(seattle, chicago): 1.7, ...}`:
    /// values by element label, independent of set order. Unlisted entries are 0.
    Keyed(Vec<(Vec<String>, Expr)>),
    /// `c[i in I, j in J] = f * d[i,j] / 1000`: one value per index tuple, computed from a formula.
    Formula { vars: Vec<String>, expr: Expr },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum VarDomain {
    Continuous,
    Binary,
    Integer,
    Symmetric,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VarDecl {
    pub name: String,
    pub indices: Vec<IndexBinding>,
    pub domain: VarDomain,
    pub lower: Option<Expr>,
    pub upper: Option<Expr>,
    /// Optional starting point `:= expr` (evaluated per index; NLP solvers use it as x0).
    #[serde(default)]
    pub init: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexDomain {
    pub set_expr: IndexSetSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IndexSetSpec {
    Named(String),
    Range(Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexBinding {
    pub var: Option<String>,
    pub set: IndexSetSpec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObjSense {
    Minimize,
    Maximize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectiveDecl {
    pub sense: ObjSense,
    pub name: Option<String>,
    pub expr: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompOp {
    Le,
    Ge,
    Eq,
    GePsd,
    LePsd,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConstraintDecl {
    pub name: String,
    pub indices: Vec<IndexBinding>,
    pub guard: Option<Expr>,
    pub lhs: Expr,
    pub op: CompOp,
    pub rhs: Expr,
    /// Optional chained bound, e.g. `a <= x <= b`
    pub chained: Option<(CompOp, Expr)>,
    /// Optional dual variable name (used in Bi-Level follower constraints)
    pub dual: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageDecl {
    pub stage_num: u32,
    pub scenario_binding: Option<IndexBinding>,
    pub items: Vec<ModelItem>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowerDecl {
    pub name: String,
    pub given_vars: Vec<String>,
    pub items: Vec<ModelItem>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolveStmt {
    pub model: String,
    pub solver: String,
    pub options: Vec<(String, OptionValue)>,
    pub span: Span,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum OptionValue {
    Number(f64),
    Ident(String),
    String(String),
    Bool(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Eq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Expr {
    Number(f64),
    StringLit(String),
    Ident(String),
    FieldAccess {
        base: String,
        field: String,
    },
    /// Cross-model indexed reference, e.g. `ModelA.x[i, t]`.
    QualifiedIndexed {
        model: String,
        name: String,
        indices: Vec<Expr>,
    },
    Indexed {
        name: String,
        indices: Vec<Expr>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Sum {
        bindings: Vec<IndexBinding>,
        guard: Option<Box<Expr>>,
        body: Box<Expr>,
    },
    Expectation {
        binding: IndexBinding,
        body: Box<Expr>,
    },
    Cvar {
        alpha: Box<Expr>,
        binding: IndexBinding,
        body: Box<Expr>,
    },
    Call {
        func: String,
        args: Vec<Expr>,
    },
}
