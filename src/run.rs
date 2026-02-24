use crate::cost::{Cost, CostPoints, get_remaining_points};
use crate::deterministic_time::use_deterministic_time;
use crate::memory::LimitingTunables;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wasmer::sys::{BaseTunables, CompilerConfig, Cranelift, NativeEngineExt, Target};
use wasmer::{Engine, Instance, Memory, Module, Pages, Store};
use wasmer_types::TrapCode;
use wasmer_wasix::{Pipe, WasiEnv, WasiError, wasmer_wasix_types};

#[derive(Debug)]
pub struct RunRequest {
    /// The WebAssembly binary to run.
    pub wasm: Box<[u8]>,
    /// The budget limit of the program.
    pub budget: u64,
    /// The memory limit of the program, in MB.
    pub mem: u32,
    /// The input to the program.
    pub input: String,
}

#[derive(Debug)]
pub struct RunResult {
    /// The cost of the program.
    pub cost: u64,
    /// The memory usage of the program, in MB.
    pub memory: u32,
    /// The stdout of the program.
    pub stdout: Vec<u8>,
    /// The stderr of the program.
    pub stderr: Vec<u8>,
    /// The operations counts of the program. (instruction counts, not runtime costs)
    pub operations: std::collections::HashMap<String, u64>,
}

#[derive(Debug)]
pub enum RunError {
    SpendingLimitExceeded(u64),
    MemoryLimitExceeded(u32),
    Trap(TrapCode),
    WasiExit(wasmer_wasix_types::wasi::Errno),
    UnknownWasiVersion,
    ThreadExit,
    DeepSleep,
    DlSymbolResolutionFailed(String),
    RuntimeError(String),
    CompileError(String),
    IOError(String),
}

impl RunError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::SpendingLimitExceeded(_) => "SPENDING_LIMIT_EXCEEDED",
            Self::MemoryLimitExceeded(_) => "MEMORY_LIMIT_EXCEEDED",
            Self::Trap(_) => "TRAP",
            Self::WasiExit(_) => "WASI_EXIT",
            Self::UnknownWasiVersion => "UNKNOWN_WASI_VERSION",
            Self::ThreadExit => "WASI_THREAD_EXIT",
            Self::DeepSleep => "WASI_DEEP_SLEEP",
            Self::DlSymbolResolutionFailed(_) => "WASI_DLSYM_ERROR",
            Self::RuntimeError(_) => "RUNTIME_ERROR",
            Self::CompileError(_) => "COMPILE_ERROR",
            Self::IOError(_) => "IO_ERROR",
        }
    }
}

fn map_wasi_exit(errno: wasmer_wasix_types::wasi::Errno, mem: u32) -> Result<(), RunError> {
    match errno {
        wasmer_wasix_types::wasi::Errno::Success => Ok(()),
        wasmer_wasix_types::wasi::Errno::Toobig => Err(RunError::MemoryLimitExceeded(mem)),
        _ => Err(RunError::WasiExit(errno)),
    }
}

fn map_trap(trap: TrapCode, budget: u64, remaining_budget: CostPoints) -> RunError {
    match trap {
        TrapCode::StackOverflow
        | TrapCode::HeapAccessOutOfBounds
        | TrapCode::HeapMisaligned
        | TrapCode::TableAccessOutOfBounds
        | TrapCode::IndirectCallToNull
        | TrapCode::BadSignature
        | TrapCode::IntegerOverflow
        | TrapCode::IntegerDivisionByZero
        | TrapCode::BadConversionToInteger
        | TrapCode::UnalignedAtomic
        | TrapCode::UncaughtException
        | TrapCode::UninitializedExnRef
        | TrapCode::YieldOutsideAsyncContext => RunError::Trap(trap),
        TrapCode::UnreachableCodeReached => match remaining_budget {
            CostPoints::Remaining(_) => RunError::Trap(trap),
            CostPoints::Exhausted => RunError::SpendingLimitExceeded(budget),
        },
    }
}

