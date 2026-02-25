mod common;

use common::fixture_wasm;
use wark::{RunError, RunRequest, run};
use wasmer_types::TrapCode;

fn run_in_runtime(request: RunRequest) -> Result<wark::RunResult, RunError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime should initialize");

    runtime.block_on(async move {
        tokio::task::spawn_blocking(move || run(request))
            .await
            .expect("spawn_blocking should join")
    })
}

fn run_fixture(
    name: &str,
    budget: u64,
    mem: u32,
    input: &str,
) -> Result<wark::RunResult, RunError> {
    run_in_runtime(RunRequest {
        wasm: fixture_wasm(name),
        budget,
        mem,
        input: input.to_string(),
    })
}

#[test]
fn empty_fixture_runs_successfully() {
    let result =
        run_fixture("empty.wasm", 1_000_000_000, 64, "").expect("empty fixture should run");
    assert!(result.cost <= 1_000_000_000);
    assert!(result.memory <= 64);
}

#[test]
fn random_fixture_output_is_deterministic() {
    let first = run_fixture("random.wasm", 1_000_000_000, 64, "").expect("first run must succeed");
    let second =
        run_fixture("random.wasm", 1_000_000_000, 64, "").expect("second run must succeed");
    assert_eq!(first.cost, second.cost);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stderr, second.stderr);
}

#[test]
fn random_fixture_reports_non_zero_metered_cost() {
    let result = run_fixture("random.wasm", 1_000_000_000, 64, "").expect("run should succeed");
    assert!(result.cost > 0);
}

#[test]
fn weighted_metering_charges_mul_more_than_add() {
    let add_wasm = wat::parse_str(
        r#"(module
            (type $exit_t (func (param i32)))
            (import "wasi_snapshot_preview1" "proc_exit" (func $proc_exit (type $exit_t)))
            (memory (export "memory") 1)
            (func (export "_start")
                i32.const 1
                i32.const 2
                i32.add
                drop
            )
        )"#,
    )
    .expect("add wat should compile");
    let mul_wasm = wat::parse_str(
        r#"(module
            (type $exit_t (func (param i32)))
            (import "wasi_snapshot_preview1" "proc_exit" (func $proc_exit (type $exit_t)))
            (memory (export "memory") 1)
            (func (export "_start")
                i32.const 1
                i32.const 2
                i32.mul
                drop
            )
        )"#,
    )
    .expect("mul wat should compile");

    let add = run_in_runtime(RunRequest {
        wasm: add_wasm.into_boxed_slice(),
        budget: 1_000_000,
        mem: 64,
        input: String::new(),
    })
    .expect("add run should succeed");
    let mul = run_in_runtime(RunRequest {
        wasm: mul_wasm.into_boxed_slice(),
        budget: 1_000_000,
        mem: 64,
        input: String::new(),
    })
    .expect("mul run should succeed");

    assert!(
        mul.cost > add.cost,
        "mul cost ({}) should be greater than add cost ({})",
        mul.cost,
        add.cost
    );
}

#[test]
fn sle_fixture_maps_to_spending_limit_error() {
    let error = run_fixture("sle.wasm", 10, 64, "").expect_err("sle fixture should exceed budget");
    match error {
        RunError::SpendingLimitExceeded(limit) => assert_eq!(limit, 10),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn invalid_wasm_bytes_map_to_compile_error() {
    let error = run_in_runtime(RunRequest {
        wasm: vec![0, 1, 2, 3, 4].into_boxed_slice(),
        budget: 100,
        mem: 64,
        input: String::new(),
    })
    .expect_err("invalid bytes should fail compile");

    assert!(matches!(error, RunError::CompileError(_)));
}

#[test]
fn trap_module_maps_to_trap_variant() {
    let wasm = wat::parse_str(
        r#"(module
            (type $exit_t (func (param i32)))
            (import "wasi_snapshot_preview1" "proc_exit" (func $proc_exit (type $exit_t)))
            (memory (export "memory") 1)
            (func (export "_start")
                i32.const 1
                i32.const 0
                i32.div_u
                drop
            )
        )"#,
    )
    .expect("wat should compile");

    let error = run_in_runtime(RunRequest {
        wasm: wasm.into_boxed_slice(),
        budget: 1_000_000,
        mem: 64,
        input: String::new(),
    })
    .expect_err("division by zero should trap");

    assert!(matches!(
        error,
        RunError::Trap(TrapCode::IntegerDivisionByZero)
    ));
}

#[test]
fn module_minimum_memory_over_limit_reports_memory_related_error() {
    let wasm = wat::parse_str(
        r#"(module
            (type $exit_t (func (param i32)))
            (import "wasi_snapshot_preview1" "proc_exit" (func $proc_exit (type $exit_t)))
            (memory (export "memory") 32)
            (func (export "_start"))
        )"#,
    )
    .expect("wat should compile");

    let error = run_in_runtime(RunRequest {
        wasm: wasm.into_boxed_slice(),
        budget: 1_000_000,
        mem: 1,
        input: String::new(),
    })
    .expect_err("module minimum memory should exceed limit");

    match error {
        RunError::MemoryLimitExceeded(1) => {}
        RunError::CompileError(message) => {
            assert!(
                message.contains("memory limit") || message.contains("Minimum exceeds"),
                "compile error should indicate memory limit, got: {message}"
            );
        }
        other => panic!("unexpected error for memory limit test: {other:?}"),
    }
}

