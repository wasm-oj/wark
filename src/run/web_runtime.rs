use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use wasm_bindgen_futures::spawn_local;
use wasmer::AsStoreMut;
use wasmer::Engine;
use wasmer_wasix::runtime::task_manager::{
    SpawnMemoryTypeOrStore, SpawnType, TaskWasm, TaskWasmRunProperties, VirtualTaskManager,
};
use wasmer_wasix::{PluggableRuntime, Runtime, WasiFunctionEnv, WasiThreadError};

#[derive(Debug, Default)]
pub(crate) struct WebTaskManager;

impl VirtualTaskManager for WebTaskManager {
    fn sleep_now(&self, _time: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + Sync>> {
        Box::pin(async {})
    }

    fn task_shared(
        &self,
        task: Box<
            dyn FnOnce() -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> + Send + 'static,
        >,
    ) -> Result<(), WasiThreadError> {
        spawn_local(async move {
            task().await;
        });
        Ok(())
    }

    fn task_wasm(&self, task: TaskWasm) -> Result<(), WasiThreadError> {
        let TaskWasm {
            run,
            recycle,
            env,
            module,
            globals,
            spawn_type,
            trigger,
            update_layout,
            call_initialize,
            pre_run,
        } = task;

        if pre_run.is_some() {
            return Err(WasiThreadError::Unsupported);
        }

        let make_memory = match &spawn_type {
            SpawnType::CreateMemory | SpawnType::NewLinkerInstanceGroup(..) => {
                SpawnMemoryTypeOrStore::New
            }
            SpawnType::CreateMemoryOfType(ty) => SpawnMemoryTypeOrStore::Type(*ty),
            SpawnType::ShareMemory(..) | SpawnType::CopyMemory(..) => {
                let mut store = env.runtime().new_store();
                let memory = self.build_memory(&mut store.as_store_mut(), &spawn_type)?;
                SpawnMemoryTypeOrStore::StoreAndMemory(store, memory)
            }
        };

        let (ctx, store) = match spawn_type {
            SpawnType::NewLinkerInstanceGroup(linker, func_env, mut parent_store) => {
                WasiFunctionEnv::new_with_store(
                    module,
                    env,
                    globals,
                    make_memory,
                    update_layout,
                    call_initialize,
                    Some((linker, &mut func_env.into_mut(&mut parent_store))),
                )?
            }
            _ => WasiFunctionEnv::new_with_store(
                module,
                env,
                globals,
                make_memory,
                update_layout,
                call_initialize,
                None,
            )?,
        };

        if let Some(trigger) = trigger {
            spawn_local(async move {
                let trigger_result = trigger().await;
                run(TaskWasmRunProperties {
                    ctx,
                    store,
                    trigger_result: Some(trigger_result),
                    recycle,
                });
            });
            return Ok(());
        }

        run(TaskWasmRunProperties {
            ctx,
            store,
            trigger_result: None,
            recycle,
        });

        Ok(())
    }

    fn task_dedicated(
        &self,
        task: Box<dyn FnOnce() + Send + 'static>,
    ) -> Result<(), WasiThreadError> {
        task();
        Ok(())
    }

    fn thread_parallelism(&self) -> Result<usize, WasiThreadError> {
        Ok(1)
    }
}

pub(crate) fn runtime_with_engine(engine: Engine) -> Arc<dyn Runtime + Send + Sync> {
    let tasks: Arc<dyn VirtualTaskManager> = Arc::new(WebTaskManager);
    let mut runtime = PluggableRuntime::new(tasks);
    runtime.set_engine(engine);
    Arc::new(runtime)
}
