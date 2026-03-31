use wasmer_types::TrapCode;
use wasmer_wasix::wasmer_wasix_types;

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
    /// Optional operation counts of the program (instruction counts, not runtime costs).
    /// Unified metering currently reports an empty map.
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

#[cfg(not(target_arch = "wasm32"))]
#[path = "run/native.rs"]
mod backend;
#[cfg(target_arch = "wasm32")]
#[path = "run/web.rs"]
mod backend;
#[cfg(target_arch = "wasm32")]
#[path = "run/web_runtime.rs"]
mod web_runtime;

pub fn run(request: RunRequest) -> Result<RunResult, RunError> {
    backend::run(request)
}
