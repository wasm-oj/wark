use super::{Input, Judger, Output};
use crate::config::{self, RemoteInputCache};
use http_cache_reqwest::{
    CACacheManager, Cache, CacheMode, HttpCache, HttpCacheOptions, MokaManager,
};
use reqwest_legacy::Client;
use reqwest_middleware_legacy::ClientBuilder;
use serde::{Deserialize, Serialize};
use sha256::digest;
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
pub struct FastIOJudgeSpec {
    /// The input string
    pub input: Option<String>,
    /// The URL to fetch the input from
    pub input_url: Option<String>,
    /// The token used to authenticate the input URL
    pub input_auth: Option<String>,
    /// The expected output hash
    pub output_hash: String,
    /// The maximum cost of the program
    pub cost: u64,
    /// The maximum memory of the program
    pub memory: u32,
}

impl Judger for FastIOJudgeSpec {
    async fn check_spec(&self) -> Result<(), String> {
        if self.cost > 1000000000 {
            return Err(format!(
                "Invalid cost limit, got {}, max is 1,000,000,000",
                self.cost
            ));
        }

        if self.memory > 2048 {
            return Err(format!(
                "Invalid memory limit, got {}, max is 2,048",
                self.memory
            ));
        }

        if self.input.is_none() && self.input_url.is_none() {
            return Err("Must provide either input or input_url".to_string());
        }

        Ok(())
    }

    async fn make_input(&self) -> Result<Input, String> {
        if let Some(input) = &self.input {
            return Ok(Input {
                stdin: input.clone(),
            });
        }

        let Some(input_url) = &self.input_url else {
            return Err("Must provide either input or input_url".to_string());
        };

        let mut client = ClientBuilder::new(Client::new());
        let remote_input_cache = config::get()
            .map(|config| config.remote_input_cache())
            .map_err(|err| format!("Invalid configuration: {err}"))?;

        client = match remote_input_cache {
            RemoteInputCache::Moka => client.with(Cache(HttpCache {
                mode: CacheMode::Default,
                manager: MokaManager::default(),
                options: HttpCacheOptions::default(),
            })),
            RemoteInputCache::Cacache => client.with(Cache(HttpCache {
                mode: CacheMode::Default,
                manager: CACacheManager::new(PathBuf::from("http-cache"), false),
                options: HttpCacheOptions::default(),
            })),
            RemoteInputCache::Disabled => client,
        };

        let client = client.build();

        let mut req = client.get(input_url);
        if let Some(auth) = &self.input_auth {
            req = req.header("Authorization", format!("Bearer {}", auth));
        }

        info!("Fetching input from {}", input_url);
        let res = req
            .send()
            .await
            .map_err(|e| format!("Error fetching input: {}", e))?;

        let input = res
            .text()
            .await
            .map_err(|e| format!("Error reading input: {}", e))?;
        info!("Fetched input from {}", input_url);

        Ok(Input { stdin: input })
    }

    async fn judge_output(&self, _input: &Input, output: &Output) -> Result<(), String> {
        let output_hash = digest(
            output
                .stdout
                .lines()
                .map(|l| l.trim_end())
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .as_bytes(),
        );

        if output_hash != self.output_hash {
            return Err(format!(
                "Output hash mismatch. Expected {}, got {}",
                self.output_hash, output_hash
            ));
        }

        Ok(())
    }

    fn limits(&self) -> (u64, u32) {
        (self.cost, self.memory)
    }
}
