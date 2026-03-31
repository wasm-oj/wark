use super::jwt;
use crate::config;
use crate::run;
use crate::run::RunRequest;
use base64::{Engine as _, engine::general_purpose};
use rocket::serde::{
    Deserialize, Serialize,
    json::{Error, Json},
};
use rocket::tokio::task;

// Define a struct to represent incoming code submissions
#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "rocket::serde")]
pub struct Submission {
    wasm: String,
    input: String,
    cost: u64,
    memory: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "rocket::serde")]
pub struct ExecutionResult {
    success: bool,
    cost: Option<u64>,
    memory: Option<u32>,
    stdout: Option<String>,
    stderr: Option<String>,
    message: Option<String>,
    code: Option<String>,
}

fn error_result(code: impl Into<String>, message: impl Into<String>) -> Json<ExecutionResult> {
    Json(ExecutionResult {
        success: false,
        cost: None,
        memory: None,
        stdout: None,
        stderr: None,
        message: Some(message.into()),
        code: Some(code.into()),
    })
}

// Define a Rocket route to handle incoming code submissions
#[post("/run", format = "json", data = "<submission>")]
pub async fn execute(
    _token: jwt::Token,
    submission: Result<Json<Submission>, Error<'_>>,
) -> Json<ExecutionResult> {
    let submission = match submission {
        Ok(submission) => submission.into_inner(),
        Err(e) => {
            return error_result(
                "INVALID_SUBMISSION_JSON",
                format!("Invalid submission. Error parsing JSON: {e}"),
            );
        }
    };

    let config = match config::get() {
        Ok(config) => config,
        Err(err) => return error_result("CONFIG_ERROR", err.to_string()),
    };

    if submission.cost > config.max_cost() {
        return error_result("INVALID_COST_LIMIT", "Invalid cost limit");
    }

    if submission.memory > config.max_memory() {
        return error_result("INVALID_MEMORY_LIMIT", "Invalid memory limit");
    }

    let wasm = match general_purpose::STANDARD.decode(submission.wasm.as_bytes()) {
        Ok(wasm) => wasm.into_boxed_slice(),
        Err(_) => {
            return error_result("INVALID_WASM_BASE64", "Invalid wasm");
        }
    };

    let handle = task::spawn_blocking(move || {
        run::run(RunRequest {
            wasm,
            input: submission.input,
            budget: submission.cost,
            mem: submission.memory,
        })
    });

    let result = match handle.await {
        Ok(result) => result,
        Err(err) => return error_result("TASK_JOIN_ERROR", err.to_string()),
    };

    match result {
        Ok(result) => Json(ExecutionResult {
            success: true,
            cost: Some(result.cost),
            memory: Some(result.memory),
            stdout: Some(String::from_utf8_lossy(&result.stdout).into_owned()),
            stderr: Some(String::from_utf8_lossy(&result.stderr).into_owned()),
            message: None,
            code: None,
        }),
        Err(err) => error_result(err.code(), format!("{err:?}")),
    }
}
