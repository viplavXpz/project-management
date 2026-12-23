//! The watchdog's checks (D16) as pure functions: what was observed and the clock in, a
//! [`Verdict`] out. Each alert is an [`AdminAlertDraft`] raised through Plan 7's
//! `notify::alerts::raise` (cross-plan ruling 4); Plan 7 drops a repeated dedupe key within six
//! hours, so a rule that repeats ("every 30 minutes while down", "daily", "hourly") puts its time
//! bucket in the key and is simply raised again every minute while the condition holds.
//!
//! Alerts never carry notes, comment text or client names: counts, codes, disk names and links.

use chrono::{DateTime, Duration, Utc};
use db::ops::{Archiver, BackupKind, DiskSample, QueueAge, StuckAlert};

use crate::abuse::AdminAlertDraft;

/// A backup is missing after this long without a good one.
pub const BACKUP_MAX_AGE_HOURS: i64 = 26;
/// WAL archiving is failing when nothing was archived for this long.
pub const ARCHIVE_MAX_AGE_MINUTES: i64 = 30;
/// A certificate expiring within this many days alerts.
pub const TLS_WARN_DAYS: i64 = 14;
/// Free space below this share of the disk is "low": more than 80 % used (the 80 GB server's
/// budget in docs/operations/deploy.md; small-server plan S3).
pub const DISK_LOW_PERCENT: f64 = 20.0;
/// Free space below this share is "critical".
pub const DISK_CRITICAL_PERCENT: f64 = 5.0;
/// Free space below this many bytes is "low" (10 GiB), on disks of at least [`DISK_FLOOR_APPLIES_FROM`].
pub const DISK_LOW_BYTES: i64 = 10 * 1024 * 1024 * 1024;
/// The byte floor is meaningless on a small disk (it would alert forever): from 40 GiB only.
pub const DISK_FLOOR_APPLIES_FROM: i64 = 40 * 1024 * 1024 * 1024;
/// Consecutive failed site checks before an alert.
pub const SITE_STRIKES: u32 = 2;
/// SiteDown repeats this often while the site stays down.
pub const SITE_REPEAT_MINUTES: i64 = 30;
/// Alerts the notifier has not picked up after this long are "stuck" (the fallback email goes).
pub const STUCK_AFTER_MINUTES: i64 = 3;
/// A due sales job or notification still waiting after this long: `QueueStuck` (A14).
pub const QUEUE_STUCK_MINUTES: i64 = 30;
/// The same for a media job: a batch of large uploads can keep the media workers busy for a
/// while on the small server, so they get longer.
pub const MEDIA_QUEUE_STUCK_MINUTES: i64 = 120;

/// What a check found: healthy or not, a line for the System page, and the alerts to raise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub ok: bool,
    /// At most 300 characters, no personal data.
    pub detail: String,
    pub alerts: Vec<AdminAlertDraft>,
}

impl Verdict {
    pub fn ok(detail: impl Into<String>) -> Self {
        Verdict {
            ok: true,
            detail: detail.into(),
            alerts: Vec::new(),
        }
    }

    fn problem(detail: impl Into<String>, alerts: Vec<AdminAlertDraft>) -> Self {
        Verdict {
            ok: false,
            detail: detail.into(),
            alerts,
        }
    }

    /// Two checks shown as one line of the System page: healthy when both are, both details,
    /// every alert.
    pub fn and(mut self, other: Verdict) -> Self {
        self.ok &= other.ok;
        self.detail = format!("{}; {}", self.detail, other.detail);
        self.alerts.extend(other.alerts);
        self
    }
}

fn link(origin: &str) -> String {
    format!("{}/settings/health/system", origin.trim_end_matches('/'))
}

fn draft(
    kind: &'static str,
    dedupe_key: String,
    title: impl Into<String>,
    detail: impl Into<String>,
    count: i64,
) -> AdminAlertDraft {
    AdminAlertDraft {
        kind,
        dedupe_key,
        count,
        title: title.into(),
        detail: detail.into(),
    }
}

fn ist_day(now: DateTime<Utc>) -> String {
    now.with_timezone(&domain::clock::studio_tz())
        .date_naive()
        .format("%Y-%m-%d")
        .to_string()
}

