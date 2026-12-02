//! `xp-worker`: the media worker. `xp-worker` runs the pool given by `WORKER_POOL`;
//! `xp-worker healthcheck` exits 0 when the database answers and the heartbeat file is
//! younger than 90 s. The heartbeat file is touched only while the database answers **and**
//! the claim loop (or a running job's lease renewal) made progress in the last 60 s (O-11).

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use domain::clock::{Clock, SystemClock};
use domain::media::Pool;
use sqlx::postgres::PgPoolOptions;
use storage::{ObjectStore, S3Store};
use tokio_util::sync::CancellationToken;
use worker::config::{Config, LogFormat};
use worker::maintenance;
use worker::pipelines::MediaProcessor;
use worker::runner::{Runner, RunnerOptions};
use worker::scratch::{Limits, Scratch};

const HEARTBEAT_MAX_AGE: Duration = Duration::from_secs(90);
const ALIVE_EVERY: Duration = Duration::from_secs(15);
const TICK_EVERY: Duration = Duration::from_secs(30);
const SCHEDULE_EVERY: Duration = Duration::from_secs(60);
/// The claim loop must have made progress this recently for the heartbeat file to be touched.
const LOOP_MAX_AGE_SECS: i64 = 60;

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("xp-worker: {e}");
            return ExitCode::FAILURE;
        }
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    match config.log_format {
        LogFormat::Json => tracing_subscriber::fmt()
            .json()
            .with_env_filter(filter)
            .init(),
        LogFormat::Text => tracing_subscriber::fmt().with_env_filter(filter).init(),
    }
    worker::tools::configure_threads(config.tool_threads);
    let result = match std::env::args().nth(1).as_deref() {
        Some("healthcheck") => healthcheck(&config).await,
        None | Some("run") => run(config).await,
        Some(other) => Err(format!(
            "unknown command {other:?} (use run or healthcheck)"
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xp-worker: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn connect(config: &Config, max: u32) -> Result<sqlx::PgPool, String> {
    let pool = PgPoolOptions::new()
        .max_connections(max)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&config.database_url)
        .await
        .map_err(|e| format!("database: {e}"))?;
    let who: String = sqlx::query_scalar("select current_user::text")
        .fetch_one(&pool)
        .await
        .map_err(|e| format!("database: {e}"))?;
    if who != "xp_worker" {
        return Err(format!(
            "WORKER_DATABASE_URL must log in as xp_worker (got {who})"
        ));
    }
    Ok(pool)
}

async fn healthcheck(config: &Config) -> Result<(), String> {
    let pool = connect(config, 1).await?;
    sqlx::query("select 1")
        .execute(&pool)
        .await
        .map_err(|e| format!("database: {e}"))?;
    let modified = std::fs::metadata(&config.heartbeat_file)
        .and_then(|m| m.modified())
        .map_err(|e| format!("heartbeat file: {e}"))?;
    let age = modified.elapsed().unwrap_or_default();
    if age > HEARTBEAT_MAX_AGE {
        return Err(format!("heartbeat is {} s old", age.as_secs()));
    }
    Ok(())
}

async fn run(config: Config) -> Result<(), String> {
    tracing::info!(?config, "starting");
    let db = connect(&config, u32::try_from(config.concurrency).unwrap_or(1) + 3).await?;
    let store: Arc<dyn ObjectStore> = Arc::new(
        S3Store::new(&config.storage)
            .await
            .map_err(|e| format!("storage: {e}"))?,
    );
    let scratch = Scratch::with_owner(
        &config.scratch_dir,
        &config.worker_id,
        Limits {
            capacity: config.scratch_max_bytes,
            min_free: config.scratch_min_free_bytes,
        },
    )
    .map_err(|e| format!("scratch {}: {e}", config.scratch_dir.display()))?;
    let swept = scratch
        .sweep_on_start()
        .map_err(|e| format!("scratch sweep: {e}"))?;
    if swept > 0 {
        tracing::warn!(swept, "removed job directories left by an earlier run");
    }
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let shutdown = CancellationToken::new();
    tokio::spawn(stop_on_signal(shutdown.clone()));

    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(maintenance_loop(
        db.clone(),
        clock.clone(),
        config.pool,
        config.scratch_dir.clone(),
        shutdown.clone(),
    ));
    let runner = Arc::new(Runner::new(
        db.clone(),
        store,
        Arc::new(scratch),
        clock,
        Arc::new(MediaProcessor),
        RunnerOptions::for_pool(config.pool, &config.worker_id),
        shutdown.clone(),
    ));
    tasks.spawn(alive_loop(
        db.clone(),
        runner.clone(),
        config.heartbeat_file.clone(),
        shutdown.clone(),
    ));
    for _ in 0..config.concurrency {
        let runner = runner.clone();
        tasks.spawn(async move { runner.run_loop().await });
    }
    while tasks.join_next().await.is_some() {}
    tracing::info!("stopped");
    Ok(())
}

async fn stop_on_signal(shutdown: CancellationToken) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = tokio::signal::ctrl_c() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    tracing::info!("stop requested: finishing up and releasing leases");
    shutdown.cancel();
}

/// Touch the heartbeat file while the database answers and the runner makes progress.
async fn alive_loop(
    db: sqlx::PgPool,
    runner: Arc<Runner>,
    file: std::path::PathBuf,
    shutdown: CancellationToken,
) {
    while !shutdown.is_cancelled() {
        let loop_age = chrono::Utc::now().timestamp() - runner.last_alive();
        if loop_age > LOOP_MAX_AGE_SECS {
            tracing::warn!(
                loop_age,
                "the claim loop made no progress; heartbeat not renewed"
            );
        } else if sqlx::query("select 1").execute(&db).await.is_ok()
            && let Err(e) = std::fs::write(&file, b"")
        {
            tracing::warn!(error = %e, "could not write the heartbeat file");
        }

        tokio::select! {
            _ = tokio::time::sleep(ALIVE_EVERY) => {}
            _ = shutdown.cancelled() => {}
        }
    }
}

/// Every pool reaps expired leases; the general pool also schedules maintenance jobs.
async fn maintenance_loop(
    db: sqlx::PgPool,
    clock: Arc<dyn Clock>,
    pool: Pool,
    scratch_root: std::path::PathBuf,
    shutdown: CancellationToken,
) {
    let mut last_schedule: Option<tokio::time::Instant> = None;
    while !shutdown.is_cancelled() {
        if let Err(e) = maintenance::tick(&db, clock.now()).await {
            tracing::warn!(error = %e, "maintenance tick failed");
        }
        if let Err(e) = maintenance::reclaim_scratch(&db, &scratch_root, clock.now()).await {
            tracing::warn!(error = %e, "could not reclaim scratch reservations");
        }
        if let Err(e) = maintenance::report_scratch(&db, pool, &scratch_root).await {
            tracing::warn!(error = %e, "could not report the scratch disk");
        }
        let due = last_schedule.is_none_or(|t| t.elapsed() >= SCHEDULE_EVERY);
        if pool == Pool::General && due {
            match maintenance::schedule(&db, clock.now()).await {
                Ok(_) => last_schedule = Some(tokio::time::Instant::now()),
                Err(e) => tracing::warn!(error = %e, "scheduling maintenance failed"),
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(TICK_EVERY) => {}
            _ = shutdown.cancelled() => {}
        }
    }
}
