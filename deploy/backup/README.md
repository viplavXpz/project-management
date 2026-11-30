# Operations runbooks

All commands run on the server from the repository checkout (e.g. `/opt/xperienz`), with the
stack defined in `deploy/docker-compose.yml` and its settings in `deploy/.env`.

```sh
alias xp='docker compose -f deploy/docker-compose.yml --env-file deploy/.env'
```

## 1. Backups

What is backed up: the whole `xperienz` database (schema, data, grants and row-level security
policies) as one `pg_dump -Fc` file per night. Not in the dump: the Postgres roles (`xp_app`,
`xp_migrator`, created once by `deploy/initdb-prod/01-roles.sh`) and `deploy/.env`; keep a copy of
`deploy/.env` in the team password manager.

### One-time setup

1. Create a **private** bucket at Backblaze B2 (any S3-compatible store works), with
   *server-side encryption (SSE-B2)* on and *object lock* off.
2. Lifecycle rule: "Keep only the last version of the file" (B2 keeps hidden versions after a
   delete; this makes the retention below actually free the space).
3. Create an application key restricted to that one bucket (read and write).
4. Fill in `deploy/.env`:
   ```sh
   BACKUP_S3_ENDPOINT=https://s3.<region>.backblazeb2.com   # shown on the bucket page
   BACKUP_S3_BUCKET=<bucket name>
   BACKUP_S3_ACCESS_KEY_ID=<keyID>
   BACKUP_S3_SECRET_ACCESS_KEY=<applicationKey>
   # optional: BACKUP_S3_PREFIX=xperienz   BACKUP_RETENTION_DAYS=30
   # recommended: a dead-man's-switch check (e.g. a free healthchecks.io check, period 1 day,
   # grace 2 hours) that emails you when no successful backup arrived:
   BACKUP_ALERT_URL=https://hc-ping.com/<uuid>
   ```
   The script pings `BACKUP_ALERT_URL` after every good backup and `BACKUP_ALERT_URL/fail` after
   a failed one, so both a failing backup and one that never ran (cron broken, server down) are
   noticed. Without it, nobody hears about a failure.
5. Run it once by hand and check the file appears in the bucket (and the check turns green):
   `deploy/backup/backup.sh`
6. Schedule it (host crontab, `crontab -e` as the deploy user, who must be in the `docker` group).
   The log goes to a file the deploy user owns (`/var/log` is usually not writable for them,
   and then cron would not run the script at all); `MAILTO` also mails any output cron sees:
   ```cron
   MAILTO=ops@your-domain.com
   15 2 * * * /opt/xperienz/deploy/backup/backup.sh >> /opt/xperienz/deploy/backup/local/backup.log 2>&1
   ```
   Check `deploy/backup/local/backup.log` after the first night. Exit code 2 means the bucket
   settings are missing (the dump was still kept locally, and the alert check gets `/fail`).

The script dumps inside the running `postgres` container, verifies the dump with
`pg_restore --list`, keeps the three newest dumps in `deploy/backup/local/` (git-ignored), uploads
the new one with a throwaway `rclone` container and deletes uploads older than the retention.

### Restore drill (do it once now, then every quarter)

On a spare machine or a second checkout with its own compose project name, restore last night's
dump and sign in. A backup that has never been restored is not a backup.

## 2. Restore

```sh
deploy/backup/restore.sh --list-bucket                          # what is there
deploy/backup/restore.sh --from-bucket xperienz-20261201T021500Z.dump
# or a local file:
deploy/backup/restore.sh deploy/backup/local/xperienz-20261201T021500Z.dump
```

It asks you to type `RESTORE`, takes a safety dump of the current database (`backup.sh
--safety`: it deletes no other local dump), checks the chosen dump once more, stops `api` and
`web`, recreates the `xperienz` database from the dump and starts them again (the `migrate`
step re-runs and applies any migrations newer than the dump). If anything fails after `api` and
`web` were stopped, they are started again anyway and the script says where the safety dump is
(the newest file in `deploy/backup/local/`): restore that one to get back to where you were. Everyone stays signed in only if
their session existed at the time of the dump.

