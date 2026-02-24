use std::sync::{Arc, Mutex};
use wasmer::{
    Function, FunctionEnv, FunctionEnvMut, Imports, Memory, Memory32, Memory64, MemorySize, Store,
    WasmPtr,
};

#[derive(Debug, Clone)]
struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        // SplitMix64: deterministic, simple, and fast.
        let mut z = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.state = z;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn fill(&mut self, bytes: &mut [u8]) {
        for chunk in bytes.chunks_mut(8) {
            let random = self.next_u64().to_le_bytes();
            let count = chunk.len();
            chunk.copy_from_slice(&random[..count]);
        }
    }
}

pub(crate) struct HostFuncEnv {
    memory: Arc<Mutex<Option<Memory>>>,
    rng: Arc<Mutex<DeterministicRng>>,
}

fn with_memory<R>(env: &FunctionEnvMut<HostFuncEnv>, f: impl FnOnce(&Memory) -> R) -> Option<R> {
    let memory = match env.data().memory.lock() {
        Ok(lock) => lock.clone(),
        Err(_) => None,
    }?;
    Some(f(&memory))
}

fn fill_and_write_random<M: MemorySize>(
    env: FunctionEnvMut<HostFuncEnv>,
    result: WasmPtr<u8, M>,
    len: M::Offset,
) -> i32 {
    let len_u64: u64 = len.into();
    let Ok(len_usize) = usize::try_from(len_u64) else {
        return 1;
    };

    let mut bytes = vec![0_u8; len_usize];
    let rng_filled = match env.data().rng.lock() {
        Ok(mut rng) => {
            rng.fill(&mut bytes);
            true
        }
        Err(_) => false,
    };
    if !rng_filled {
        return 1;
    }

    with_memory(&env, |memory| {
        let view = memory.view(&env);
        match result.slice(&view, len) {
            Ok(slice) => slice.write_slice(&bytes).map(|_| 0).unwrap_or(1),
            Err(_) => 1,
        }
    })
    .unwrap_or(1)
}

pub(crate) fn clock_time_get_32(
    env: FunctionEnvMut<HostFuncEnv>,
    _clock_id: u32,
    _precision: u64,
    _result: WasmPtr<u64, Memory32>,
) -> i32 {
    with_memory(&env, |memory| {
        let view = memory.view(&env);
        _result.write(&view, 0).map(|_| 0).unwrap_or(1)
    })
    .unwrap_or(1)
}

pub(crate) fn clock_time_get_64(
    env: FunctionEnvMut<HostFuncEnv>,
    _clock_id: u32,
    _precision: u64,
    _result: WasmPtr<u64, Memory64>,
) -> i32 {
    with_memory(&env, |memory| {
        let view = memory.view(&env);
        _result.write(&view, 0).map(|_| 0).unwrap_or(1)
    })
    .unwrap_or(1)
}

pub(crate) fn random_get_32(
    env: FunctionEnvMut<HostFuncEnv>,
    result: WasmPtr<u8, Memory32>,
    len: u32,
) -> i32 {
    fill_and_write_random(env, result, len)
}

pub(crate) fn random_get_64(
    env: FunctionEnvMut<HostFuncEnv>,
    result: WasmPtr<u8, Memory64>,
    len: u64,
) -> i32 {
    fill_and_write_random(env, result, len)
}

pub(crate) fn use_deterministic_time(
    mut store: &mut Store,
    app_memory: &Arc<Mutex<Option<Memory>>>,
    imports: &mut Imports,
) {
    let env = FunctionEnv::new(
        &mut store,
        HostFuncEnv {
            memory: app_memory.clone(),
            // Deterministic randomness is fixed to seed 0 by design.
            rng: Arc::new(Mutex::new(DeterministicRng::new(0))),
        },
    );

    imports.define(
        "wasi",
        "clock_time_get",
        Function::new_typed_with_env(&mut store, &env, clock_time_get_32),
    );
    imports.define(
        "wasi",
        "random_get",
        Function::new_typed_with_env(&mut store, &env, random_get_32),
    );
    imports.define(
        "wasi_unstable",
        "clock_time_get",
        Function::new_typed_with_env(&mut store, &env, clock_time_get_32),
    );
    imports.define(
        "wasi_unstable",
        "random_get",
        Function::new_typed_with_env(&mut store, &env, random_get_32),
    );
    imports.define(
        "wasi_snapshot_preview1",
        "clock_time_get",
        Function::new_typed_with_env(&mut store, &env, clock_time_get_32),
    );
    imports.define(
        "wasi_snapshot_preview1",
        "random_get",
        Function::new_typed_with_env(&mut store, &env, random_get_32),
    );
    imports.define(
        "wasix_32v1",
        "clock_time_get",
        Function::new_typed_with_env(&mut store, &env, clock_time_get_32),
    );
    imports.define(
        "wasix_32v1",
        "random_get",
        Function::new_typed_with_env(&mut store, &env, random_get_32),
    );
    imports.define(
        "wasix_64v1",
        "clock_time_get",
        Function::new_typed_with_env(&mut store, &env, clock_time_get_64),
    );
    imports.define(
        "wasix_64v1",
        "random_get",
        Function::new_typed_with_env(&mut store, &env, random_get_64),
    );
}
