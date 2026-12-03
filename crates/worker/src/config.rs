//! Worker configuration from the environment.
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `WORKER_DATABASE_URL` | Postgres as `xp_worker` | required |
//! | `STORAGE_ENDPOINT`, `STORAGE_REGION`, `STORAGE_BUCKET`, `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY` | object storage (same names as the API) | required |
//! | `STORAGE_PUBLIC_ENDPOINT` | browser endpoint (unused by the worker) | `STORAGE_ENDPOINT` |
//! | `STORAGE_PATH_STYLE` | path-style addressing | `true` |
//! | `WORKER_POOL` | `video` or `general` | required |
//! | `WORKER_CONCURRENCY` | jobs at a time | 1 (video), 2 (general); the compose file sets 1 for both on the small server |
//! | `SCRATCH_DIR` | this pool's scratch root | `/scratch/{pool}` |
//! | `SCRATCH_MAX_BYTES` | cap on scratch use by jobs (`0`: no cap, the disk is the limit) | 12 GiB |
//! | `SCRATCH_MIN_FREE_BYTES` | disk space jobs never use (Postgres and its WAL may share the disk) | 10 GiB |
//! | `WORKER_MEMORY_BYTES` | memory of this container (sizes the EXR/PSD pixel cap) | the cgroup limit |
//! | `LOG_FORMAT` | `json` or `text` | `json` |
//! | `WORKER_ID` | lease owner | `HOSTNAME`, else `xp-worker` |
//! | `TOOL_THREADS` | threads per media tool (ffmpeg, vips, oiiotool, KTX encoders) | CPUs available |
//! | `WORKER_HEARTBEAT_FILE` | liveness file for `xp-worker healthcheck` | `{SCRATCH_DIR}/.heartbeat` |

use std::path::PathBuf;

use domain::media::Pool;
use storage::S3Config;

/// The default `SCRATCH_MAX_BYTES` per worker: a 2 GiB, 60 minute film needs its original, about
/// 3.6 GB of proxy, the stills and a margin (`scratch::estimate`, about 6 GiB), and a 3D model
/// four times its size; 12 GiB leaves room for that (small-server plan S3: two workers share an
/// 80 GB disk).
pub const DEFAULT_SCRATCH_MAX_BYTES: u64 = 12 * 1024 * 1024 * 1024;
/// The default `SCRATCH_MIN_FREE_BYTES`: the last 10 GiB of the disk stay for Postgres and its WAL.
pub const DEFAULT_SCRATCH_MIN_FREE_BYTES: u64 = 10 * 1024 * 1024 * 1024;

/// How log lines are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Json,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is required and must not be empty")]
    Missing(&'static str),
    #[error("{0} is invalid: {1}")]
    Invalid(&'static str, String),
}

pub struct Config {
    pub database_url: String,
    pub storage: S3Config,
    pub pool: Pool,
    pub concurrency: usize,
    pub scratch_dir: PathBuf,
    pub scratch_max_bytes: Option<u64>,
    pub scratch_min_free_bytes: u64,
    pub memory_bytes: Option<u64>,
    pub log_format: LogFormat,
    pub worker_id: String,
    pub tool_threads: u32,
    pub heartbeat_file: PathBuf,
}

impl std::fmt::Debug for Config {
    // Never print the database password or the storage secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("storage_endpoint", &self.storage.endpoint)
            .field("bucket", &self.storage.bucket)
            .field("pool", &self.pool)
            .field("concurrency", &self.concurrency)
            .field("scratch_dir", &self.scratch_dir)
            .field("scratch_max_bytes", &self.scratch_max_bytes)
            .field("scratch_min_free_bytes", &self.scratch_min_free_bytes)
            .field("memory_bytes", &self.memory_bytes)
            .field("log_format", &self.log_format)
            .field("worker_id", &self.worker_id)
            .field("tool_threads", &self.tool_threads)
            .finish_non_exhaustive()
    }
}

