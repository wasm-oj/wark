pub mod config;
pub mod cost;
mod deterministic_time;
mod memory;
pub mod read;
pub mod run;

pub use run::{RunError, RunRequest, RunResult, run};

#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "cli")]
pub mod judger;
#[cfg(feature = "cli")]
pub mod server;

#[cfg(feature = "cli")]
#[macro_use]
extern crate rocket;
