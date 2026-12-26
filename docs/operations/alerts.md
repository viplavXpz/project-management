# Alerts and monitoring

One small service, the **watchdog**, looks at the server every minute and tells the Admins when
something is wrong. This page says what it watches, who is told, how to read the **System** page, what to do when each alert arrives, and how to add an outside check that still works when the whole server is down.

Related: `deploy/backup/README.md` (backups), `docs/operations/deploy.md` (releases),
`docs/operations/launch-checklist.md` section 6 (the checks to run before launch).

## How an alert travels

1. The watchdog (compose service `watchdog`, role `xp_ops`) notices a problem and files an **Admin
   alert** with the notifier's one interface (`notify::alerts::raise`). Anything else that needs to
   alert (the API, the worker, a cron job) uses the same interface; from a shell it is
   `xp-notifier alert --kind <kind> --title "<title>" --detail "<detail>"`.
2. The notifier sends it **at once** to every person who holds the capability `alerts.receive`
   (the built-in Admin role): an in-app notice, an email, and a WhatsApp message with the template
   `xp_admin_alert`.
3. Alerts **cannot be muted** and ignore quiet hours. A person who opted out of WhatsApp still
   gets the email.
4. The same alert (same key) is sent once; a rule that repeats ("every 30 minutes while down")
   puts the time in the key, so it is simply raised again.

Nothing in an alert is personal data: counts, disk names, codes and links. Never an agreement note,
a comment or a client's name. A recorded-decisions burst names the person who recorded them
(a studio member) and links to the audit log.

### The fallback email: `ALERT_FALLBACK_EMAIL`

The notifier cannot send an alert about itself, or about the database it reads from. So the watchdog
also has a **direct** path: it emails the addresses in `ALERT_FALLBACK_EMAIL` (comma separated) through
SES, from `SES_FROM`, when

- the database does not answer the watchdog twice in a row (it also emails that the site is down);
- the database refuses an alert; or
- the notifier has not sent an Admin alert after 3 minutes (it is stopped or stuck).

`xp-notifier alert` does the same when it cannot reach the database; run it inside the notifier
container (`xp exec notifier xp-notifier alert --kind ops_test --title "..." --detail "..."`), which
gets `ALERT_FALLBACK_EMAIL` from `deploy/.env` like the watchdog does. The fallback email carries the
same title and details and says it was sent directly. Each alert is emailed once per six hours.

**Choose addresses that do not depend on this server**: a personal inbox of the owner and one
other person, not a mailbox that only works while the server is up.

