use std::env;
use std::error::Error;
use std::fmt::{Display, Formatter};
use std::str::FromStr;
use std::sync::OnceLock;

const DEFAULT_MAX_COST: u64 = 1_000_000_000;
const DEFAULT_MAX_MEMORY: u32 = 4096;
const DEFAULT_SERVER_PORT: u16 = 33_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteInputCache {
    Moka,
    Cacache,
    Disabled,
}

impl FromStr for RemoteInputCache {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "moka" | "mem" => Ok(Self::Moka),
            "cacache" | "true" | "1" => Ok(Self::Cacache),
            "off" | "none" | "disabled" | "false" | "0" => Ok(Self::Disabled),
            _ => Err("expected one of: moka, mem, cacache, true, 1, off, none, disabled, false, 0"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    max_cost: u64,
    max_memory: u32,
    server_port: u16,
    app_secret: String,
    remote_input_cache: RemoteInputCache,
}

impl AppConfig {
    pub fn max_cost(&self) -> u64 {
        self.max_cost
    }

    pub fn max_memory(&self) -> u32 {
        self.max_memory
    }

    pub fn server_port(&self) -> u16 {
        self.server_port
    }

    pub fn app_secret(&self) -> &str {
        &self.app_secret
    }

    pub fn remote_input_cache(&self) -> RemoteInputCache {
        self.remote_input_cache
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    MissingEnv(&'static str),
    InvalidEnv {
        key: &'static str,
        value: String,
        reason: String,
    },
    Internal(&'static str),
}

impl Display for ConfigError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingEnv(key) => write!(f, "missing required environment variable {key}"),
            Self::InvalidEnv { key, value, reason } => {
                write!(f, "invalid {key}={value:?}: {reason}")
            }
            Self::Internal(reason) => write!(f, "internal configuration error: {reason}"),
        }
    }
}

impl Error for ConfigError {}

fn parse_with_default<T, F>(env_getter: &F, key: &'static str, default: T) -> Result<T, ConfigError>
where
    T: Copy + FromStr,
    T::Err: Display,
    F: Fn(&str) -> Option<String>,
{
    match env_getter(key) {
        Some(raw) => raw.parse::<T>().map_err(|err| ConfigError::InvalidEnv {
            key,
            value: raw,
            reason: err.to_string(),
        }),
        None => Ok(default),
    }
}

fn parse_required_string<F>(env_getter: &F, key: &'static str) -> Result<String, ConfigError>
where
    F: Fn(&str) -> Option<String>,
{
    match env_getter(key) {
        Some(value) if !value.trim().is_empty() => Ok(value),
        Some(value) => Err(ConfigError::InvalidEnv {
            key,
            value,
            reason: "value must not be empty".to_string(),
        }),
        None => Err(ConfigError::MissingEnv(key)),
    }
}

fn parse_remote_input_cache<F>(env_getter: &F) -> Result<RemoteInputCache, ConfigError>
where
    F: Fn(&str) -> Option<String>,
{
    match env_getter("REMOTE_INPUT_CACHE") {
        Some(raw) => raw
            .parse::<RemoteInputCache>()
            .map_err(|reason| ConfigError::InvalidEnv {
                key: "REMOTE_INPUT_CACHE",
                value: raw,
                reason: reason.to_string(),
            }),
        None => Ok(RemoteInputCache::Moka),
    }
}

fn load_from<F>(env_getter: &F) -> Result<AppConfig, ConfigError>
where
    F: Fn(&str) -> Option<String>,
{
    Ok(AppConfig {
        max_cost: parse_with_default(env_getter, "MAX_COST", DEFAULT_MAX_COST)?,
        max_memory: parse_with_default(env_getter, "MAX_MEMORY", DEFAULT_MAX_MEMORY)?,
        server_port: parse_with_default(env_getter, "PORT", DEFAULT_SERVER_PORT)?,
        app_secret: parse_required_string(env_getter, "APP_SECRET")?,
        remote_input_cache: parse_remote_input_cache(env_getter)?,
    })
}

fn load_from_env() -> Result<AppConfig, ConfigError> {
    load_from(&|key| env::var(key).ok())
}

static CONFIG: OnceLock<AppConfig> = OnceLock::new();

pub fn init() -> Result<&'static AppConfig, ConfigError> {
    if let Some(config) = CONFIG.get() {
        return Ok(config);
    }

    let loaded = load_from_env()?;
    let _ = CONFIG.set(loaded);
    CONFIG
        .get()
        .ok_or(ConfigError::Internal("failed to initialize global config"))
}

pub fn get() -> Result<&'static AppConfig, ConfigError> {
    if let Some(config) = CONFIG.get() {
        return Ok(config);
    }
    init()
}

pub fn max_cost() -> Result<u64, ConfigError> {
    Ok(get()?.max_cost())
}

pub fn max_memory() -> Result<u32, ConfigError> {
    Ok(get()?.max_memory())
}

pub fn server_port() -> Result<u16, ConfigError> {
    Ok(get()?.server_port())
}

pub fn app_secret() -> Result<String, ConfigError> {
    Ok(get()?.app_secret().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn load_with(entries: &[(&str, &str)]) -> Result<AppConfig, ConfigError> {
        let env_map = entries
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect::<HashMap<_, _>>();
        load_from(&|key| env_map.get(key).cloned())
    }

    #[test]
    fn uses_defaults_when_optional_values_missing() {
        let config = load_with(&[("APP_SECRET", "secret")]).expect("config should load");
        assert_eq!(config.max_cost(), DEFAULT_MAX_COST);
        assert_eq!(config.max_memory(), DEFAULT_MAX_MEMORY);
        assert_eq!(config.server_port(), DEFAULT_SERVER_PORT);
        assert_eq!(config.remote_input_cache(), RemoteInputCache::Moka);
    }

    #[test]
    fn requires_app_secret() {
        let error = load_with(&[]).expect_err("missing APP_SECRET must fail");
        assert_eq!(error, ConfigError::MissingEnv("APP_SECRET"));
    }

    #[test]
    fn rejects_invalid_numbers() {
        let error = load_with(&[("APP_SECRET", "secret"), ("MAX_COST", "abc")])
            .expect_err("invalid MAX_COST must fail");
        assert!(matches!(
            error,
            ConfigError::InvalidEnv {
                key: "MAX_COST",
                ..
            }
        ));
    }

    #[test]
    fn rejects_invalid_remote_cache_mode() {
        let error = load_with(&[("APP_SECRET", "secret"), ("REMOTE_INPUT_CACHE", "legacy")])
            .expect_err("invalid REMOTE_INPUT_CACHE must fail");
        assert!(matches!(
            error,
            ConfigError::InvalidEnv {
                key: "REMOTE_INPUT_CACHE",
                ..
            }
        ));
    }
}
