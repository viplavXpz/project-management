//! The watchdog (Plan 8 H7, D16/D17): its own service and database role (`xp_ops`: it executes
//! a short list of functions and has no table rights). Every minute it:
//!
//! - looks at the site (API readiness, web sign-in page), the Docker disk, the TLS certificate;
//! - reports the Docker disk, then reads the disk samples (the worker reports its scratch
//!   pools), the backup outcomes (`app.ops_backup_status`), the WAL archiver, dead jobs and the
//!   sign-in lockout rows;
//! - raises record bursts (`abuse::raise_bursts`);
//! - raises every alert through Plan 7's `notify::alerts::raise` (cross-plan ruling 4): Admins
//!   get it in-app, by email and on WhatsApp (`xp_admin_alert`), at once, never muted, a WhatsApp
//!   opt-out falling back to email;
//! - writes the result of each check to `app.ops_checks` for the Admin System page.
//!
//! The one thing Plan 8 adds to that interface is the direct fallback email
//! (`ALERT_FALLBACK_EMAIL`, [`sink::Fallback`]): used when the database cannot take an alert, and
//! when the notifier has not sent the alerts waiting for it.

pub mod checks;
pub mod probes;
pub mod sink;

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use domain::ids::UserId;
use providers::EmailSender;
use sqlx::PgPool;
use tokio_util::sync::CancellationToken;

use crate::abuse::{self, AdminAlertDraft, Plan7Alerts, RaiseAlert};
use checks::{SiteProbe, SiteState, Verdict};
use sink::{Fallback, Why};

/// How far back the watchdog looks for sign-in lockout rows its sibling may have failed to raise.
const SIGN_IN_BACKSTOP_MINUTES: i64 = 15;
/// The file each round touches (the container health check reads its age).
pub const ROUND_FILE: &str = "/tmp/xp-watchdog-round";
/// The health check fails when the last round is older than this.
pub const ROUND_MAX_AGE: Duration = Duration::from_secs(180);
/// A heartbeat URL is pinged this often.
pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(300);

/// What the watchdog reads from its environment.
#[derive(Clone)]
pub struct WatchdogConfig {
    /// `WATCHDOG_DATABASE_URL`: `xp_ops`.
    pub database_url: String,
    /// `APP_ORIGIN`: the links in alerts; its host is the certificate's name.
    pub app_origin: String,
    pub app_host: String,
    /// `WATCHDOG_API_URL` (default `http://api:8080`) and `WATCHDOG_WEB_URL` (`http://web:3000`).
    pub api_url: String,
    pub web_url: String,
    /// `WATCHDOG_TLS_ADDR` (`caddy:443`); the check runs only for an https origin.
    pub tls_addr: Option<String>,
    /// `WATCHDOG_HEARTBEAT_URL`: pinged every 5 minutes (a dead-man's switch for the box).
    pub heartbeat_url: Option<String>,
    /// `ALERT_FALLBACK_EMAIL`.
    pub fallback_to: Vec<String>,
    /// `WATCHDOG_EXPECT_BACKUPS=on`: alert on missing backups and a failing WAL archive.
    pub expect_backups: bool,
    /// `WATCHDOG_DISK_PATH` (default `/`).
    pub disk_path: String,
    /// `WATCHDOG_INTERVAL_SECS` (default 60).
    pub interval: Duration,
}

impl std::fmt::Debug for WatchdogConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatchdogConfig")
            .field("database_url", &"<set>")
            .field("app_origin", &self.app_origin)
            .field("api_url", &self.api_url)
            .field("web_url", &self.web_url)
            .field("tls_addr", &self.tls_addr)
            .field(
                "heartbeat_url",
                &self.heartbeat_url.as_ref().map(|_| "<set>"),
            )
            .field("fallback_recipients", &self.fallback_to.len())
            .field("expect_backups", &self.expect_backups)
            .field("disk_path", &self.disk_path)
            .field("interval", &self.interval)
            .finish()
    }
}