fn hour_bucket(now: DateTime<Utc>) -> String {
    now.format("%Y-%m-%dT%H").to_string()
}

fn gib(bytes: i64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

// ---------------------------------------------------------------------------------------------
// Site
// ---------------------------------------------------------------------------------------------

/// What one round of site probes saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteProbe {
    pub api_ok: bool,
    pub web_ok: bool,
}

/// Carried between rounds: consecutive failures, and since when the site is down once alerted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteState {
    pub failures: u32,
    pub down_since: Option<DateTime<Utc>>,
}

fn what_failed(p: &SiteProbe) -> &'static str {
    match (p.api_ok, p.web_ok) {
        (false, false) => "the API and the web app do not answer",
        (false, true) => "the API does not answer",
        (true, false) => "the web app does not answer",
        (true, true) => "",
    }
}

/// `SiteDown` after [`SITE_STRIKES`] failed rounds in a row, repeated every
/// [`SITE_REPEAT_MINUTES`] while it lasts; `SiteRecovered` once, after it.
pub fn site(
    state: &mut SiteState,
    probe: &SiteProbe,
    now: DateTime<Utc>,
    app_origin: &str,
) -> Verdict {
    if probe.api_ok && probe.web_ok {
        state.failures = 0;
        let Some(since) = state.down_since.take() else {
            return Verdict::ok("the API and the web app answer");
        };
        let minutes = (now - since).num_minutes().max(0);
        return Verdict {
            ok: true,
            detail: format!("back after {minutes} minutes"),
            alerts: vec![draft(
                "SiteRecovered",
                format!("site_recovered:{}", since.timestamp()),
                "The site is back",
                format!(
                    "The site answers again after about {minutes} minutes. {}",
                    link(app_origin)
                ),
                minutes,
            )],
        };
    }
    state.failures = state.failures.saturating_add(1);
    let why = what_failed(probe);
    if state.failures < SITE_STRIKES {
        return Verdict::problem(format!("one failed check: {why}"), Vec::new());
    }
    let since = *state.down_since.get_or_insert(now);
    let bucket = now.timestamp() / (SITE_REPEAT_MINUTES * 60);
    Verdict::problem(
        format!("down since {}: {why}", since.format("%H:%M UTC")),
        vec![draft(
            "SiteDown",
            format!("site_down:{}:{bucket}", since.timestamp()),
            "The site is down",
            format!(
                "Two checks a minute apart failed: {why}. Down since {} UTC. {}",
                since.format("%d %b %H:%M"),
                link(app_origin)
            ),
            i64::from(state.failures),
        )],
    )
}

// ---------------------------------------------------------------------------------------------
// Disks
// ---------------------------------------------------------------------------------------------

fn percent_free(s: &DiskSample) -> f64 {
    s.free_bytes as f64 * 100.0 / s.total_bytes.max(1) as f64
}

/// Docker disk or a worker scratch pool: `DiskLow` (more than 80 % used or < 10 GiB free, daily) and the
/// stronger `DiskCritical` (< 5 %, hourly; Plan 7's `disk_full`). Only the worse one is raised.
pub fn disk(samples: &[DiskSample], now: DateTime<Utc>, app_origin: &str) -> Verdict {
    if samples.is_empty() {
        return Verdict::ok("no disk samples yet");
    }
    let mut alerts = Vec::new();
    let mut lines = Vec::new();
    for s in samples {
        let pct = percent_free(s);
        let critical = pct < DISK_CRITICAL_PERCENT;
        let low = pct < DISK_LOW_PERCENT
            || (s.total_bytes >= DISK_FLOOR_APPLIES_FROM && s.free_bytes < DISK_LOW_BYTES);
        let line = format!(
            "{}: {} free of {} ({pct:.0}%)",
            s.name,
            gib(s.free_bytes),
            gib(s.total_bytes)
        );
        if critical {
            alerts.push(draft(
                "DiskFull",
                format!("disk_full:{}:{}", s.name, hour_bucket(now)),
                format!("Disk almost full: {}", s.name),
                format!(
                    "{line}. Free space before it stops the site. {}",
                    link(app_origin)
                ),
                s.free_bytes,
            ));
        } else if low {
            alerts.push(draft(
                "DiskLow",
                format!("disk_low:{}:{}", s.name, ist_day(now)),
                format!("Disk space is low: {}", s.name),
                format!("{line}. {}", link(app_origin)),
                s.free_bytes,
            ));
        }
        lines.push(line);
    }
    let detail = lines.join("; ");
    if alerts.is_empty() {
        Verdict::ok(detail)
    } else {
        Verdict::problem(detail, alerts)
    }
}