impl Config {
    pub fn from_env() -> Result<Config, ConfigError> {
        Config::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, ConfigError> {
        let opt = |k: &str| {
            get(k)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let req = |k: &'static str| opt(k).ok_or(ConfigError::Missing(k));
        let pool = match req("WORKER_POOL")?.as_str() {
            "video" => Pool::Video,
            "general" => Pool::General,
            other => {
                return Err(ConfigError::Invalid(
                    "WORKER_POOL",
                    format!("{other:?} (use video or general)"),
                ));
            }
        };
        let number = |k: &'static str| -> Result<Option<u64>, ConfigError> {
            opt(k)
                .map(|v| {
                    v.parse::<u64>()
                        .map_err(|_| ConfigError::Invalid(k, format!("{v:?} is not a number")))
                })
                .transpose()
        };
        let concurrency = number("WORKER_CONCURRENCY")?.map_or(
            match pool {
                Pool::Video => 1,
                Pool::General => 2,
            },
            |n| n as usize,
        );
        if concurrency == 0 || concurrency > 16 {
            return Err(ConfigError::Invalid(
                "WORKER_CONCURRENCY",
                "must be between 1 and 16".into(),
            ));
        }
        let path_style = match opt("STORAGE_PATH_STYLE").as_deref() {
            None | Some("true") | Some("1") => true,
            Some("false") | Some("0") => false,
            Some(other) => {
                return Err(ConfigError::Invalid(
                    "STORAGE_PATH_STYLE",
                    format!("{other:?} (use true or false)"),
                ));
            }
        };
        let endpoint = req("STORAGE_ENDPOINT")?;
        let scratch_dir = opt("SCRATCH_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/scratch").join(pool.key()));
        let tool_threads = match number("TOOL_THREADS")? {
            Some(n) => u32::try_from(n.clamp(1, 256)).unwrap_or(1),
            None => std::thread::available_parallelism()
                .map(|n| u32::try_from(n.get()).unwrap_or(1))
                .unwrap_or(1),
        };
        let log_format = match opt("LOG_FORMAT").as_deref() {
            None | Some("json") => LogFormat::Json,
            Some("text") => LogFormat::Text,
            Some(other) => {
                return Err(ConfigError::Invalid(
                    "LOG_FORMAT",
                    format!("{other:?} (use json or text)"),
                ));
            }
        };
        let scratch_max_bytes = match number("SCRATCH_MAX_BYTES")? {
            None => Some(DEFAULT_SCRATCH_MAX_BYTES),
            Some(0) => None,
            Some(n) => Some(n),
        };
        Ok(Config {
            database_url: req("WORKER_DATABASE_URL")?,
            storage: S3Config {
                public_endpoint: opt("STORAGE_PUBLIC_ENDPOINT").unwrap_or_else(|| endpoint.clone()),
                endpoint,
                region: req("STORAGE_REGION")?,
                bucket: req("STORAGE_BUCKET")?,
                access_key_id: req("STORAGE_ACCESS_KEY_ID")?,
                secret_access_key: req("STORAGE_SECRET_ACCESS_KEY")?,
                path_style,
            },
            pool,
            concurrency,
            heartbeat_file: opt("WORKER_HEARTBEAT_FILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| scratch_dir.join(".heartbeat")),
            scratch_dir,
            scratch_max_bytes,
            scratch_min_free_bytes: number("SCRATCH_MIN_FREE_BYTES")?
                .unwrap_or(DEFAULT_SCRATCH_MIN_FREE_BYTES),
            memory_bytes: number("WORKER_MEMORY_BYTES")?.filter(|n| *n > 0),
            log_format,
            worker_id: opt("WORKER_ID")
                .or_else(|| opt("HOSTNAME"))
                .unwrap_or_else(|| "xp-worker".into()),
            tool_threads,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| m.get(k).cloned()
    }

    const BASE: &[(&str, &str)] = &[
        ("WORKER_DATABASE_URL", "postgres://xp_worker:pw@db/x"),
        ("STORAGE_ENDPOINT", "http://garage:3900"),
        ("STORAGE_REGION", "garage"),
        ("STORAGE_BUCKET", "xperienz-dev"),
        ("STORAGE_ACCESS_KEY_ID", "GKdev"),
        ("STORAGE_SECRET_ACCESS_KEY", "secret-value"),
        ("WORKER_POOL", "video"),
    ];

    #[test]
    fn defaults_per_pool() {
        let c = Config::from_lookup(env(BASE)).unwrap();
        assert_eq!(c.pool, Pool::Video);
        assert_eq!(c.concurrency, 1);
        assert_eq!(c.scratch_dir, PathBuf::from("/scratch/video"));
        assert_eq!(c.heartbeat_file, PathBuf::from("/scratch/video/.heartbeat"));
        assert_eq!(c.storage.public_endpoint, "http://garage:3900");
        assert!(c.storage.path_style);
        assert_eq!(c.scratch_max_bytes, Some(DEFAULT_SCRATCH_MAX_BYTES));
        assert_eq!(c.scratch_min_free_bytes, DEFAULT_SCRATCH_MIN_FREE_BYTES);
        assert_eq!(c.log_format, LogFormat::Json);
        assert_eq!(c.memory_bytes, None);
        let dbg = format!("{c:?}");
        assert!(
            !dbg.contains("secret-value") && !dbg.contains(":pw@"),
            "{dbg}"
        );
    }

    #[test]
    fn missing_or_bad_values_are_refused() {
        for key in [
            "WORKER_DATABASE_URL",
            "STORAGE_ENDPOINT",
            "STORAGE_BUCKET",
            "STORAGE_SECRET_ACCESS_KEY",
            "WORKER_POOL",
        ] {
            let pairs: Vec<_> = BASE
                .iter()
                .map(|&(k, v)| if k == key { (k, " ") } else { (k, v) })
                .collect();
            assert_eq!(
                Config::from_lookup(env(&pairs)).err(),
                Some(ConfigError::Missing(key))
            );
        }
        let mut pairs = BASE.to_vec();
        pairs.push(("WORKER_CONCURRENCY", "0"));
        assert!(Config::from_lookup(env(&pairs)).is_err());
        let mut pairs = BASE.to_vec();
        pairs[6] = ("WORKER_POOL", "gpu");
        assert!(matches!(
            Config::from_lookup(env(&pairs)),
            Err(ConfigError::Invalid("WORKER_POOL", _))
        ));
        let mut pairs = BASE.to_vec();
        pairs.push(("LOG_FORMAT", "xml"));
        assert!(matches!(
            Config::from_lookup(env(&pairs)),
            Err(ConfigError::Invalid("LOG_FORMAT", _))
        ));
    }

    #[test]
    fn scratch_limits_and_log_format() {
        let mut pairs = BASE.to_vec();
        pairs.extend([
            ("SCRATCH_MAX_BYTES", "0"),
            ("SCRATCH_MIN_FREE_BYTES", "1000"),
            ("LOG_FORMAT", "text"),
            ("WORKER_MEMORY_BYTES", "3221225472"),
        ]);
        let c = Config::from_lookup(env(&pairs)).unwrap();
        assert_eq!(c.scratch_max_bytes, None, "0 means no cap");
        assert_eq!(c.scratch_min_free_bytes, 1000);
        assert_eq!(c.log_format, LogFormat::Text);
        assert_eq!(c.memory_bytes, Some(3 * 1024 * 1024 * 1024));
    }
}
