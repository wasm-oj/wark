use crate::run::{RunRequest, run};
use serde::Serialize;
use wasm_bindgen::prelude::*;

#[derive(Debug, Serialize)]
struct WebRunResponse {
    success: bool,
    cost: Option<u64>,
    memory: Option<u32>,
    stdout: Option<String>,
    stderr: Option<String>,
    operations: Option<std::collections::HashMap<String, u64>>,
    message: Option<String>,
    code: Option<String>,
}

#[wasm_bindgen]
pub fn run_wasi(
    module_bytes: Vec<u8>,
    budget: u64,
    mem: u32,
    input: String,
) -> Result<JsValue, JsValue> {
    let response = match run(RunRequest {
        wasm: module_bytes.into_boxed_slice(),
        budget,
        mem,
        input,
    }) {
        Ok(result) => WebRunResponse {
            success: true,
            cost: Some(result.cost),
            memory: Some(result.memory),
            stdout: Some(String::from_utf8_lossy(&result.stdout).into_owned()),
            stderr: Some(String::from_utf8_lossy(&result.stderr).into_owned()),
            operations: Some(result.operations),
            message: None,
            code: None,
        },
        Err(err) => WebRunResponse {
            success: false,
            cost: None,
            memory: None,
            stdout: None,
            stderr: None,
            operations: None,
            message: Some(format!("{err:?}")),
            code: Some(err.code().to_string()),
        },
    };

    serde_wasm_bindgen::to_value(&response)
        .map_err(|err| JsValue::from_str(&format!("failed to serialize response: {err}")))
}
