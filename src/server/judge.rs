use super::jwt;
use crate::judger::{JudgeSpec, Judger, Output};
use crate::run::{self, RunRequest};
use base64::Engine;
use base64::engine::general_purpose;
use reqwest::Client;
use rocket::serde::{
    Deserialize, Serialize,
    json::{Error, Json},
};
use rocket::tokio::task;

#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "rocket::serde")]
pub struct JudgeSubmission {
    /// The base64-encoded WebAssembly binary
    wasm: String,
    /// Judge specifications
    specs: Vec<JudgeSpec>,
    /// Callback URL to send the results to (optional)
    callback: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "rocket::serde")]
#[serde(tag = "type", content = "reason")]
pub enum JudgeException {
    Spec(String),
    Input(String),
    Execution(String),
    Output(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "rocket::serde")]
pub struct JudgeResult {
    success: bool,
    cost: Option<u64>,
    memory: Option<u32>,
    message: Option<String>,
    exception: Option<JudgeException>,
    code: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "rocket::serde")]
pub struct JudgeResults {
    results: Vec<JudgeResult>,
    error: Option<String>,
    code: Option<String>,
}

fn top_level_error(code: impl Into<String>, error: impl Into<String>) -> Json<JudgeResults> {
    Json(JudgeResults {
        results: vec![],
        error: Some(error.into()),
        code: Some(code.into()),
    })
}

fn result_error(
    code: impl Into<String>,
    exception: JudgeException,
    message: Option<String>,
    cost: Option<u64>,
    memory: Option<u32>,
) -> JudgeResult {
    JudgeResult {
        success: false,
        cost,
        memory,
        message,
        exception: Some(exception),
        code: Some(code.into()),
    }
}

#[post("/judge", format = "json", data = "<submission>")]
pub async fn judge(
    _token: jwt::Token,
    submission: Result<Json<JudgeSubmission>, Error<'_>>,
) -> Json<JudgeResults> {
    info!("Received judge request");
    let submission = match submission {
        Ok(submission) => submission.into_inner(),
        Err(err) => {
            info!("Bad judge request: {err}");
            return top_level_error(
                "INVALID_SUBMISSION_JSON",
                format!("Invalid submission. Error parsing JSON: {err}"),
            );
        }
    };

    let wasm = match general_purpose::STANDARD.decode(submission.wasm.as_bytes()) {
        Ok(wasm) => wasm.into_boxed_slice(),
        Err(_) => {
            info!("Bad judge request: invalid base64 encoding");
            return top_level_error(
                "INVALID_WASM_BASE64",
                "Invalid submission. Error decoding base64.",
            );
        }
    };

    if let Some(callback) = submission.callback {
        task::spawn(async move {
            let result = run_specs(wasm, submission.specs).await;
            let client = Client::new();
            match client.post(&callback).json(&result).send().await {
                Ok(res) => {
                    info!("Callback sent successfully. {} ({callback})", res.status());
                }
                Err(err) => {
                    error!("Error sending callback. {err} ({callback})");
                }
            }
        });

        Json(JudgeResults {
            results: vec![],
            error: None,
            code: None,
        })
    } else {
        Json(run_specs(wasm, submission.specs).await)
    }
}

async fn run_single_spec(wasm: Box<[u8]>, spec: JudgeSpec) -> JudgeResult {
    if let Err(err) = spec.check_spec().await {
        return result_error("SPEC_INVALID", JudgeException::Spec(err), None, None, None);
    }

    let input = match spec.make_input().await {
        Ok(input) => input,
        Err(err) => {
            return result_error("INPUT_ERROR", JudgeException::Input(err), None, None, None);
        }
    };
    let stdin = input.stdin.clone();
    let (cost_limit, memory_limit) = spec.limits();

    let execution = match task::spawn_blocking(move || {
        run::run(RunRequest {
            wasm,
            budget: cost_limit,
            mem: memory_limit,
            input: stdin,
        })
    })
    .await
    {
        Ok(result) => result,
        Err(err) => {
            return result_error(
                "TASK_JOIN_ERROR",
                JudgeException::Execution("Task join failed".to_string()),
                Some(err.to_string()),
                None,
                None,
            );
        }
    };

    match execution {
        Ok(result) => {
            let output = Output {
                stdout: String::from_utf8_lossy(&result.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&result.stderr).into_owned(),
            };

            if let Err(err) = spec.judge_output(&input, &output).await {
                return result_error(
                    "OUTPUT_MISMATCH",
                    JudgeException::Output(err),
                    None,
                    Some(result.cost),
                    Some(result.memory),
                );
            }

            JudgeResult {
                success: true,
                cost: Some(result.cost),
                memory: Some(result.memory),
                message: None,
                exception: None,
                code: None,
            }
        }
        Err(err) => result_error(
            err.code(),
            JudgeException::Execution(err.code().to_string()),
            Some(format!("{err:?}")),
            None,
            None,
        ),
    }
}

pub async fn run_specs(wasm: Box<[u8]>, specs: Vec<JudgeSpec>) -> JudgeResults {
    let mut tasks = Vec::with_capacity(specs.len());
    for spec in specs {
        let wasm = wasm.clone();
        tasks.push(task::spawn(
            async move { run_single_spec(wasm, spec).await },
        ));
    }

    let mut results = Vec::with_capacity(tasks.len());
    for task in tasks {
        match task.await {
            Ok(result) => results.push(result),
            Err(err) => results.push(result_error(
                "TASK_JOIN_ERROR",
                JudgeException::Execution("Task join failed".to_string()),
                Some(err.to_string()),
                None,
                None,
            )),
        }
    }

    JudgeResults {
        results,
        error: None,
        code: None,
    }
}
