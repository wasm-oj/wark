#![cfg(feature = "cli")]

mod common;

use assert_cmd::Command;
use common::fixture_path;
use predicates::str::contains;

fn base_run_command() -> Command {
    let mut command = assert_cmd::cargo::cargo_bin_cmd!("wark");
    command.arg("run").arg("--no-report");
    command
}

#[test]
fn run_empty_fixture_succeeds() {
    base_run_command()
        .arg("-i")
        .arg("")
        .arg(fixture_path("empty.wasm"))
        .assert()
        .success();
}

#[test]
fn run_supports_stdin_input_path() {
    base_run_command()
        .arg("-i")
        .arg("-")
        .arg(fixture_path("empty.wasm"))
        .write_stdin("stdin payload")
        .assert()
        .success();
}

#[test]
fn run_sle_fixture_returns_non_zero() {
    base_run_command()
        .arg("-i")
        .arg("")
        .arg("-c")
        .arg("10")
        .arg(fixture_path("sle.wasm"))
        .assert()
        .failure()
        .stderr(contains("SpendingLimitExceeded"));
}

#[test]
fn run_random_fixture_is_deterministic() {
    let first = base_run_command()
        .arg("-i")
        .arg("")
        .arg(fixture_path("random.wasm"))
        .output()
        .expect("first run should complete");
    assert!(first.status.success());

    let second = base_run_command()
        .arg("-i")
        .arg("")
        .arg(fixture_path("random.wasm"))
        .output()
        .expect("second run should complete");
    assert!(second.status.success());

    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn run_missing_module_reports_error() {
    base_run_command()
        .arg("-i")
        .arg("")
        .arg("wasm/does-not-exist.wasm")
        .assert()
        .failure()
        .stderr(contains("Failed to read wasm module"));
}