/// Is this sample worse than the "low" line (the same test as [`disk`])?
fn disk_is_low(s: &DiskSample) -> bool {
    percent_free(s) < DISK_LOW_PERCENT
        || (s.total_bytes >= DISK_FLOOR_APPLIES_FROM && s.free_bytes < DISK_LOW_BYTES)
}

/// OPS-14: tell the Admins when a disk that was alerting is fine again. `alerting` holds the
/// names of the disks that were low last round; one `SiteRecovered`-kind alert per disk is
/// raised the round it leaves that set.
pub fn disk_recovered(
    alerting: &mut std::collections::BTreeSet<String>,
    samples: &[DiskSample],
    now: DateTime<Utc>,
    app_origin: &str,
) -> Vec<AdminAlertDraft> {
    let mut out = Vec::new();
    for s in samples {
        if disk_is_low(s) {
            alerting.insert(s.name.clone());
        } else if alerting.remove(&s.name) {
            out.push(draft(
                "SiteRecovered",
                format!("disk_recovered:{}:{}", s.name, now.timestamp()),
                format!("Disk space is back to normal: {}", s.name),
                format!(
                    "{}: {} free of {} ({:.0}%). {}",
                    s.name,
                    gib(s.free_bytes),
                    gib(s.total_bytes),
                    percent_free(s),
                    link(app_origin)
                ),
                s.free_bytes,
            ));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Backups and the WAL archive
// ---------------------------------------------------------------------------------------------

/// The nightly dump and base backup (and the restore drill, for failure only):
/// - `BackupFailed`: the newest run of a kind failed (daily while it stays the newest);
/// - `BackupMissing`: no good dump or base backup in 26 hours, or none recorded since the
///   watchdog first ran more than 26 hours ago (`first_seen`).
pub fn backups(
    status: &[BackupKind],
    first_seen: DateTime<Utc>,
    now: DateTime<Utc>,
    app_origin: &str,
) -> Verdict {
    let mut alerts = Vec::new();
    let mut lines = Vec::new();
    let max_age = Duration::hours(BACKUP_MAX_AGE_HOURS);
    for kind in ["dump", "base", "drill"] {
        let row = status.iter().find(|b| b.kind == kind);
        let label = match kind {
            "dump" => "nightly dump",
            "base" => "base backup",
            _ => "restore drill",
        };
        if row.and_then(|r| r.last_ok) == Some(false) {
            alerts.push(draft(
                "BackupFailed",
                format!("backup_failed:{kind}:{}", ist_day(now)),
                format!("The {label} failed"),
                format!(
                    "The latest {label} reported a failure. {}",
                    link(app_origin)
                ),
                1,
            ));
            lines.push(format!("{kind}: last run failed"));
        } else if let Some(at) = row.and_then(|r| r.last_ok_at) {
            lines.push(format!("{kind}: good at {}", at.format("%d %b %H:%M UTC")));
        } else {
            lines.push(format!("{kind}: none yet"));
        }
        if kind == "drill" {
            continue;
        }
        let last_ok = row.and_then(|r| r.last_ok_at);
        let missing = match last_ok {
            Some(at) => now - at > max_age,
            None => now - first_seen > max_age,
        };
        if missing {
            alerts.push(draft(
                "BackupMissing",
                format!("backup_missing:{kind}:{}", ist_day(now)),
                format!("No good {label} in {BACKUP_MAX_AGE_HOURS} hours"),
                format!(
                    "The last good {label}: {}. {}",
                    last_ok.map_or("none recorded".to_string(), |a| a
                        .format("%d %b %H:%M UTC")
                        .to_string()),
                    link(app_origin)
                ),
                1,
            ));
        }
    }
    let detail = lines.join("; ");
    if alerts.is_empty() {
        Verdict::ok(detail)
    } else {
        Verdict::problem(detail, alerts)
    }
}

/// WAL archiving: failing when the newest failure is after the newest success, or nothing was
/// archived for 30 minutes. Call only when archiving is expected (the server has it on).
pub fn archive(a: &Archiver, now: DateTime<Utc>, app_origin: &str) -> Verdict {
    if !a.enabled {
        return Verdict::ok("archiving is off");
    }
    let failing = match (a.last_failed_at, a.last_archived_at) {
        (Some(failed), Some(done)) => failed > done,
        (Some(_), None) => true,
        _ => false,
    };
    let stale = match a.last_archived_at {
        Some(done) => now - done > Duration::minutes(ARCHIVE_MAX_AGE_MINUTES),
        None => true,
    };
    if !failing && !stale {
        return Verdict::ok(format!(
            "last WAL archived {}",
            a.last_archived_at
                .map_or("never".into(), |t| t.format("%H:%M UTC").to_string())
        ));
    }
    let why = if failing {
        "the last archive attempt failed"
    } else {
        "nothing was archived for 30 minutes"
    };
    Verdict::problem(
        why,
        vec![draft(
            "ArchiverFailing",
            format!("archiver_failing:{}", hour_bucket(now)),
            "WAL archiving is failing",
            format!(
                "Point-in-time recovery is at risk: {why} ({} failed so far). {}",
                a.failed_count,
                link(app_origin)
            ),
            a.failed_count,
        )],
    )
}

// ---------------------------------------------------------------------------------------------
// Dead jobs, certificate, stuck alerts
// ---------------------------------------------------------------------------------------------

/// Jobs that went to the dead letter in the last day: `JobsDead`, once a day. The kind of job
/// and its error are not in the alert (the Admin jobs page has them).
pub fn dead_jobs(n: i64, now: DateTime<Utc>, app_origin: &str) -> Verdict {
    if n == 0 {
        return Verdict::ok("no dead jobs in the last 24 hours");
    }
    Verdict::problem(
        format!("{n} dead in the last 24 hours"),
        vec![draft(
            "JobsDead",
            format!("jobs_dead:{}", ist_day(now)),
            "Background jobs failed for good",
            format!(
                "{n} background {} went to the dead letter in the last 24 hours. Look at the jobs page: {}/settings/health/jobs",
                if n == 1 { "job" } else { "jobs" },
                app_origin.trim_end_matches('/')
            ),
            n,
        )],
    )
}

/// Sales jobs (reminders, the morning hand-out, call sync, the mailbox check...) that went dead
/// in the last day: `JobsDead`, once a day, under its own key. Counts only (A14).
pub fn dead_sales_jobs(n: i64, now: DateTime<Utc>, app_origin: &str) -> Verdict {
    if n == 0 {
        return Verdict::ok("no dead sales jobs in the last 24 hours");
    }
    Verdict::problem(
        format!("{n} sales jobs dead in the last 24 hours"),
        vec![draft(
            "JobsDead",
            format!("sales_jobs_dead:{}", ist_day(now)),
            "Sales background jobs failed for good",
            format!(
                "{n} sales background {} (reminders, the morning hand-out, call sync, mailbox checks) failed four times in the last 24 hours and will not run again. The server operator can read why in the sales job table (docs/operations/alerts.md, \"Dead jobs\"). {}",
                if n == 1 { "job" } else { "jobs" },
                link(app_origin)
            ),
            n,
        )],
    )
}

/// What a queue is, for the System page and the alert.
fn queue_words(queue: &str) -> Option<(&'static str, &'static str, i64)> {
    Some(match queue {
        "media_jobs" => (
            "media jobs",
            "media processing jobs (videos, images, models, finals)",
            MEDIA_QUEUE_STUCK_MINUTES,
        ),
        "sales_jobs" => (
            "sales jobs",
            "sales background jobs (reminders, the morning hand-out, call sync, mailbox checks)",
            QUEUE_STUCK_MINUTES,
        ),
        "notify_outbox" => (
            "notifications",
            "notifications not yet prepared by the notifier",
            QUEUE_STUCK_MINUTES,
        ),
        "notify_sends" => (
            "messages",
            "notification emails and WhatsApp messages not yet sent",
            QUEUE_STUCK_MINUTES,
        ),
        _ => return None,
    })
}

/// A14: background work that is due and not picked up. The oldest waiting item of a queue past
/// [`QUEUE_STUCK_MINUTES`] ([`MEDIA_QUEUE_STUCK_MINUTES`] for media) raises `QueueStuck`, hourly
/// while it lasts, one per queue. A runner that stopped or crash-loops never makes a job
/// "dead": this is what notices it. Counts and ages only.
pub fn queues(ages: &[QueueAge], now: DateTime<Utc>, app_origin: &str) -> Verdict {
    let mut alerts = Vec::new();
    let mut late = Vec::new();
    for q in ages {
        let (Some((short, long, limit)), Some(oldest)) = (queue_words(&q.queue), q.oldest) else {
            continue;
        };
        let minutes = (now - oldest).num_minutes();
        if q.waiting == 0 || minutes <= limit {
            continue;
        }
        late.push(format!(
            "{short}: {} waiting, oldest {minutes} min",
            q.waiting
        ));
        let title = if q.queue.starts_with("notify_") {
            "Notifications are not going out"
        } else {
            "Background work is stuck"
        };
        alerts.push(draft(
            "QueueStuck",
            format!("queue_stuck:{}:{}", q.queue, hour_bucket(now)),
            title,
            format!(
                "Waiting: {} {long}. The oldest has waited {minutes} minutes (more than {limit}). The service that runs them may be stopped or stuck: see docs/operations/alerts.md, \"Stuck queues\". {}",
                q.waiting,
                link(app_origin)
            ),
            minutes,
        ));
    }
    if alerts.is_empty() {
        Verdict::ok("queues are moving")
    } else {
        Verdict::problem(late.join("; "), alerts)
    }
}

/// The certificate served for the site expires within 14 days: `TlsExpiring`, daily.
/// `None` = not checked (plain http, or the probe could not read it).
pub fn tls(not_after: Option<DateTime<Utc>>, now: DateTime<Utc>, app_origin: &str) -> Verdict {
    let Some(end) = not_after else {
        return Verdict::ok("not checked");
    };
    let days = (end - now).num_days();
    if days >= TLS_WARN_DAYS {
        return Verdict::ok(format!("valid for {days} more days"));
    }
    let what = if days < 0 {
        "has expired".to_string()
    } else {
        format!("expires in {days} days")
    };
    Verdict::problem(
        format!("the certificate {what}"),
        vec![draft(
            "TlsExpiring",
            format!("tls_expiring:{}", ist_day(now)),
            "The site's certificate is about to expire",
            format!(
                "The certificate {what} ({}). Caddy renews it by itself: check that port 80 reaches it. {}",
                end.format("%d %b %Y"),
                link(app_origin)
            ),
            days,
        )],
    )
}

/// Admin alerts the notifier has not picked up for [`STUCK_AFTER_MINUTES`] (it is down or
/// stuck): one `NotifierStalled` draft, for the direct fallback email only (raising it through
/// the same notifier would only add another stuck row). Titles of the waiting alerts only.
pub fn stuck(rows: &[StuckAlert], app_origin: &str) -> Verdict {
    if rows.is_empty() {
        return Verdict::ok("the notifier is keeping up");
    }
    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    Verdict::problem(
        format!("{} alert(s) waiting", rows.len()),
        vec![draft(
            "NotifierStalled",
            format!("notifier_stalled:{}", rows[0].id),
            "Alerts are not being sent",
            format!(
                "The notifier has not sent {} Admin alert(s) for {STUCK_AFTER_MINUTES} minutes: {}. Check the notifier service. {}",
                rows.len(),
                titles.join("; "),
                link(app_origin)
            ),
            i64::try_from(rows.len()).unwrap_or(0),
        )],
    )
}