impl WatchdogConfig {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let get = |k: &str| {
            get(k)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let req = |k: &str| get(k).ok_or_else(|| format!("{k} is not set"));
        let database_url = req("WATCHDOG_DATABASE_URL")?;
        let app_origin = req("APP_ORIGIN")?.trim_end_matches('/').to_string();
        let (scheme, rest) = app_origin
            .split_once("://")
            .ok_or("APP_ORIGIN must be an origin like https://portal.example.com")?;
        let app_host = rest.split('/').next().unwrap_or(rest).to_string();
        let flag = |k: &str, default: bool| match get(k).as_deref() {
            None => Ok(default),
            Some("on" | "true" | "1") => Ok(true),
            Some("off" | "false" | "0") => Ok(false),
            Some(other) => Err(format!("{k}: {other:?} is not on or off")),
        };
        let interval = match get("WATCHDOG_INTERVAL_SECS") {
            None => Duration::from_secs(60),
            Some(v) => Duration::from_secs(
                v.parse::<u64>()
                    .ok()
                    .filter(|n| (1..=3600).contains(n))
                    .ok_or("WATCHDOG_INTERVAL_SECS must be 1 to 3600")?,
            ),
        };
        Ok(WatchdogConfig {
            database_url,
            tls_addr: (scheme == "https")
                .then(|| get("WATCHDOG_TLS_ADDR").unwrap_or_else(|| "caddy:443".to_string())),
            app_host: app_host.split(':').next().unwrap_or(&app_host).to_string(),
            app_origin,
            api_url: get("WATCHDOG_API_URL").unwrap_or_else(|| "http://api:8080".into()),
            web_url: get("WATCHDOG_WEB_URL").unwrap_or_else(|| "http://web:3000".into()),
            heartbeat_url: get("WATCHDOG_HEARTBEAT_URL"),
            fallback_to: get("ALERT_FALLBACK_EMAIL")
                .map(|v| sink::parse_recipients(&v))
                .unwrap_or_default(),
            expect_backups: flag("WATCHDOG_EXPECT_BACKUPS", false)?,
            disk_path: get("WATCHDOG_DISK_PATH").unwrap_or_else(|| "/".into()),
            interval,
        })
    }
}

/// What the loop saw outside the database this round.
#[derive(Debug, Clone, Default)]
pub struct Observed {
    pub site: Option<SiteProbe>,
    /// The certificate's end date, when it could be read.
    pub tls_not_after: Option<DateTime<Utc>>,
    /// Free and total bytes of the Docker disk.
    pub docker_disk: Option<(i64, i64)>,
}

/// What one round did (the loop logs it; tests read it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickReport {
    /// The database answered.
    pub db_ok: bool,
    /// Alerts raised through Plan 7 (a repeated dedupe key is not counted).
    pub raised: usize,
    /// Fallback emails sent.
    pub fallback: usize,
}

/// The watchdog's memory between rounds.
pub struct Watchdog {
    origin: String,
    expect_backups: bool,
    started: DateTime<Utc>,
    site: SiteState,
    db_strikes: u32,
    db_down_since: Option<DateTime<Utc>>,
    /// Disks that were low last round (for the "back to normal" notice, OPS-14).
    disks_low: std::collections::BTreeSet<String>,
    fallback: Fallback,
}

impl Watchdog {
    pub fn new(
        origin: &str,
        expect_backups: bool,
        fallback_to: Vec<String>,
        email: Arc<dyn EmailSender>,
        now: DateTime<Utc>,
    ) -> Self {
        Watchdog {
            origin: origin.trim_end_matches('/').to_string(),
            expect_backups,
            started: now,
            site: SiteState::default(),
            db_strikes: 0,
            db_down_since: None,
            disks_low: std::collections::BTreeSet::new(),
            fallback: Fallback::new(fallback_to, email),
        }
    }

