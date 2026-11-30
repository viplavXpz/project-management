//! Dev and test only: sets the CORS and lifecycle rules of the local Garage bucket through the
//! S3 API (Garage's CLI has no command for them). Called by `scripts/dev-storage.ps1` and
//! `deploy/garage/init.sh`; reads `STORAGE_*` from the environment or `.env`.
//!
//!     cargo run -p storage --example dev_bucket
//!
//! With no arguments the origins are [`storage::dev_app_origins`] (the dev and browser-test web
//! servers at every documented `E2E_PORT_OFFSET`); arguments replace them. Origins in `STORAGE_CORS_ORIGINS` (comma-separated) are added to those given: the origin
//! of a local production-style stack using this Garage (`https://<APP_HOST>`, see
//! `deploy/docker-compose.local.yml`) needs CORS too.

use storage::{S3Config, S3Store};

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();
    let config = S3Config {
        // Run on the host, so the server-side endpoint is the published port too.
        endpoint: env_or("STORAGE_PUBLIC_ENDPOINT", "http://localhost:3900"),
        public_endpoint: env_or("STORAGE_PUBLIC_ENDPOINT", "http://localhost:3900"),
        region: env_or("STORAGE_REGION", "garage"),
        bucket: env_or("STORAGE_BUCKET", "xperienz-dev"),
        access_key_id: env_or("STORAGE_ACCESS_KEY_ID", "GK0000000000000000000000de"),
        secret_access_key: env_or(
            "STORAGE_SECRET_ACCESS_KEY",
            "dededededededededededededededededededededededededededededededede",
        ),
        path_style: env_or("STORAGE_PATH_STYLE", "true") != "false",
    };
    let mut origins: Vec<String> = std::env::args().skip(1).collect();
    if origins.is_empty() {
        origins = storage::dev_app_origins();
    }
    for extra in std::env::var("STORAGE_CORS_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .map(|o| o.trim().trim_end_matches('/'))
        .filter(|o| !o.is_empty())
    {
        if !origins.iter().any(|o| o == extra) {
            origins.push(extra.to_string());
        }
    }

    let origins: Vec<&str> = origins.iter().map(String::as_str).collect();
    let result = match S3Store::new(&config).await {
        Ok(store) => store.ensure_bucket_dev(&origins).await,
        Err(e) => Err(e),
    };
    match result {
        Ok(()) => println!(
            "bucket {} : CORS for {} and lifecycle set",
            config.bucket,
            origins.join(", ")
        ),
        Err(e) => {
            eprintln!("could not configure bucket {}: {e}", config.bucket);
            std::process::exit(1);
        }
    }
}