This is the only alert setting the watchdog adds. The others belong to the notifier
(`NOTIFY_EMAIL`, `NOTIFY_WHATSAPP`, `SES_NOTIFY_*`, `WHATSAPP_*`): until they are switched on
(the owner's smoke test), Admins get alerts **in the portal only**, and `ALERT_FALLBACK_EMAIL` is
the one email path that works. Set it before launch.

## What the watchdog checks

| Alert | When | Repeats |
|---|---|---|
| **The site is down** (`site_down`) | two checks a minute apart both failed: the API (`/api/health/ready`) or the web app (`/sign-in`) | every 30 minutes while down; a second outage after a recovery is always a new alert, even inside the same 30 minutes |
| **The site is back** (`site_recovered`) | the first good check after one | once |
| **Disk space is low** (`disk_low`) | the Docker disk or a worker scratch pool has less than 20 % free, that is more than 80 % used (or less than 10 GiB free on a disk of 40 GiB or more) | daily |
| **Disk almost full** (`disk_full`) | less than 5 % free | hourly |
| **Disk space is back to normal** | a disk that was low is above the line again (sent as a "site is back" kind of notice) | once |
| **The nightly dump / base backup / restore drill failed** (`backup_failed`) | the newest run of that kind reported a failure | daily |
| **No good backup in 26 hours** (`backup_missing`) | no good dump or no good base backup for 26 hours (or none at all 26 hours after the watchdog first ran) | daily |
| **WAL archiving is failing** (`archiver_failing`) | the last archive attempt failed, or nothing was archived for 30 minutes | hourly |
| **Background jobs failed for good** (`jobs_dead`) | media jobs went to the dead letter in the last 24 hours | daily |
| **Sales background jobs failed for good** (`jobs_dead`) | sales jobs (reminders, the morning hand-out, call sync, mailbox checks, imports) failed four times in the last 24 hours | daily |
| **Background work is stuck** (`queue_stuck`) | the oldest due sales job has waited more than 30 minutes, or the oldest due media job more than 2 hours (the runner is stopped, crash-looping or overloaded) | hourly, one per queue |
| **Notifications are not going out** (`queue_stuck`) | the oldest notification not yet prepared, or the oldest due email or WhatsApp message not yet sent, has waited more than 30 minutes (Admin alerts and email paused by an Admin are left out: they have their own alerts) | hourly, one per queue |
| **The site's certificate is about to expire** (`tls_expiring`) | less than 14 days left | daily |
| **Many client decisions recorded quickly** (`many_decisions_recorded`) | 10 or more recordings by one person within 15 minutes | once per person per hour |
| **Many wrong sign-in codes for one person** (`many_sign_in_failures`) | one person's email or phone reached 30 wrong codes today across browsers (new browsers stopped), or 10 code requests within an hour (new browsers get no code) | once per person per day |
| **Alerts are not being sent** (`notifier_stalled`) | an Admin alert waits more than 3 minutes for the notifier | fallback email only |

The last two rows of checks (backups and WAL archive) are on when `WATCHDOG_EXPECT_BACKUPS=on`,
the default in the production compose file.

### What to do

- **Site down:** `docker compose ps`, then the logs of `api`, `web`, `caddy`. If the database is
  down too, see `deploy/backup/README.md` (restore). `deploy/rollback.sh <tag>` goes back to the
  previous release.
- **Disk:** `docker system df`; old images are removed by `release.sh` itself (it keeps the running release and the last
  different one; never run `docker image prune -a`, which would remove other images and the
  rollback image too); check the scratch volumes (`worker-*`) for stuck jobs; the render scratch. A full disk
  also stops Postgres. The watchdog measures the path in `WATCHDOG_DISK_PATH` (default `/`, the
  disk Docker's data is on); the compose file passes it through.
  **To test the disk alert** without filling the real disk: set `WATCHDOG_DISK_PATH` to a small
  separate mount (for example a 1 GB tmpfs mounted into the watchdog), fill it past 85 % with
  `dd`, wait two minutes for "Disk space is low", delete the file and wait for "Disk space is back
  to normal". Do not fill the Docker disk itself: a full disk stops Postgres.
- **Backups:** read the newest run on the System page; run `deploy/backup/backup.sh` by hand and
  read its output; check the backup bucket and key (`scripts/b2-bucket.ps1 -Check`).
- **WAL archiving:** `docker compose logs postgres | grep -i archive`; usually the bucket key or a
  full bucket. Until it is fixed, point-in-time recovery stops at the last archived segment.
  **It also fills the disk.** Postgres deletes no WAL segment it has not archived, so while the
  archiver fails, `pg_wal` grows by every change (16 MB a segment; a busy day or a big import is
  gigabytes), whatever `max_wal_size` says, until the disk is full and Postgres stops (the site
  with it). Watch it: `xp exec -T postgres sh -c 'du -sh "$PGDATA/pg_wal"'` and the "Disk space
  is low" alert. **Fix the archiving first**
  (the key, the bucket, then `select pg_switch_wal()` and watch `archived_count` rise in
  `select * from pg_stat_archiver`): the segments then go out and are removed at the next
  checkpoint. **Never delete files in `pg_wal` by hand, and never set `archive_mode = off` to
  get space**: the first corrupts the database, the second breaks point-in-time recovery from that
  moment. To win time while it is being fixed, free space elsewhere on the same disk: old local
  dumps (`deploy/backup/local/xperienz-*.dump` beyond the newest one), the old data directory a
  point-in-time restore left aside (printed by `restore.sh`), the worker scratch of jobs that are
  stuck, and unused Docker build cache (`docker builder prune`); not `docker image prune -a`
  (it removes the rollback image). After it is fixed, take a base backup (`basebackup.sh`).
- **Dead jobs:** Admin > Jobs: read the error, fix the file or replay the job. Dead **sales**
  jobs are not on that page yet; read them on the server:

  ```bash
  xp exec -T postgres psql -U postgres -d xperienz -c \
    "select kind, attempts, updated_at, left(last_error, 200) from app.sales_jobs where status = 'dead' order by updated_at desc limit 20"
  ```

  A dead job is not run again; the next recurring one (the next mailbox check, the next morning's
  hand-out) runs as usual. Fix the cause (a provider key, a setting), and tell the reps if
  reminders or the hand-out were missed.
- **Stuck queues:** the alert names the queue. Sales jobs run inside `api`, media jobs in
  `worker-video`, `worker-general` and `render`, notifications in `notifier`. `xp ps` (is it
  running and healthy?), then `xp logs --since 1h <service>`. A stopped or unhealthy service:
  `xp up -d --no-deps <service>` (never a plain `xp up -d <service>`: it runs `migrate` first,
  which an older release refuses after a rollback; `deploy.md` section 5, "After a rollback").
  While a release or rollback is half-way (`deploy/.env` still names the release you left), run
  no `xp up` at all: finish or repeat the release or rollback instead. A service that runs but does not keep up (a large import, many uploads at
  once) clears by itself; the alert repeats hourly while it lasts.
- **Certificate:** Caddy renews it itself; it fails when port 80 does not reach it or the DNS
  changed. `docker compose logs caddy`.
- **Recording burst or sign-in failures:** the alert's link opens the audit log or the person's page.
  See `correcting-recorded-decisions.md` and the runbook section "Clear sign-in lock" in `deploy.md`.

## The System page

**Admin > System** (Admins with `settings.manage`) shows what the watchdog saw on its last round:

- whether the watchdog itself is alive (it checks in every minute; a red line says it has not);
- one line per check, "OK since" or "Problem since";
- the disks (free space and share), the backups (nightly dump, base backup, restore drill), the WAL archive;
- the latest alerts, and **Send a test alert** (3 per hour per person), which sends a harmless alert
  to every Admin by email and WhatsApp: run it after every change to the alert settings.

## Outside check: an uptime monitor (optional, recommended)

The watchdog runs on the same machine as the site. If the machine, its network or Docker dies, the
watchdog dies with it, and only an outside check can notice. Two free options; use both:

1. **Heartbeat (dead-man's switch).** Create a check in healthchecks.io (or Better Stack heartbeat,
   UptimeRobot heartbeat) with a period of 5 minutes and a grace of 10, add the Admins' email or phone,
   and put its ping URL in `deploy/.env`:
   `WATCHDOG_HEARTBEAT_URL=https://hc-ping.com/<uuid>`. The watchdog pings it every 5 minutes while
   it can reach the database; when the pings stop, the service alerts you. `BACKUP_ALERT_URL` is a
   separate check for the nightly dump, and `BASEBACKUP_ALERT_URL` another for the nightly base
   backup (never share one URL between the two jobs: a good run of one would hide the other
   failing).
2. **HTTP monitor.** An uptime monitor (UptimeRobot, Better Stack, Pingdom) that requests
   `https://<APP_HOST>/api/health/ready` every minute and expects `200`, alerting by email and phone
   to the owner. It also catches DNS, certificate and routing faults seen from outside.

Neither needs anything installed on the server. They are the owner's accounts: put the
login in the team password manager.

## Setting it up (once)

1. `WATCHDOG_DB_PASSWORD` in `deploy/.env` (`openssl rand -hex 32`). On a **new** cluster the role
   `xp_ops` is created from it. On an **existing** cluster run `deploy/roles/add-ops-role.sql` as the
   Postgres superuser **before** the release that carries migration 0031 (it stops when the role is missing):
   `docker compose exec -T postgres sh -c 'psql -U postgres -d postgres -v ON_ERROR_STOP=1 -v ops_pw="$WATCHDOG_DB_PASSWORD" -f -' < deploy/roles/add-ops-role.sql`
2. `ALERT_FALLBACK_EMAIL`, optionally `WATCHDOG_HEARTBEAT_URL`.
3. Submit the WhatsApp template `xp_admin_alert` with Plan 7's others (category Utility) and list it in
   `WHATSAPP_APPROVED_TEMPLATES`.
4. Release as usual; the watchdog starts with the stack. Open **Admin > System** and press
   **Send a test alert**.

## The watchdog's database role

`xp_ops` has **no table privileges**. It can execute these functions and nothing else: the ones in
migration 0031 (`ops_check_report`, `ops_disk_report`, `ops_disk_latest`, `ops_dead_jobs`,
`ops_archiver`, `ops_stuck_alerts`, `ops_sign_in_alerts_since`, `ops_check_since`), the backup status
(`ops_backup_status`), the burst query (`ops_record_bursts`) and the alert entry point
(`notify_raise_alert`). It cannot read people, projects, comments or the audit log, and it cannot
write a backup outcome (the backup scripts do that, as the superuser).
