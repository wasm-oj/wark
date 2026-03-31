#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;
#[cfg(feature = "cli")]
use std::sync::Once;

pub fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("wasm")
        .join(name)
}

pub fn fixture_wasm(name: &str) -> Box<[u8]> {
    fs::read(fixture_path(name))
        .unwrap_or_else(|err| panic!("failed to read fixture {name}: {err}"))
        .into_boxed_slice()
}

#[cfg(feature = "cli")]
pub fn setup_server_env() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        // Rust 2024 makes environment mutation unsafe due process-global mutation hazards.
        unsafe {
            std::env::set_var("APP_SECRET", "test-secret");
            std::env::set_var("MAX_COST", "1000000000");
            std::env::set_var("MAX_MEMORY", "4096");
            std::env::set_var("PORT", "33000");
            std::env::set_var("REMOTE_INPUT_CACHE", "moka");
        }
    });
}

pub fn normalize_stdout(stdout: &str) -> String {
    stdout
        .lines()
        .map(|line| line.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[cfg(feature = "cli")]
pub fn jwt_token(secret: &str) -> String {
    use jsonwebtoken::{EncodingKey, Header, encode};
    use serde::Serialize;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[derive(Debug, Serialize)]
    struct Claims {
        exp: usize,
    }

    let expiry = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_else(|err| panic!("clock moved before epoch: {err}"))
        + Duration::from_secs(3600);
    let claims = Claims {
        exp: expiry.as_secs() as usize,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .unwrap_or_else(|err| panic!("failed to encode jwt token: {err}"))
}
