//! Grounded AI Verification & Model Context Protocol (MCP) JSON-RPC 2.0 Interface
//! Inspired by AMPL AI & AMPL MCP Knowledge Server (https://ampl.com/ai/).
//!
//! Eliminates LLM modeling hallucinations by validating generated `.frm` models directly
//! against the real FIRMA parser, compiler, and FOSI solver registry.

use firma_fosi::{discover_all_solvers, solve_with_fosi, BridgeConfig};
use firma_ir::{compile_program, CompileContext};
use firma_syntax::parse_firma;
use firma_uncertainty::{reformulate_robust, RobustConfig};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelValidationReport {
    pub valid: bool,
    pub model_name: Option<String>,
    pub problem_class: Option<String>,
    pub n_vars: usize,
    pub n_constraints: usize,
    pub n_soc_cones: usize,
    pub n_psd_cones: usize,
    pub recommended_solvers: Vec<String>,
    pub error: Option<String>,
}

/// Verifies an AI-generated or user-authored `.frm` model with the real FIRMA compiler.
pub fn validate_model_source(source: &str) -> ModelValidationReport {
    let prog = match parse_firma(source) {
        Ok(p) => p,
        Err(e) => {
            return ModelValidationReport {
                valid: false,
                model_name: None,
                problem_class: None,
                n_vars: 0,
                n_constraints: 0,
                n_soc_cones: 0,
                n_psd_cones: 0,
                recommended_solvers: vec![],
                error: Some(format!("Syntax error: {e}")),
            }
        }
    };
    let model = match compile_program(&prog, CompileContext::default()) {
        Ok(m) => m,
        Err(e) => {
            return ModelValidationReport {
                valid: false,
                model_name: None,
                problem_class: None,
                n_vars: 0,
                n_constraints: 0,
                n_soc_cones: 0,
                n_psd_cones: 0,
                recommended_solvers: vec![],
                error: Some(format!("Compilation error: {e}")),
            }
        }
    };
    let solvers = discover_all_solvers();
    let recommended_solvers: Vec<String> = solvers
        .into_iter()
        .filter(|s| s.available && s.supported_classes.contains(&model.problem_class))
        .map(|s| s.id)
        .collect();

    ModelValidationReport {
        valid: true,
        model_name: Some(model.name),
        problem_class: Some(model.problem_class.as_str().to_string()),
        n_vars: model.vars.len(),
        n_constraints: model.constraints.len(),
        n_soc_cones: model.soc_cones.len(),
        n_psd_cones: model.psd_cones.len(),
        recommended_solvers,
        error: None,
    }
}

/// Handles a JSON-RPC 2.0 MCP request (`initialize`, `tools/list`, `tools/call`).
pub fn handle_mcp_jsonrpc(req: &Value) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "serverInfo": { "name": "firma-engine-mcp", "version": "0.3.0" },
                "capabilities": { "tools": {} }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "firma_validate",
                        "description": "Parse and compile a FIRMA (.frm) algebraic model and return verified problem class, dimensions, and recommended solvers.",
                        "inputSchema": {
                            "type": "object",
                            "properties": { "source": { "type": "string" } },
                            "required": ["source"]
                        }
                    },
                    {
                        "name": "firma_solve",
                        "description": "Compile and solve a FIRMA (.frm) optimization model using FOSI (auto or named solver).",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "source": { "type": "string" },
                                "solver": { "type": "string" }
                            },
                            "required": ["source"]
                        }
                    },
                    {
                        "name": "firma_robust_solve",
                        "description": "Reformulate and solve a FIRMA model under parameter uncertainty (Box, Budgeted, Ellipsoidal, ChanceGaussian, DistributionallyRobust).",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "source": { "type": "string" },
                                "solver": { "type": "string" },
                                "robust_config": { "type": "object" }
                            },
                            "required": ["source"]
                        }
                    },
                    {
                        "name": "firma_list_solvers",
                        "description": "List all discovered native, open-source, commercial plugin, MP-driver, and GPU solvers in FIRMA FOSI.",
                        "inputSchema": { "type": "object", "properties": {} }
                    }
                ]
            }
        }),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let tool = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));

            let payload = match tool {
                "firma_validate" => {
                    let src = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
                    serde_json::to_value(validate_model_source(src)).unwrap_or(Value::Null)
                }
                "firma_list_solvers" => {
                    serde_json::to_value(discover_all_solvers()).unwrap_or(Value::Null)
                }
                "firma_solve" => {
                    let src = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
                    let solver = args.get("solver").and_then(|v| v.as_str()).unwrap_or("auto");
                    match parse_firma(src)
                        .map_err(|e| e.to_string())
                        .and_then(|p| compile_program(&p, CompileContext::default()).map_err(|e| e.to_string()))
                    {
                        Ok(model) => {
                            let resp = solve_with_fosi(&model, solver, &BridgeConfig { enable_outer_approximation: true, ..Default::default() });
                            serde_json::to_value(resp).unwrap_or(Value::Null)
                        }
                        Err(e) => json!({ "error": e }),
                    }
                }
                "firma_robust_solve" => {
                    let src = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
                    let solver = args.get("solver").and_then(|v| v.as_str()).unwrap_or("auto");
                    let rcfg: RobustConfig = args
                        .get("robust_config")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default();
                    match parse_firma(src)
                        .map_err(|e| e.to_string())
                        .and_then(|p| compile_program(&p, CompileContext::default()).map_err(|e| e.to_string()))
                    {
                        Ok(model) => {
                            let (rm, rep) = reformulate_robust(&model, &rcfg);
                            let resp = solve_with_fosi(&rm, solver, &BridgeConfig { enable_outer_approximation: true, ..Default::default() });
                            json!({ "robust_report": rep, "solution": resp })
                        }
                        Err(e) => json!({ "error": e }),
                    }
                }
                _ => json!({ "error": format!("Unknown MCP tool '{tool}'") }),
            };

            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": payload.to_string() }]
                }
            })
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_lists_tools_and_validates_model() {
        let list_resp = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}));
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 4);

        let rep = validate_model_source("model T\nvars\n x >= 0\nminimize Z: x\nend\nsolve T");
        assert!(rep.valid);
        assert_eq!(rep.problem_class.as_deref(), Some("LP"));
    }
}