#[test]
fn successful_run_cost_stays_within_budget() {
    let budget = 50_000_000;
    let result = run_fixture("random.wasm", budget, 64, "").expect("run should succeed");
    assert!(result.cost <= budget);
}

#[test]
fn zero_budget_triggers_spending_limit() {
    let error =
        run_fixture("random.wasm", 0, 64, "").expect_err("zero budget should fail metering");
    match error {
        RunError::SpendingLimitExceeded(limit) => assert_eq!(limit, 0),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn budget_above_i64_range_is_rejected() {
    let error = run_fixture("empty.wasm", (i64::MAX as u64) + 1, 64, "")
        .expect_err("budget above i64 range must fail");
    match error {
        RunError::RuntimeError(message) => {
            assert!(message.contains("exceeds metering range (i64::MAX)"));
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn code_for_spending_limit_is_stable() {
    assert_eq!(
        RunError::SpendingLimitExceeded(1).code(),
        "SPENDING_LIMIT_EXCEEDED"
    );
}

#[test]
fn code_for_memory_limit_is_stable() {
    assert_eq!(
        RunError::MemoryLimitExceeded(1).code(),
        "MEMORY_LIMIT_EXCEEDED"
    );
}

#[test]
fn code_for_compile_error_is_stable() {
    assert_eq!(
        RunError::CompileError("x".to_string()).code(),
        "COMPILE_ERROR"
    );
}

#[test]
fn code_for_io_error_is_stable() {
    assert_eq!(RunError::IOError("x".to_string()).code(), "IO_ERROR");
}

#[test]
fn code_for_wasi_edge_errors_is_stable() {
    assert_eq!(RunError::UnknownWasiVersion.code(), "UNKNOWN_WASI_VERSION");
    assert_eq!(RunError::ThreadExit.code(), "WASI_THREAD_EXIT");
    assert_eq!(RunError::DeepSleep.code(), "WASI_DEEP_SLEEP");
}

fn splitmix64_fill(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed;
    let mut bytes = vec![0_u8; len];

    for chunk in bytes.chunks_mut(8) {
        let mut z = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        state = z;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let block = (z ^ (z >> 31)).to_le_bytes();
        chunk.copy_from_slice(&block[..chunk.len()]);
    }

    bytes
}

#[test]
fn wasi_random_get_is_deterministic_with_seed_zero() {
    let wasm = wat::parse_str(
        r#"(module
            (type $fd_write_t (func (param i32 i32 i32 i32) (result i32)))
            (type $random_get_t (func (param i32 i32) (result i32)))
            (type $exit_t (func (param i32)))
            (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (type $fd_write_t)))
            (import "wasi_snapshot_preview1" "random_get" (func $random_get (type $random_get_t)))
            (import "wasi_snapshot_preview1" "proc_exit" (func $proc_exit (type $exit_t)))
            (memory (export "memory") 1)
            (data (i32.const 0) "\08\00\00\00\10\00\00\00")
            (func (export "_start")
                i32.const 8
                i32.const 16
                call $random_get
                drop
                i32.const 1
                i32.const 0
                i32.const 1
                i32.const 24
                call $fd_write
                drop
            )
        )"#,
    )
    .expect("wat should compile");

    let first = run_in_runtime(RunRequest {
        wasm: wasm.clone().into_boxed_slice(),
        budget: 1_000_000,
        mem: 64,
        input: String::new(),
    })
    .expect("first run should succeed");
    let second = run_in_runtime(RunRequest {
        wasm: wasm.into_boxed_slice(),
        budget: 1_000_000,
        mem: 64,
        input: String::new(),
    })
    .expect("second run should succeed");

    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stdout, splitmix64_fill(0, 16));
}
