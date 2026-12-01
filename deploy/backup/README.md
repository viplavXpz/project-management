# Operations runbooks

All commands run on the server from the repository checkout (e.g. `/opt/xperienz`), with the
stack defined in `deploy/docker-compose.yml` and its settings in `deploy/.env`.

```sh
alias xp='docker compose -f deploy/docker-compose.yml --env-file deploy/.env'
```

## 1. Backups

What is backed up: the whole `xperienz` database (schema, data, grants and row-level security
policies) as one `pg_dump -Fc` file per night. Not in the dump: the Postgres roles (`xp_app`,
`xp_migrator`, `xp_worker`, created once by `deploy/initdb-prod/01-roles.sh` or
`deploy/roles/add-worker-role.sql`), `deploy/.env` (keep a copy in the team password manager)
and the **media objects** in the storage bucket (section 7).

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
--safety`: it deletes no other local dump), checks the chosen dump once more, stops `api`, `web`
and both media workers (a stop releases the workers' leases), recreates the `xperienz` database
from the dump (`drop database ... with (force)`, so a forgotten `psql` session cannot block it)
and starts them all again (the `migrate` step re-runs and applies any migrations newer than the
dump). If anything fails after they were stopped, they are started again anyway and the script
says where the safety dump is (the newest file in `deploy/backup/local/`): restore that one to
get back to where you were. Everyone stays signed in only if their session existed at the time
of the dump. Media objects are not restored: see "Restore and media" in section 7.

**Erasures survive a restore (Plan 8 H5).** Before dropping the database, `restore.sh` copies
the privacy ledger (`app.privacy_requests`: ids, kinds, instants and reasons, no personal data)
to `deploy/backup/local/privacy-ledger-*.copy`; after `pg_restore` it puts those rows back and
runs `select app.privacy_reapply()`, which erases again everyone erased after the dump and
removes again every agreement note redacted after it (idempotent). The script prints how many it
re-applied. Backups themselves keep the old details until they age out (30 days); that is what
the erasure dialog tells the Admin. See `docs/operations/personal-data.md`.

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
| `WORKER_DB_PASSWORD` (xp_worker) | put the new value in `deploy/.env`, `xp up -d postgres` (the container reads it), then `xp exec -T postgres sh -c 'psql -U postgres -d postgres -v ON_ERROR_STOP=1 -v worker_pw="$WORKER_DB_PASSWORD" -f -' < deploy/roles/add-worker-role.sql` (it sets the password of an existing role), `xp up -d worker-video worker-general` |
| `RENDER_SECRET` (the 3D render service, Plan 4) | Required from the Plan 4 release on (`docker compose` stops without it). Put a new value in `deploy/.env`, then `xp up -d render worker-general` (both read it; renders in flight in between are retried) |
| `STORAGE_ACCESS_KEY_ID` / `STORAGE_SECRET_ACCESS_KEY` (media bucket) | create a second B2 application key for the media bucket (same capabilities: read, write, delete, list, multipart), update `deploy/.env`, `xp up -d api worker-video worker-general`, check an upload and a playback, then delete the old key in B2. Signed URLs already handed out stop working when the old key is deleted (they last at most an hour) |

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

## 6. Plan 3 upgrade (media: uploads, workers, storage)

The first release with media adds the storage bucket, two worker containers and a database
role. On a server that ran an earlier release, do these steps **in this order**; the plain
`xp up -d --build` of section 3 fails otherwise (compose stops on the missing `STORAGE_*` and
`WORKER_DB_PASSWORD` values, and migration 0016 stops when the role `xp_worker` is missing:
the role is created by `01-roles.sh` only when the data directory is first initialised).

1. **Backup** first, while the checkout is still on the previous release:
   `deploy/backup/backup.sh --local-only`. (The script runs `docker compose` with the checked-out
   `deploy/docker-compose.yml`; once that is the Plan 3 file, compose refuses to run until
   step 4 is done, so a checkout that is already pulled does step 4 first, then the backup.)
   Keep the running images for a rollback, since the build below replaces their tags:
   `docker tag xperienz-api:latest xperienz-api:pre-plan3` and the same for `xperienz-web`.
2. **Get the release** without building or starting it yet: `git pull --ff-only`. The next
   steps need its files (`deploy/roles/add-worker-role.sql`, the `b2-cors` example, and the
   compose file that hands `WORKER_DB_PASSWORD` to the postgres container).
3. **Bucket** (Backblaze B2, production): a private bucket for media (not the backup bucket),
   an application key restricted to it, and its CORS rules for the app origin (`cargo run`
   needs the Rust toolchain; without it on the server, run it on a workstation checkout):
   ```sh
   cargo run -q -p storage --example b2-cors -- https://<APP_HOST> > /tmp/cors.json
   b2 bucket update --cors-rules "$(cat /tmp/cors.json)" <media bucket> allPrivate
   ```
   (or paste the same JSON in the B2 web UI, Bucket Settings, CORS Rules, custom rules).
   Then decide the bucket's file-retention setting (section 7, **decide**).
4. **deploy/.env**: add `STORAGE_ENDPOINT`, `STORAGE_PUBLIC_ENDPOINT`, `STORAGE_REGION`,
   `STORAGE_BUCKET`, `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY` (see
   `deploy/.env.example`) and `WORKER_DB_PASSWORD` (`openssl rand -hex 32`). Optional:
   `XP_SCRATCH_HOST_PATH` (a separate disk for scratch, owned by uid 10001),
   `WORKER_*_MEM`/`WORKER_*_CPUS`, `SCRATCH_MAX_BYTES`/`SCRATCH_MIN_FREE_BYTES`.
   Check without printing any value: `xp config -q && echo ok`.
5. **The role** on the existing cluster, before `migrate` runs (the postgres container reads
   `WORKER_DB_PASSWORD` from `deploy/.env` when it is recreated, so the password never appears
   on a command line; `xp up -d postgres` recreates only the database container, and the
   running API reconnects on its own):
   ```sh
   xp up -d postgres
   xp exec -T postgres sh -c 'psql -U postgres -d postgres -v ON_ERROR_STOP=1 \
       -v worker_pw="$WORKER_DB_PASSWORD" -f -' < deploy/roles/add-worker-role.sql
   ```
   It creates `xp_worker` (or sets its password when it exists) and lets `xp_migrator` grant to
   it. It refuses to run without a password: there is no silent fallback to the dev password.
   It prints `CREATE ROLE` (or `ALTER ROLE`) and `GRANT ROLE`.
6. **Migrations order:** on a database that already ran 0018 (the review-fixes release), the
   media migrations 0016 and 0017 are applied after it; that is expected and safe (they do
   not depend on 0018). Then 0019 and 0020 follow.
7. **Build and start**: `xp build && xp up -d`. Then `xp ps`: `migrate`
   exited 0, `api`, `web`, `worker-video` and `worker-general` are `healthy` (the workers'
   health check needs the database and a claim loop that makes progress; `caddy` has no
   health check and shows `Up`). `xp logs migrate` prints only
   `migrations are up to date`, also when it applied some; the applied list is in
   `xp exec postgres psql -U postgres -d xperienz -c "select version, installed_on from
   _sqlx_migrations order by installed_on desc limit 6"`. Within a minute the general worker
   runs its first maintenance jobs (`expire_uploads`, `gc_objects` succeed in `app.jobs`).
