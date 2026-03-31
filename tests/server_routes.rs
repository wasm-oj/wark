#![cfg(feature = "cli")]

mod common;

use base64::Engine;
use common::{fixture_wasm, jwt_token, setup_server_env};
use rocket::http::{ContentType, Header, Status};
use rocket::local::asynchronous::Client;
use serde_json::{Value, json};
use sha256::digest;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use wark::server;

async fn test_client() -> Client {
    setup_server_env();
    let rocket = server::core::rocket().expect("server config should be valid in tests");
    Client::tracked(rocket)
        .await
        .expect("rocket client must initialize")
}

fn auth_header() -> Header<'static> {
    Header::new(
        "Authorization",
        format!("Bearer {}", jwt_token("test-secret")),
    )
}

fn spawn_callback_receiver() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("must bind callback receiver");
    let addr = listener
        .local_addr()
        .expect("callback receiver must have local addr");
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("must accept callback");
        let mut request = Vec::new();
        let mut buf = [0_u8; 8192];
        let read = stream.read(&mut buf).expect("must read callback request");
        request.extend_from_slice(&buf[..read]);

        let request_text = String::from_utf8_lossy(&request).to_string();
        let body = request_text
            .split("\r\n\r\n")
            .nth(1)
            .unwrap_or_default()
            .to_string();
        let _ = tx.send(body);

        let response = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
        stream
            .write_all(response.as_bytes())
            .expect("must write callback response");
    });

    (format!("http://{addr}/callback"), rx)
}

#[rocket::async_test]
async fn auth_missing_token_returns_unauthorized() {
    let client = test_client().await;
    let response = client.get("/validate").dispatch().await;
    assert_eq!(response.status(), Status::Unauthorized);
}

#[rocket::async_test]
async fn auth_invalid_token_returns_unauthorized() {
    let client = test_client().await;
    let response = client
        .get("/validate")
        .header(Header::new("Authorization", "Bearer invalid-token"))
        .dispatch()
        .await;
    assert_eq!(response.status(), Status::Unauthorized);
}

#[rocket::async_test]
async fn run_route_rejects_invalid_json() {
    let client = test_client().await;
    let response = client
        .post("/run")
        .header(auth_header())
        .header(ContentType::JSON)
        .body("{invalid-json")
        .dispatch()
        .await;
    assert_eq!(response.status(), Status::Ok);

    let body: Value = response.into_json().await.expect("json body");
    assert_eq!(body["success"], false);
    assert_eq!(body["code"], "INVALID_SUBMISSION_JSON");
}

#[rocket::async_test]
async fn run_route_rejects_invalid_wasm_payload() {
    let client = test_client().await;
    let payload = json!({
        "cost": 1000,
        "memory": 32,
        "input": "",
        "wasm": "%%%not-base64%%%",
    });
    let response = client
        .post("/run")
        .header(auth_header())
        .header(ContentType::JSON)
        .body(payload.to_string())
        .dispatch()
        .await;
    let body: Value = response.into_json().await.expect("json body");
    assert_eq!(body["success"], false);
    assert_eq!(body["code"], "INVALID_WASM_BASE64");
}

#[rocket::async_test]
async fn run_route_rejects_out_of_range_limits() {
    let client = test_client().await;
    let wasm = base64::engine::general_purpose::STANDARD.encode(fixture_wasm("empty.wasm"));
    let payload = json!({
        "cost": 1_000_000_001_u64,
        "memory": 32,
        "input": "",
        "wasm": wasm,
    });
    let response = client
        .post("/run")
        .header(auth_header())
        .header(ContentType::JSON)
        .body(payload.to_string())
        .dispatch()
        .await;
    let body: Value = response.into_json().await.expect("json body");
    assert_eq!(body["success"], false);
    assert_eq!(body["code"], "INVALID_COST_LIMIT");
}

#[rocket::async_test]
async fn run_route_executes_valid_program() {
    let client = test_client().await;
    let wasm = base64::engine::general_purpose::STANDARD.encode(fixture_wasm("empty.wasm"));
    let payload = json!({
        "cost": 1_000_000_u64,
        "memory": 32,
        "input": "",
        "wasm": wasm,
    });
    let response = client
        .post("/run")
        .header(auth_header())
        .header(ContentType::JSON)
        .body(payload.to_string())
        .dispatch()
        .await;
    let body: Value = response.into_json().await.expect("json body");
    assert_eq!(body["success"], true);
    assert!(body["code"].is_null());
}

#[rocket::async_test]
async fn judge_route_rejects_invalid_submission_json() {
    let client = test_client().await;
    let response = client
        .post("/judge")
        .header(auth_header())
        .header(ContentType::JSON)
        .body("{invalid-json")
        .dispatch()
        .await;
    let body: Value = response.into_json().await.expect("json body");
    assert_eq!(body["code"], "INVALID_SUBMISSION_JSON");
}

#[rocket::async_test]
async fn judge_route_returns_spec_error_code() {
    let client = test_client().await;
    let wasm = base64::engine::general_purpose::STANDARD.encode(fixture_wasm("empty.wasm"));
    let payload = json!({
        "wasm": wasm,
        "specs": [{
            "judger": "IOFast",
            "output_hash": digest(""),
            "cost": 1_000_000_u64,
            "memory": 32
        }]
    });
    let response = client
        .post("/judge")
        .header(auth_header())
        .header(ContentType::JSON)
        .body(payload.to_string())
        .dispatch()
        .await;
    let body: Value = response.into_json().await.expect("json body");
    assert_eq!(body["results"][0]["success"], false);
    assert_eq!(body["results"][0]["code"], "SPEC_INVALID");
}

#[rocket::async_test]
async fn judge_route_callback_flow_posts_results() {
    let client = test_client().await;
    let (callback_url, callback_rx) = spawn_callback_receiver();
    let wasm = base64::engine::general_purpose::STANDARD.encode(fixture_wasm("empty.wasm"));
    let payload = json!({
        "wasm": wasm,
        "callback": callback_url,
        "specs": [{
            "judger": "IOFast",
            "input": "",
            "output_hash": digest(""),
            "cost": 1_000_000_u64,
            "memory": 32
        }]
    });

    let response = client
        .post("/judge")
        .header(auth_header())
        .header(ContentType::JSON)
        .body(payload.to_string())
        .dispatch()
        .await;
    let body: Value = response.into_json().await.expect("json body");
    assert_eq!(body["error"], Value::Null);
    assert_eq!(body["results"], json!([]));

    let callback_body = callback_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("callback should be received");
    assert!(callback_body.contains("\"results\""));
}