If the server itself is gone: provision a new one, check out the same release, restore
`deploy/.env` from the password manager, `xp up -d postgres` (first start creates the roles from
the same passwords), then run the restore as above and `xp up -d`.

## 3. Updating to a new release

1. Read the release notes for migrations that need care (section 5).
2. Pre-migration dump, so a bad migration can be undone:
   `deploy/backup/backup.sh --local-only`
3. Get the release and build (until CI publishes images, see `.github/workflows/ci.yml`):
   `git pull --ff-only && xp build`
4. Apply: `xp up -d`. `migrate` runs first; `api` starts only if it succeeded; `web` starts once
   the API is healthy. The old API finishes the requests it is serving (SIGTERM, up to 50 s:
   `REQUEST_TIMEOUT_SECS` + `SHUTDOWN_GRACE_SECS` must stay at or below 45, which the API
   checks at start; raise `stop_grace_period` of `api` in `deploy/docker-compose.yml` first if
   you ever need longer).
5. Check: `xp ps` (everything `healthy`), `xp logs --since 5m api`, sign in once.
6. If `migrate` failed, `xp up` stops with an error and the API is not replaced; `xp logs migrate`
   shows why. Each migration file runs in its own transaction, so a failed one leaves nothing
   half-applied. If a migration succeeded but the new release misbehaves, restore the
   pre-migration dump from step 2 (section 2) and redeploy the previous release
   (`git checkout <previous tag> && xp build && xp up -d`).

## 4. Rotating passwords and secrets

Generate every value with `openssl rand -hex 32`.

| Secret | How |
|---|---|
| `APP_DB_PASSWORD` (xp_app) | `xp exec postgres psql -U postgres -c "alter role xp_app password '<new>'"`, put the new value in `deploy/.env`, `xp up -d api` |
| `MIGRATOR_DB_PASSWORD` (xp_migrator) | `xp exec postgres psql -U postgres -c "alter role xp_migrator password '<new>'"`, update `deploy/.env` (only `migrate`/`bootstrap` use it) |
| `POSTGRES_PASSWORD` | `xp exec postgres psql -U postgres -c "alter role postgres password '<new>'"`, update `deploy/.env` |
| `OTP_HMAC_SECRET` | update `deploy/.env`, `xp up -d api`. Codes in flight and Google sign-ins in progress fail once; sessions are unaffected |
| `GOOGLE_CLIENT_SECRET` | create a new secret in Google Cloud console, update `deploy/.env`, `xp up -d api`, then delete the old secret there |
| `WHATSAPP_TOKEN`, SES keys | issue a new one at Meta / AWS IAM, update `deploy/.env`, `xp up -d api`, revoke the old one |
| `BACKUP_S3_*` key | create a new B2 application key, update `deploy/.env`, run `backup.sh` once, delete the old key |

The `POSTGRES_PASSWORD`, `APP_DB_PASSWORD` and `MIGRATOR_DB_PASSWORD` values in `deploy/.env` are
read by Postgres only on the very first start (when the data directory is created); afterwards
only the `alter role` above changes a password.

## 5. Schema changes: expand, then contract

The API and the database change in separate releases, so that every release works with both
the schema before it and after it (a restore, or a rollback to the previous image, stays safe).

1. **Expand** (release N): add the new column/table, nullable or with a default; write both
   the old and the new shape; backfill in the migration or in batches. Never rename or drop.
2. **Switch** (release N+1): read the new shape only.
3. **Contract** (release N+2, after a backup): drop the old column/table.

Never edit an applied migration (the `migrate` step refuses a changed checksum); add a new one.
A long-running migration (index on a big table) uses `create index concurrently` in its own
migration file with `-- no-transaction` at the top.
