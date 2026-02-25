pub mod config;
mod deterministic_time;
mod meter;
pub mod read;
pub mod run;

pub use run::{RunError, RunRequest, RunResult, run};

#[cfg(not(target_arch = "wasm32"))]
mod memory;

#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub mod web;

#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "cli")]
pub mod judger;
#[cfg(feature = "cli")]
pub mod server;

#[cfg(feature = "cli")]
#[macro_use]
extern crate rocket;
