use rocket::tokio::task;
use serde_json::json;
use std::path::PathBuf;
use std::{fs, process};
use std::{io, io::prelude::*};
use tracing::Level;
use tracing_subscriber::FmtSubscriber;
use wark::run::RunRequest;
use wark::*;

#[rocket::main]
async fn main() {
    let matches = cli::cli().get_matches();

    match matches.subcommand() {
        Some(("run", args)) => {
            let Some(mem) = args.get_one::<u32>("memory").copied() else {
                eprintln!("Missing required --memory argument");
                process::exit(2);
            };
            let Some(cost) = args.get_one::<u64>("cost").copied() else {
                eprintln!("Missing required --cost argument");
                process::exit(2);
            };
            let Some(input) = args.get_one::<String>("input") else {
                eprintln!("Missing required --input argument");
                process::exit(2);
            };
            let stderr: Option<&PathBuf> = args.get_one("stderr");
            let no_report = args.get_one::<bool>("no-report").copied().unwrap_or(false);
            let Some(module) = args.get_one::<PathBuf>("module") else {
                eprintln!("Missing wasm module path");
                process::exit(2);
            };

            let wasm = match read::read_wasm(module.to_path_buf()) {
                Ok(wasm) => wasm,
                Err(err) => {
                    eprintln!("Failed to read wasm module: {err}");
                    process::exit(1);
                }
            };

            let input = match input.as_str() {
                "" => String::new(),
                "-" => {
                    let mut input = String::new();
                    if let Err(err) = io::stdin().read_to_string(&mut input) {
                        eprintln!("Failed to read stdin: {err}");
                        process::exit(1);
                    }
                    input
                }
                _ => match fs::read_to_string(input) {
                    Ok(input) => input,
                    Err(err) => {
                        eprintln!("Failed to read input file: {err}");
                        process::exit(1);
                    }
                },
            };

            let handle = task::spawn_blocking(move || {
                run::run(RunRequest {
                    wasm,
                    budget: cost,
                    mem,
                    input,
                })
            });

            let result = match handle.await {
                Ok(result) => match result {
                    Ok(result) => result,
                    Err(err) => {
                        eprintln!("{err:?}");
                        process::exit(1);
                    }
                },
                Err(err) => {
                    eprintln!("Worker task failed: {err}");
                    process::exit(1);
                }
            };

            print!("{}", String::from_utf8_lossy(&result.stdout));

            if !no_report {
                let stats = json!({
                    "cost": result.cost,
                    "memory": result.memory,
                });
                if let Ok(serialized) = serde_json::to_string_pretty(&stats) {
                    eprintln!("{serialized}");
                } else {
                    eprintln!("{{\"cost\":{},\"memory\":{}}}", result.cost, result.memory);
                }
            }

            if let Some(stderr) = stderr
                && let Err(err) = fs::write(stderr, result.stderr)
            {
                eprintln!("Failed to write stderr to file: {err}");
                process::exit(1);
            }
        }
        Some(("server", _)) => {
            match FmtSubscriber::builder()
                .with_max_level(Level::INFO)
                .try_init()
            {
                Ok(_) => (),
                Err(e) => {
                    eprintln!("Failed to initialize tracing: {}", e);
                    process::exit(1);
                }
            }
            let server = match server::core::rocket() {
                Ok(server) => server,
                Err(err) => {
                    eprintln!("Invalid configuration: {err}");
                    process::exit(2);
                }
            };
            if let Err(err) = server.launch().await {
                eprintln!("Failed to launch server: {err}");
                process::exit(1);
            }
        }
        Some(_) | None => {
            let _ = cli::cli().print_help();
        }
    }
}
