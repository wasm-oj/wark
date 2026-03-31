use criterion::{Criterion, criterion_group, criterion_main};
#[cfg(feature = "cli")]
use sha256::digest;
use std::fs;
use std::path::PathBuf;
use wark::{RunError, RunRequest, run};

fn fixture_wasm(name: &str) -> Box<[u8]> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("wasm")
        .join(name);
    fs::read(path)
        .unwrap_or_else(|err| panic!("failed to read benchmark fixture {name}: {err}"))
        .into_boxed_slice()
}

fn run_with_tokio_runtime(
    runtime: &tokio::runtime::Runtime,
    request: RunRequest,
) -> Result<wark::RunResult, RunError> {
    runtime.block_on(async move {
        tokio::task::spawn_blocking(move || run(request))
            .await
            .expect("spawn_blocking should join")
    })
}

fn bench_run_empty(c: &mut Criterion) {
    let wasm = fixture_wasm("empty.wasm");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime should initialize");
    c.bench_function("runtime/empty", |b| {
        b.iter(|| {
            let result = run_with_tokio_runtime(
                &runtime,
                RunRequest {
                    wasm: wasm.clone(),
                    budget: 1_000_000_000,
                    mem: 64,
                    input: String::new(),
                },
            );
            assert!(result.is_ok());
        });
    });
}

fn bench_run_random(c: &mut Criterion) {
    let wasm = fixture_wasm("random.wasm");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime should initialize");
    c.bench_function("runtime/random", |b| {
        b.iter(|| {
            let result = run_with_tokio_runtime(
                &runtime,
                RunRequest {
                    wasm: wasm.clone(),
                    budget: 1_000_000_000,
                    mem: 64,
                    input: String::new(),
                },
            );
            assert!(result.is_ok());
        });
    });
}

fn bench_run_sle(c: &mut Criterion) {
    let wasm = fixture_wasm("sle.wasm");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime should initialize");
    c.bench_function("runtime/sle_error", |b| {
        b.iter(|| {
            let result = run_with_tokio_runtime(
                &runtime,
                RunRequest {
                    wasm: wasm.clone(),
                    budget: 10,
                    mem: 64,
                    input: String::new(),
                },
            );
            assert!(matches!(result, Err(RunError::SpendingLimitExceeded(10))));
        });
    });
}

#[cfg(feature = "cli")]
fn bench_judger_pipeline(c: &mut Criterion) {
    use wark::judger::io_fast::FastIOJudgeSpec;
    use wark::judger::{Input, Judger, Output};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("must build runtime for judger benchmark");

    let spec = FastIOJudgeSpec {
        input: Some("42".to_string()),
        input_url: None,
        input_auth: None,
        output_hash: digest("42"),
        cost: 1_000_000,
        memory: 32,
    };

    c.bench_function("judge/io_fast_pipeline", |b| {
        b.iter(|| {
            runtime.block_on(async {
                spec.check_spec().await.expect("spec should be valid");
                let input = spec.make_input().await.expect("input should be generated");
                spec.judge_output(
                    &Input { stdin: input.stdin },
                    &Output {
                        stdout: "42".to_string(),
                        stderr: String::new(),
                    },
                )
                .await
                .expect("output should match");
            });
        });
    });
}

fn criterion_benches(c: &mut Criterion) {
    bench_run_empty(c);
    bench_run_random(c);
    bench_run_sle(c);
    #[cfg(feature = "cli")]
    bench_judger_pipeline(c);
}

criterion_group!(benches, criterion_benches);
criterion_main!(benches);
