use crate::deterministic_time::use_deterministic_time;
use crate::memory::LimitingTunables;
use crate::meter::{CostPoints, attach_metering_import, get_remaining_points, instrument_wasm};
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wasmer::sys::{BaseTunables, Cranelift, NativeEngineExt, Target};
use wasmer::{Engine, Instance, Module, Pages, Store};
use wasmer_types::TrapCode;
use wasmer_wasix::{Pipe, WasiEnv, WasiError, wasmer_wasix_types};

use super::{RunError, RunRequest, RunResult};

fn map_wasi_exit(errno: wasmer_wasix_types::wasi::Errno, mem: u32) -> Result<(), RunError> {
    match errno {
        wasmer_wasix_types::wasi::Errno::Success => Ok(()),
        wasmer_wasix_types::wasi::Errno::Toobig => Err(RunError::MemoryLimitExceeded(mem)),
        _ => Err(RunError::WasiExit(errno)),
    }
}

fn map_trap(trap: TrapCode, budget: u64, remaining_budget: CostPoints) -> RunError {
    match remaining_budget {
        CostPoints::Exhausted => RunError::SpendingLimitExceeded(budget),
        CostPoints::Remaining(_) => RunError::Trap(trap),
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

    let metered_wasm = instrument_wasm(&wasm).map_err(RunError::CompileError)?;

    let base = BaseTunables::for_target(&Target::default());
    let tunables = LimitingTunables::new(base, Pages(mem.saturating_mul(16)));

    let mut engine: Engine = Cranelift::default().into();
    engine.set_tunables(tunables);

    let wasi_engine = engine.clone();
    let mut store = Store::new(engine);
    let module =
        Module::new(&store, metered_wasm).map_err(|e| RunError::CompileError(e.to_string()))?;

    let (mut stdin_sender, stdin_reader) = Pipe::channel();
    let (stdout_sender, mut stdout_reader) = Pipe::channel();
    let (stderr_sender, mut stderr_reader) = Pipe::channel();

    let mut sandbox = WasiEnv::builder("app")
        .engine(wasi_engine)
        .stdin(Box::new(stdin_reader))
        .stdout(Box::new(stdout_sender))
        .stderr(Box::new(stderr_sender))
        .finalize(&mut store)
        .map_err(|e| RunError::CompileError(e.to_string()))?;

    let mut imports = sandbox
        .import_object(&mut store, &module)
        .map_err(|e| RunError::CompileError(e.to_string()))?;
    let meter_state = attach_metering_import(&mut store, &mut imports, budget)
        .map_err(|err| RunError::RuntimeError(format!("failed to initialize metering: {err}")))?;

    let app_memory = Arc::new(Mutex::new(None));
    use_deterministic_time(&mut store, &app_memory, &mut imports);

    let instance = Instance::new(&mut store, &module, &imports)
        .map_err(|e| RunError::CompileError(e.to_string()))?;

    let guest_memory = instance
        .exports
        .get_memory("memory")
        .map_err(|e| RunError::CompileError(format!("module missing `memory` export: {e}")))?
        .clone();

    match app_memory.lock() {
        Ok(mut lock) => {
            *lock = Some(guest_memory.clone());
        }
        Err(e) => {
            return Err(RunError::RuntimeError(format!("memory lock poisoned: {e}")));
        }
    }

    sandbox
        .initialize(&mut store, instance.clone())
        .map_err(|e| RunError::CompileError(e.to_string()))?;

    writeln!(stdin_sender, "{}", input).map_err(|e| RunError::IOError(e.to_string()))?;

    let start = instance
        .exports
        .get_function("_start")
        .map_err(|e| RunError::CompileError(e.to_string()))?;

    match start.call(&mut store, &[]) {
        Ok(_) => {}
        Err(e) => {
            if let Some(trap) = e.clone().to_trap() {
                let remaining_budget = match get_remaining_points(&mut store, &meter_state) {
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
                    if let Ok(CostPoints::Exhausted) =
                        get_remaining_points(&mut store, &meter_state)
                    {
                        return Err(RunError::SpendingLimitExceeded(budget));
                    }
                    return Err(RunError::RuntimeError(e.to_string()));
                }
            }
        }
    }

    sandbox.on_exit(
        &mut store,
        Some(wasmer_wasix_types::wasi::Errno::Success.into()),
    );

    let remaining_budget = get_remaining_points(&mut store, &meter_state)
        .map_err(|err| RunError::RuntimeError(format!("failed to read remaining budget: {err}")))?;
    let cost = match remaining_budget {
        CostPoints::Remaining(remaining) => budget.checked_sub(remaining).ok_or_else(|| {
            RunError::RuntimeError(format!(
                "remaining points exceed budget: remaining={remaining}, budget={budget}"
            ))
        })?,
        CostPoints::Exhausted => return Err(RunError::SpendingLimitExceeded(budget)),
    };

    let memory = guest_memory.size(&store).0.div_ceil(16);
    if memory > mem {
        return Err(RunError::MemoryLimitExceeded(mem));
    }

    drop(instance);
    drop(store);

    let stdout = drain_pipe(&mut stdout_reader);
    let stderr = drain_pipe(&mut stderr_reader);

    Ok(RunResult {
        cost,
        memory,
        stdout,
        stderr,
        operations: HashMap::new(),
    })
}