8. **Check**: `curl -fsS https://<APP_HOST>/api/health/ready` answers
   `{"status":"ok","db":"ok","storage":"ok"}` (`storage` unavailable: endpoint, key or bucket
   wrong, the cause is in `xp logs api`). Then upload a short video and a still on a test
   project; within a minute both show as ready with a preview
   (`xp logs --since 5m worker-video worker-general` shows the jobs).

**A local stack on the dev Garage instead of B2** (demos, rehearsing this upgrade on a
workstation): `deploy/docker-compose.local.yml` explains the three settings it needs (the
endpoint pair `http://host.docker.internal:3900` for containers and `http://localhost:3900`
for browsers, the CSP's http allowance, and Garage's CORS for `https://<APP_HOST>`, set with
`STORAGE_CORS_ORIGINS=https://<APP_HOST>` when running `deploy/garage/init.sh` or
`scripts/dev-storage.ps1`). `APP_HOST` must then be `localhost` or a `*.localhost` name: the API
refuses a plain-http storage endpoint for any other https origin. The dev key's values are in
the repo's `.env.example`. Differences from the steps above:
- Every `xp` command that starts or builds services adds the override:
  `alias xpl='docker compose -f deploy/docker-compose.yml -f deploy/docker-compose.local.yml --env-file deploy/.env'`,
  then `xpl build && xpl up -d` in step 7 (a plain `xp up -d` later drops the override and the
  web app's CSP then blocks the http storage origin). `backup.sh` and step 5 work with plain `xp`.
- Step 3 is the Garage CORS instead of B2. When Garage is already running and initialised
  (for example started from another checkout), only the CORS step is needed, and it does not
  touch the container: `STORAGE_CORS_ORIGINS=https://<APP_HOST> cargo run -q -p storage
  --example dev_bucket` (it keeps the dev and browser-test origins and prints
  `CORS for ..., https://<APP_HOST> and lifecycle set`).
- Step 4 uses `STORAGE_ENDPOINT=http://host.docker.internal:3900`,
  `STORAGE_PUBLIC_ENDPOINT=http://localhost:3900`, `STORAGE_REGION=garage`,
  `STORAGE_BUCKET=xperienz-dev`. `CSP_ALLOW_HTTP_STORAGE` is set by the override, not in `.env`.
- Rolling back to the previous release (here or on a server): `xp stop worker-video
  worker-general`, `git checkout <previous release>`, `docker tag xperienz-api:pre-plan3
  xperienz-api:latest` (and `xperienz-web`), then `xp up -d --no-build --remove-orphans`. The
  extra role and `.env` keys are harmless to it; the media migrations stay applied (they add
  tables, policies and grants), or restore the step 1 dump (section 2) for an exact return.

## 7. Media storage and backups

Media (originals, renditions, final masters, briefs) lives only in the storage bucket; the
nightly database dump does not contain it, and nothing copies the bucket elsewhere.

**Decided 30 Nov 2026 (owner): hidden files are kept 30 days.** The media bucket has one
lifecycle rule for every file, set with `scripts/b2-bucket.ps1 -Apply -Origin https://<APP_HOST>`
(B2's S3 API cannot set B2 lifecycle rules, so the script uses B2's native API):
`fileNamePrefix ""`, `daysFromHidingToDeleting 30` (a deleted or replaced file stays as a
hidden version for 30 days, then B2 removes it), `daysFromUploadingToHiding null` (nothing is
hidden by age), `daysFromStartingToCancelingUnfinishedLargeFiles 8` (abandoned multipart
uploads are cancelled; the app expires its own after 7 days). The same call sets the only CORS
rule, `xperienz-app`, for `https://<APP_HOST>` (GET, HEAD, PUT). `-Show` prints both; a key
without `writeBuckets` makes the script print the JSON to paste in the B2 web UI (Buckets >
the bucket > Lifecycle Settings > "Use custom lifecycle rules", and CORS Rules > "Use custom
rules"). The app deletes the objects of deleted files only 30 days after the deletion, so the
two windows add up: a file is recoverable for about 60 days after a user deletes it.

**Un-hiding a file** (a mistaken deletion within 30 days of the object's deletion): in the B2
web UI, Browse Files > the media bucket > tick "Show hidden files" > open the file's key
(`s/{studio}/p/{project}/f/{file}/original`) > select the hidden file and use "Unhide"; or `b2 file unhide b2://<media bucket>/<key>`. The database row must exist
too (restore it with the dump if needed, section 2).

**Cost note:** hidden versions are billed as normal storage for their 30 days, so a month of
deleted and replaced files (including superseded renditions) is stored twice at most. At B2's
storage price this is small next to the live media; check the bucket's "current size" in the
B2 web UI after the first month.

Not chosen: **B2 Object Lock** for final masters (governance mode). Object keys carry no
`finals/` prefix (D4), so a lock limited to masters needs a code change, and Object Lock must
be enabled when the bucket is created. Revisit if masters ever need protection from a stolen
key.

The local stack (`deploy/.env`) runs on this bucket since 30 Nov 2026 (Plan 3B Task 13,
`scripts/use-b2-storage.ps1`; the Garage `STORAGE_*` lines are kept in
`deploy/.env.garage-backup`, put back with `-Restore`). B2 started empty: Garage media was not
copied.

**Restore and media.** Restoring an older dump does not change the bucket, so:
- Files uploaded after the dump have objects but no rows: nothing references them and nothing
  collects them (they cost storage only). Remove them with B2's lifecycle or leave them.
- Files whose objects the app deleted after the dump (soft-deleted more than 30 days before,
  or superseded renditions of unshared files after 2 hours) have rows but no objects: their
  previews fail. With hidden versions kept (above), un-hide those versions in B2 (the B2 UI
  "Show hidden files", or `b2 file unhide`); otherwise re-upload or re-process the file (a
  re-process rebuilds renditions from the original, which must still exist).
- Jobs in the dump that were running at dump time are reaped and re-run after the restore.