fn drain_pipe(pipe: &mut Pipe) -> Vec<u8> {
    let mut output = Vec::new();
    let mut buffer = [0_u8; 8192];
    let mut idle_polls = 0_u8;

    loop {
        match pipe.try_read(&mut buffer) {
            Some(0) => break,
            Some(read) => {
                output.extend_from_slice(&buffer[..read]);
                idle_polls = 0;
            }
            None => {
                idle_polls = idle_polls.saturating_add(1);
                if idle_polls >= 5 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    output
}

pub fn run(request: RunRequest) -> Result<RunResult, RunError> {
    let RunRequest {
        wasm,
        budget,
        mem,
        input,
    } = request;

    let metering = Arc::new(Cost::new(budget));
    let mut compiler = Cranelift::default();
    compiler.push_middleware(metering.clone());

    let base = BaseTunables::for_target(&Target::default());
    let tunables = LimitingTunables::new(base, Pages(mem.saturating_mul(16)));

    let mut engine: Engine = compiler.into();
    engine.set_tunables(tunables);

    let wasi_engine = engine.clone();
    let mut store = Store::new(engine);
    let module = Module::new(&store, wasm).map_err(|e| RunError::CompileError(e.to_string()))?;

    // Prepare the standard IO pipes
    let (mut stdin_sender, stdin_reader) = Pipe::channel();
    let (stdout_sender, mut stdout_reader) = Pipe::channel();
    let (stderr_sender, mut stderr_reader) = Pipe::channel();

    // Prepare the WASI sandbox environment
    let mut sandbox = WasiEnv::builder("app")
        .engine(wasi_engine)
        .stdin(Box::new(stdin_reader))
        .stdout(Box::new(stdout_sender))
        .stderr(Box::new(stderr_sender))
        .finalize(&mut store)
        .map_err(|e| RunError::CompileError(e.to_string()))?;

    // Build the import object from the sandbox
    let mut imports = sandbox
        .import_object(&mut store, &module)
        .map_err(|e| RunError::CompileError(e.to_string()))?;

    let app_memory = Arc::new(Mutex::new(None));

    use_deterministic_time(&mut store, &app_memory, &mut imports);

    // Instantiate the module with the merged imports
    let instance = Instance::new(&mut store, &module, &imports)
        .map_err(|e| RunError::CompileError(e.to_string()))?;

    let guest_memory = instance
        .exports
        .get_memory("memory")
        .map_err(|e| RunError::CompileError(format!("module missing `memory` export: {e}")))?
        .clone();
    match app_memory.lock() {
        Ok(mut lock) => {
            *lock = Some(guest_memory);
        }
        Err(e) => {
            return Err(RunError::RuntimeError(format!("memory lock poisoned: {e}")));
        }
    }

    sandbox
        .initialize(&mut store, instance.clone())
        .map_err(|e| RunError::CompileError(e.to_string()))?;

    // Write to the stdin
    writeln!(stdin_sender, "{}", input).map_err(|e| RunError::IOError(e.to_string()))?;

    // Run the program
    let start = instance
        .exports
        .get_function("_start")
        .map_err(|e| RunError::CompileError(e.to_string()))?;
    match start.call(&mut store, &[]) {
        Ok(_) => {}
        Err(e) => {
            if let Some(trap) = e.clone().to_trap() {
                let remaining_budget = match get_remaining_points(&mut store, &instance) {
                    Ok(remaining_budget) => remaining_budget,
                    Err(err) => {
                        return Err(RunError::RuntimeError(format!(
                            "failed to read remaining budget after trap {trap:?}: {err}"
                        )));
                    }
                };
                return Err(map_trap(trap, budget, remaining_budget));
            }

            let wasi_error = e.downcast::<WasiError>();
            match wasi_error {
                Ok(wasi_error) => match wasi_error {
                    WasiError::Exit(exit) => {
                        let errno: wasmer_wasix_types::wasi::Errno = exit.into();
                        map_wasi_exit(errno, mem)?;
                    }
                    WasiError::UnknownWasiVersion => {
                        return Err(RunError::UnknownWasiVersion);
                    }
                    WasiError::ThreadExit => {
                        return Err(RunError::ThreadExit);
                    }
                    WasiError::DeepSleep(_) => {
                        return Err(RunError::DeepSleep);
                    }
                    WasiError::DlSymbolResolutionFailed(symbol) => {
                        return Err(RunError::DlSymbolResolutionFailed(symbol));
                    }
                },
                Err(e) => {
                    return Err(RunError::RuntimeError(e.to_string()));
                }
            }
        }
    }
    sandbox.on_exit(
        &mut store,
        Some(wasmer_wasix_types::wasi::Errno::Success.into()),
    );

    // Check the instruction count
    let remaining_budget = get_remaining_points(&mut store, &instance)
        .map_err(|err| RunError::RuntimeError(format!("failed to read remaining budget: {err}")))?;
    let cost = match remaining_budget {
        CostPoints::Remaining(remaining) => budget - remaining,
        CostPoints::Exhausted => return Err(RunError::SpendingLimitExceeded(budget)),
    };

    // Check the memory usage
    let mut memories: Vec<Memory> = instance
        .exports
        .iter()
        .memories()
        .map(|pair| pair.1.clone())
        .collect();
    let memory = memories
        .pop()
        .ok_or_else(|| RunError::RuntimeError("Module exports no memory".to_string()))?
        .ty(&store);
    let max_mem = memory.minimum.0.div_ceil(16);
    if max_mem > mem {
        return Err(RunError::MemoryLimitExceeded(mem));
    }

    let operations = match metering.operation_counts.lock() {
        Ok(lock) => lock.clone(),
        Err(e) => {
            return Err(RunError::RuntimeError(format!(
                "operation counter lock poisoned: {e}"
            )));
        }
    };
    drop(instance);
    drop(store);

    let stdout = drain_pipe(&mut stdout_reader);
    let stderr = drain_pipe(&mut stderr_reader);

    Ok(RunResult {
        cost,
        memory: max_mem,
        stdout,
        stderr,
        operations,
    })
}
