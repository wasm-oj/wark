#![cfg(feature = "cli")]

mod common;

use common::{normalize_stdout, setup_server_env};
use proptest::prelude::*;
use sha256::digest;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use wark::judger::io_fast::FastIOJudgeSpec;
use wark::judger::{Input, Judger, Output};

fn io_fast_spec(
    input: Option<&str>,
    input_url: Option<&str>,
    output_hash: &str,
    cost: u64,
    memory: u32,
) -> FastIOJudgeSpec {
    FastIOJudgeSpec {
        input: input.map(ToOwned::to_owned),
        input_url: input_url.map(ToOwned::to_owned),
        input_auth: None,
        output_hash: output_hash.to_string(),
        cost,
        memory,
    }
}

fn spawn_http_input_server(body: &'static str) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("must bind callback listener");
    let addr = listener
        .local_addr()
        .expect("listener should have local address");
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("must accept one request");
        let mut buffer = [0_u8; 4096];
        let read = stream.read(&mut buffer).expect("must read request");
        let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
        let _ = tx.send(request);

        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream
            .write_all(response.as_bytes())
            .expect("must write response");
    });

    (format!("http://{addr}/input"), rx)
}

#[tokio::test]
async fn check_spec_accepts_valid_boundaries() {
    let spec = io_fast_spec(Some("abc"), None, &digest(""), 1_000_000_000, 2048);
    assert!(spec.check_spec().await.is_ok());
}

#[tokio::test]
async fn check_spec_rejects_cost_out_of_range() {
    let spec = io_fast_spec(Some("abc"), None, &digest(""), 1_000_000_001, 1);
    let error = spec
        .check_spec()
        .await
        .expect_err("cost above 1_000_000_000 must fail");
    assert!(error.contains("Invalid cost limit"));
}

#[tokio::test]
async fn check_spec_rejects_memory_out_of_range() {
    let spec = io_fast_spec(Some("abc"), None, &digest(""), 1, 2049);
    let error = spec
        .check_spec()
        .await
        .expect_err("memory above 2048 must fail");
    assert!(error.contains("Invalid memory limit"));
}

#[tokio::test]
async fn check_spec_requires_input_or_url() {
    let spec = io_fast_spec(None, None, &digest(""), 1, 1);
    let error = spec
        .check_spec()
        .await
        .expect_err("missing both input and input_url must fail");
    assert!(error.contains("Must provide either input or input_url"));
}

#[tokio::test]
async fn make_input_uses_inline_input() {
    let spec = io_fast_spec(Some("inline"), None, &digest(""), 10, 1);
    let input = spec
        .make_input()
        .await
        .expect("inline input should succeed");
    assert_eq!(input.stdin, "inline");
}

#[tokio::test]
async fn make_input_fetches_remote_input() {
    setup_server_env();
    let (url, requests) = spawn_http_input_server("remote-data");
    let spec = io_fast_spec(None, Some(&url), &digest(""), 10, 1);
    let input = spec
        .make_input()
        .await
        .expect("remote input should be fetched");
    assert_eq!(input.stdin, "remote-data");

    let request = requests
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("server should receive request");
    assert!(request.starts_with("GET /input HTTP/1.1"));
}

#[tokio::test]
async fn make_input_without_sources_returns_error() {
    let spec = io_fast_spec(None, None, &digest(""), 10, 1);
    let error = spec
        .make_input()
        .await
        .expect_err("input generation must fail without input or input_url");
    assert!(error.contains("Must provide either input or input_url"));
}

#[tokio::test]
async fn judge_output_accepts_normalized_output() {
    let normalized = normalize_stdout("a  \n b\n\n");
    let spec = io_fast_spec(Some(""), None, &digest(normalized.as_bytes()), 10, 1);
    let output = Output {
        stdout: "a\n b   \n\n".to_string(),
        stderr: String::new(),
    };

    assert!(
        spec.judge_output(
            &Input {
                stdin: String::new()
            },
            &output
        )
        .await
        .is_ok()
    );
}

#[tokio::test]
async fn judge_output_rejects_hash_mismatch() {
    let spec = io_fast_spec(Some(""), None, &digest("expected"), 10, 1);
    let output = Output {
        stdout: "actual".to_string(),
        stderr: String::new(),
    };
    let error = spec
        .judge_output(
            &Input {
                stdin: String::new(),
            },
            &output,
        )
        .await
        .expect_err("mismatched output hash must fail");
    assert!(error.contains("Output hash mismatch"));
}

#[test]
fn limits_match_spec() {
    let spec = io_fast_spec(Some("x"), None, &digest(""), 123, 45);
    assert_eq!(spec.limits(), (123, 45));
}

proptest! {
    #[test]
    fn normalization_property_holds(
        base in "[ -~\\n\\t]{0,64}",
        pad in "[ \\n\\t]{0,16}",
    ) {
        let normalized = normalize_stdout(&base);
        let spec = io_fast_spec(Some(""), None, &digest(normalized.as_bytes()), 10, 1);
        let output = Output {
            stdout: format!("{base}{pad}"),
            stderr: String::new(),
        };
        let input = Input { stdin: String::new() };

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("must build runtime");
        let result = runtime.block_on(spec.judge_output(&input, &output));
        prop_assert!(result.is_ok());
    }

    #[test]
    fn spec_boundary_property_holds(cost in any::<u64>(), memory in any::<u32>()) {
        let spec = io_fast_spec(Some("x"), None, &digest(""), cost, memory);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("must build runtime");
        let result = runtime.block_on(spec.check_spec());

        if cost <= 1_000_000_000 && memory <= 2048 {
            prop_assert!(result.is_ok());
        } else {
            prop_assert!(result.is_err());
        }
    }
}