    /// One round at `now` against the `xp_ops` pool, with what the probes saw.
    pub async fn tick(&mut self, pool: &PgPool, obs: &Observed, now: DateTime<Utc>) -> TickReport {
        let mut report = TickReport::default();
        let site = match &obs.site {
            Some(p) => checks::site(&mut self.site, p, now, &self.origin),
            None => Verdict::ok("not checked"),
        };
        let tls = checks::tls(obs.tls_not_after, now, &self.origin);

        let mut conn = match pool.acquire().await {
            Ok(c) => c,
            Err(e) => {
                self.db_strikes = self.db_strikes.saturating_add(1);
                tracing::error!(error = %e, strikes = self.db_strikes, "the database does not answer");
                let mut drafts: Vec<AdminAlertDraft> = site.alerts;
                drafts.extend(tls.alerts);
                if let Some((free, total)) = obs.docker_disk {
                    let sample = db::ops::DiskSample {
                        name: "docker".into(),
                        at: now,
                        free_bytes: free,
                        total_bytes: total,
                    };
                    drafts.extend(checks::disk(&[sample], now, &self.origin).alerts);
                }
                if self.db_strikes >= checks::SITE_STRIKES {
                    let since = *self.db_down_since.get_or_insert(now);
                    drafts.push(AdminAlertDraft {
                        kind: "SiteDown",
                        dedupe_key: format!(
                            "db_down:{}:{}",
                            since.timestamp(),
                            now.timestamp() / (checks::SITE_REPEAT_MINUTES * 60)
                        ),
                        count: i64::from(self.db_strikes),
                        title: "The database does not answer".into(),
                        detail: format!(
                            "The database has not answered the watchdog since {} UTC. The site cannot work without it.",
                            since.format("%d %b %H:%M")
                        ),
                    });
                }
                for d in &drafts {
                    report.fallback += self.fallback.send(d, Why::DatabaseDown, now).await;
                }
                return report;
            }
        };
        report.db_ok = true;
        self.db_strikes = 0;
        let back_from = self.db_down_since.take();

        let mut verdicts: Vec<(&'static str, Verdict)> = vec![("site", site), ("tls", tls)];
        let mut to_raise: Vec<AdminAlertDraft> = Vec::new();
        if let Some(since) = back_from {
            let minutes = (now - since).num_minutes().max(0);
            to_raise.push(AdminAlertDraft {
                kind: "SiteRecovered",
                dedupe_key: format!("db_back:{}", since.timestamp()),
                count: minutes,
                title: "The database answers again".into(),
                detail: format!("The database was out of reach for about {minutes} minutes."),
            });
        }
        macro_rules! db_try {
            ($e:expr, $what:literal) => {
                match $e {
                    Ok(v) => Some(v),
                    Err(e) => {
                        tracing::error!(error = %e, check = $what, "watchdog read failed");
                        None
                    }
                }
            };
        }
        if let Some((free, total)) = obs.docker_disk {
            let _ = db_try!(
                db::ops::report_disk(&mut conn, "docker", free, total).await,
                "disk report"
            );
        }
        if let Some(samples) = db_try!(db::ops::disk_latest(&mut conn).await, "disk") {
            let mut v = checks::disk(&samples, now, &self.origin);
            v.alerts.extend(checks::disk_recovered(
                &mut self.disks_low,
                &samples,
                now,
                &self.origin,
            ));
            verdicts.push(("disk", v));
        }
        if self.expect_backups {
            let first = db_try!(
                db::ops::check_since(&mut conn, "watchdog").await,
                "first seen"
            )
            .flatten()
            .unwrap_or(self.started)
            .min(self.started);
            if let Some(status) = db_try!(db::ops::backup_status(&mut conn).await, "backups") {
                verdicts.push((
                    "backups",
                    checks::backups(&status, first, now, &self.origin),
                ));
            }
            if let Some(a) = db_try!(db::ops::archiver(&mut conn).await, "archive") {
                verdicts.push(("archive", checks::archive(&a, now, &self.origin)));
            }
        }
        // One "jobs" line: the media jobs' and the sales jobs' dead letters, and every queue's
        // oldest waiting item (A14).
        let day_ago = now - chrono::Duration::hours(24);
        let mut jobs: Option<Verdict> = None;
        let mut add = |v: Verdict| {
            jobs = Some(match jobs.take() {
                Some(j) => j.and(v),
                None => v,
            });
        };
        if let Some((n, _)) = db_try!(db::ops::dead_jobs(&mut conn, day_ago).await, "jobs") {
            add(checks::dead_jobs(n, now, &self.origin));
        }
        if let Some((n, _)) = db_try!(
            db::ops::dead_sales_jobs(&mut conn, day_ago).await,
            "sales jobs"
        ) {
            add(checks::dead_sales_jobs(n, now, &self.origin));
        }
        if let Some(ages) = db_try!(db::ops::queue_ages(&mut conn, now).await, "queues") {
            add(checks::queues(&ages, now, &self.origin));
        }
        if let Some(v) = jobs {
            verdicts.push(("jobs", v));
        }
        let stuck = db_try!(
            db::ops::stuck_alerts(
                &mut conn,
                now,
                chrono::Duration::minutes(checks::STUCK_AFTER_MINUTES)
            )
            .await,
            "notifier"
        );
        let notifier = stuck.map(|rows| checks::stuck(&rows, &self.origin));

        // Raise through Plan 7. A refusal (the database cannot take it) goes to the fallback.
        for (_, v) in &verdicts {
            to_raise.extend(v.alerts.iter().cloned());
        }
        for d in &to_raise {
            match Plan7Alerts.raise(&mut conn, d, now).await {
                Ok(true) => report.raised += 1,
                Ok(false) => {}
                Err(e) => {
                    tracing::error!(error = %e, kind = d.kind, "could not raise an alert");
                    report.fallback += self.fallback.send(d, Why::DatabaseDown, now).await;
                }
            }
        }
        // Record bursts (D9) and the sign-in lockout backstop (H6): raised by the code that
        // owns their wording.
        match abuse::raise_bursts(&mut conn, &Plan7Alerts, &self.origin, now).await {
            Ok(n) => report.raised += n,
            Err(e) => tracing::error!(error = %e, "burst check failed"),
        }
        let since = now - chrono::Duration::minutes(SIGN_IN_BACKSTOP_MINUTES);
        if let Some(rows) = db_try!(
            db::ops::sign_in_alerts_since(&mut conn, since).await,
            "sign-ins"
        ) {
            for row in rows {
                let draft = abuse::sign_in_alert(
                    UserId(row.user_id.0),
                    i64::from(row.failures),
                    &self.origin,
                    row.at,
                );
                match Plan7Alerts.raise(&mut conn, &draft, now).await {
                    Ok(true) => report.raised += 1,
                    Ok(false) => {}
                    Err(e) => tracing::error!(error = %e, "could not raise a sign-in alert"),
                }
            }
        }
        // The notifier is the way alerts leave: when it holds some back, email directly.
        if let Some(v) = &notifier {
            for d in &v.alerts {
                report.fallback += self.fallback.send(d, Why::NotifierStalled, now).await;
            }
        }
        // What the System page shows.
        if let Some(v) = notifier {
            verdicts.push(("notifier", v));
        }
        verdicts.push(("watchdog", Verdict::ok("running")));
        verdicts.push(("database", Verdict::ok("answers")));
        for (kind, v) in &verdicts {
            let _ = db_try!(
                db::ops::report_check(&mut conn, kind, v.ok, &v.detail, now).await,
                "report"
            );
        }
        report
    }
}

/// `WATCHDOG_ROUND_FILE` or [`ROUND_FILE`].
fn round_file() -> String {
    std::env::var("WATCHDOG_ROUND_FILE").unwrap_or_else(|_| ROUND_FILE.to_string())
}

/// The container health check: the last round finished within [`ROUND_MAX_AGE`].
pub fn healthcheck() -> Result<(), String> {
    let modified = std::fs::metadata(round_file())
        .and_then(|m| m.modified())
        .map_err(|e| format!("round file: {e}"))?;
    let age = modified.elapsed().unwrap_or_default();
    if age > ROUND_MAX_AGE {
        return Err(format!("the last round was {} s ago", age.as_secs()));
    }
    Ok(())
}

/// Connect as `xp_ops`: two connections, five seconds to get one.
pub async fn connect(url: &str) -> Result<PgPool, sqlx::Error> {
    db::pool::guarded_pool_options(2, Duration::from_secs(5)).connect_lazy(url)
}

/// The loop: a round every `interval` until `shutdown`; a heartbeat ping every five minutes.
pub async fn run(
    cfg: WatchdogConfig,
    email: Arc<dyn EmailSender>,
    shutdown: CancellationToken,
) -> Result<(), String> {
    let pool = connect(&cfg.database_url)
        .await
        .map_err(|e| e.to_string())?;
    let http = probes::http_client();
    let mut dog = Watchdog::new(
        &cfg.app_origin,
        cfg.expect_backups,
        cfg.fallback_to.clone(),
        email,
        Utc::now(),
    );
    let mut ticker = tokio::time::interval(cfg.interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_beat: Option<DateTime<Utc>> = None;
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => return Ok(()),
            _ = ticker.tick() => {}
        }
        let now = Utc::now();
        let obs = Observed {
            site: Some(probes::site(&http, &cfg.api_url, &cfg.web_url).await),
            tls_not_after: match &cfg.tls_addr {
                Some(addr) => probes::tls_not_after(addr, &cfg.app_host).await,
                None => None,
            },
            docker_disk: probes::disk(&cfg.disk_path),
        };
        let report = dog.tick(&pool, &obs, now).await;
        let _ = std::fs::write(round_file(), now.to_rfc3339());
        tracing::info!(
            db_ok = report.db_ok,
            raised = report.raised,
            fallback = report.fallback,
            "round done"
        );
        if let Some(url) = &cfg.heartbeat_url
            && last_beat.is_none_or(|b| (now - b).to_std().unwrap_or_default() >= HEARTBEAT_EVERY)
        {
            // Pinged only when the round could reach the database: a stuck watchdog or a dead
            // box stops the pings, and the external service raises the alarm.
            if report.db_ok {
                match http.get(url).send().await {
                    Ok(_) => last_beat = Some(now),
                    Err(e) => tracing::warn!(error = %e, "heartbeat ping failed"),
                }
            }
        }
    }
}
