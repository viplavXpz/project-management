# Operations runbooks

All commands run on the server from the repository checkout (e.g. `/opt/xperienz`), with the
stack defined in `deploy/docker-compose.yml` and its settings in `deploy/.env`.

```sh
# once, as the deploy user: every new shell then has it
echo "alias xp='docker compose -f /opt/xperienz/deploy/docker-compose.yml --env-file /opt/xperienz/deploy/.env'" >> ~/.bashrc
. ~/.bashrc
```

`deploy/.env` also records which release runs (`XP_IMAGE_TAG`, written by `release.sh` and
`rollback.sh`), so `xp up -d`, `restore.sh` and `drill.sh` always start that release, never
`:latest`. Do not `export XP_IMAGE_TAG` in your shell: it would override the file.

Setting up the server and releasing: `docs/operations/deploy.md`. This file is about backups,
restores, drills and the other runbooks. Record the first drill's timings in
`docs/operations/launch-checklist.md` (section 5).

## 1. Backups

Two independent copies of the `xperienz` database (schema, data, grants and row-level security
policies), both in a **private backup bucket** (not the media bucket):

| Copy | What | How often | Kept |
|---|---|---|---|
| **WAL-G** (primary, Plan 8 H8) | continuous WAL archive plus a nightly base backup, encrypted by WAL-G (`WALG_LIBSODIUM_KEY`) | every finished WAL segment and at least every 5 minutes; base backup 02:15 IST | 35 days, then hidden; hidden versions 30 more days (bucket lifecycle). A restore to **any moment of roughly the last 34 days** |
| **pg_dump** (independent logical copy) | `pg_dump -Fc` file, not encrypted by us (B2 encrypts at rest, SSE-B2) | nightly (02:45 IST) | the same lifecycle: 35 days, then hidden for 30 |

**Nothing on the server ever deletes a backup** (fix round S-2). The server's bucket key can
list, read and write, not delete: a stolen server (or a mistaken command) can at worst *hide*
objects, which B2 keeps as hidden versions for 30 days, recoverable. Pruning is done only by the
bucket's lifecycle rule (every file hidden 35 days after upload, a hidden version deleted 30 days
after hiding). What "the last 34 days" means for WAL-G: a point in time is restorable while the
newest base backup before it and all WAL after that base backup are still visible; with nightly
base backups and a 35-day hide, that is any moment from about 34 days ago until the last 5
minutes. WAL-G's own `delete retain` is NOT used (it needs delete permission). Hidden versions
are not usable by WAL-G; they are the safety net against a malicious or mistaken hide, restored
by un-hiding (section 7) before restoring.

If the database image, WAL-G or its key ever fails, the dump still restores; if a dump is
corrupt, the WAL-G archive still restores. Not in either: `deploy/.env` (keep a copy in the team
password manager) and the **media objects** in the storage bucket (section 7). The Postgres roles
(`xp_app`, `xp_migrator`, `xp_worker`) are part of the WAL-G backup (it is the whole cluster); a
dump does not carry them (they come from `deploy/initdb-prod/01-roles.sh` or
`deploy/roles/add-worker-role.sql`).

### One-time setup

1. **(owner)** Create a **private** bucket at Backblaze B2 (any S3-compatible store works)
   **for backups only**, with *server-side encryption (SSE-B2)* on and *object lock* off.
2. **(owner)** Lifecycle rule: one rule for every file, hide 35 days after upload, delete hidden
   versions 30 days after hiding, cancel unfinished large files after 8 days. Set it from a
   workstation with the owner's master key (or any key with `writeBuckets`) in a separate file,
   never the server's file:
   ```sh
   # owner-key.env holds BACKUP_S3_BUCKET, BACKUP_S3_ACCESS_KEY_ID, BACKUP_S3_SECRET_ACCESS_KEY of the OWNER key
   pwsh scripts/b2-bucket.ps1 -Apply -Kind backup -EnvFile owner-key.env
   ```
   or paste the JSON that `-Apply -Kind backup -WhatIf` prints into the B2 web UI (Buckets > the
   bucket > Lifecycle Settings > "Use custom lifecycle rules"). Delete `owner-key.env` afterwards.
3. **(owner)** Create the **server's** application key **without delete permission**. The B2
   web UI's "Read and Write" keys include `deleteFiles`, so use the B2 command-line tool on a
   workstation (`pip install b2`, then `b2 account authorize` with the master key):
   ```sh
   b2 key create --bucket <backup bucket> xperienz-server-backups listBuckets,listFiles,readFiles,writeFiles
   ```
   Its keyID and applicationKey go in `deploy/.env` (step 5). Check the bucket **and** the key
   any time from a workstation with a copy of the production `deploy/.env`:
   `pwsh scripts/b2-bucket.ps1 -Check -Kind backup -Bucket <bucket>` fails if the key holds
   `deleteFiles`, `writeBuckets`, `deleteBuckets`, `writeKeys`, `deleteKeys` or
   `bypassGovernance`, or lacks list, read or write. (Verified locally: WAL-G's archiving, base
   backups, listing and restores make no delete request; only `wal-g delete` does, and it is
   not used.)
4. Generate the encryption key **once**: `openssl rand -hex 32`. This is `WALG_LIBSODIUM_KEY`.
   **Put it, and a copy of `deploy/.env`, in the team password manager now, findable by a second
   person.** WAL-G encrypts every base backup and WAL segment with it: lose it and no backup
   (other than the pg_dump files) can ever be read. Do not rotate it casually: a new key
   encrypts new backups only, the old ones need the old key until they age out (about 65 days: 35 visible, 30 hidden).
5. Fill in `deploy/.env`:
   ```sh
   BACKUP_S3_ENDPOINT=https://s3.<region>.backblazeb2.com   # shown on the bucket page
   BACKUP_S3_BUCKET=<bucket name>
   BACKUP_S3_REGION=<region, e.g. eu-central-003>
   BACKUP_S3_ACCESS_KEY_ID=<keyID>
   BACKUP_S3_SECRET_ACCESS_KEY=<applicationKey>
   WALG_LIBSODIUM_KEY=<64 hex characters from step 4>
   # optional: BACKUP_S3_PREFIX=xperienz
   # recommended: a dead-man's-switch check (e.g. a free healthchecks.io check, period 1 day,
   # grace 2 hours) that emails you when no successful backup arrived:
   BACKUP_ALERT_URL=https://hc-ping.com/<uuid>
   # and a SECOND check, of its own, for the base backup (period 1 day, grace 2 hours). One shared
   # URL for two jobs lets a good run of one hide the other one failing:
   BASEBACKUP_ALERT_URL=https://hc-ping.com/<another uuid>
   ```
   WAL archiving starts with the first start of the database container (the image is
   `deploy/postgres.Dockerfile`; WAL-G is already configured there). Everything lands under
   `wal-g/` in the bucket; the dumps under `BACKUP_S3_PREFIX/` (default `xperienz/`).
6. Take the first base backup and the first dump by hand and check both appear in the bucket:
   ```sh
   deploy/backup/basebackup.sh
   deploy/backup/basebackup.sh --list      # the base backups WAL-G holds
   deploy/backup/backup.sh
   ```
7. Schedule them (host crontab, `crontab -e` as the deploy user, who must be in the `docker`
   group). Times are the server's (UTC): 02:15 IST is 20:45 UTC, 02:45 IST is 21:15 UTC. All
   output goes to log files (the server sends no mail, so a `MAILTO` line would do nothing);
   failures reach you through the watchdog, `BACKUP_ALERT_URL` (the dump) and `BASEBACKUP_ALERT_URL` (the base backup).
   ```cron
   45 20 * * * /opt/xperienz/deploy/backup/basebackup.sh >> /opt/xperienz/deploy/backup/local/basebackup.log 2>&1
   15 21 * * * /opt/xperienz/deploy/backup/backup.sh >> /opt/xperienz/deploy/backup/local/backup.log 2>&1
   ```
   Check with `crontab -l`. **After the first night**, check both logs end with `done`
   (`tail -n 3 deploy/backup/local/*.log`) and that the database recorded both runs:
   `xp exec postgres psql -U postgres -d xperienz -c "select kind, ok, bytes, detail, at from app.ops_backup_runs order by at desc limit 5"`
   (a `dump` and a `base` row with `ok = t`). `backup.sh` exit code 2 means the bucket settings
   are missing (the dump was still kept locally).
8. **(owner)** **An offline copy**, at least monthly: download the newest dump
   (`deploy/backup/restore.sh --list-bucket`, then from a workstation with the B2 web UI or
   `b2 file download`) to a disk that is not connected to anything, and keep the last few. It is
   the copy that survives losing both the server and the B2 account. It holds personal data:
   store it encrypted (an encrypted disk or `gpg -c`) and delete copies older than 65 days (the
   window personal-data.md promises).

What the scripts do: `basebackup.sh` runs `wal-g backup-push` inside the postgres container,
prints the archiver's counters and reports to the database. `backup.sh` dumps inside the
container, verifies the dump with `pg_restore --list`, keeps the three newest in
`deploy/backup/local/` (git-ignored) and uploads it with a throwaway `rclone` container (the key
passed by environment, never on its command line). Neither deletes anything in the bucket.

**Outcomes are recorded.** Every run (and every drill) writes one row to `app.ops_backup_runs`
(`kind` dump, base or drill; ok or failed; size; a short note, never a secret). The watchdog
(Plan 8 H7) alerts the Admins when the newest run failed, when there has been no good dump or base
backup for 26 hours, or when WAL archiving is failing. `BACKUP_ALERT_URL` (dump) and `BASEBACKUP_ALERT_URL` (base backup), both optional, are pinged as
well, each by its own job (they used to share one URL; set the second one).

**Watching the archive.** `xp exec postgres psql -U postgres -c "select archived_count,
failed_count, last_archived_time, last_failed_time from pg_stat_archiver"`: `failed_count`
growing, or `last_failed_time` newer than `last_archived_time`, means WAL is piling up unarchived
(bucket unreachable, key wrong, disk filling). Fix the cause; the backlog then drains.

### Restore drill (do it before launch, then every quarter and after changing the backup setup)

`deploy/backup/drill.sh` restores the backups into a **separate compose project**
(`xperienz-drill`, its own network and volume, no published ports, archiving off) and never
touches the live database; its only write to the live stack is one `ops_backup_runs` row of kind
`drill`. It refuses to run under the live project name.

```sh
deploy/backup/drill.sh                                          # the newest base backup + all WAL
deploy/backup/drill.sh --pitr "2026-12-02 10:15:00+05:30"       # the state at that moment (day, time and zone)
deploy/backup/drill.sh --unhide-final <file-id>                 # also prove a deleted final comes back
deploy/backup/drill.sh --keep                                   # leave the restored copy running to look around
deploy/backup/drill.sh --selftest                               # the script's own tests, no Docker
```

It (1) fetches the base backup, replays the WAL to the target and waits until the restored
database has left recovery, (2) runs the current migrations on it (with the release in
`deploy/.env`, `XP_IMAGE_TAG`), (3) runs `deploy/backup/drill-checks.sql` (migration version, row counts of the
key tables, the newest audit event, `app.privacy_reapply()`), (4) restores the newest `pg_dump`
into a second database and compares the counts, (5) runs the **un-hide drill** on the media bucket
and (6) prints the timings and tears the drill stack down. **The total printed is the recovery
time of the database alone**; write it in the launch checklist, but do not quote it as the whole
outage: a from-scratch run (new server, provisioning, image pulls, DNS, restore, checks) took about six
times the drill's figure, so plan the RTO from a rehearsal of the whole procedure, not from the drill line. A restore that ends before the requested time
(for example the WAL after it was never archived) fails the drill with the reason.

The un-hide drill: it uploads `drill/sentinel-<utc>` to the media bucket, deletes it with an
ordinary S3 delete (which hides it, as the app's purge does), shows that reading fails, removes
the hide marker, shows that reading works, and removes the sentinel's versions. With
`--unhide-final <file-id>` it also takes that final's row from the restored database, finds its
original object key and checks that the bucket lists it as a hidden version that can be
un-hidden (add `--apply` to really un-hide it). To un-hide by hand: `pwsh scripts/b2-bucket.ps1
-Unhide -Key <object key>` or the B2 web UI (section 7). Needs a media bucket that keeps hidden
versions (B2 always does; a MinIO-style test bucket needs versioning on).

**Finding a file id** for `--unhide-final`: the id is in the live database even after the file
was deleted (files are soft-deleted). By project code and part of the uploaded name:
```sh
xp exec postgres psql -U postgres -d xperienz -c "select f.id, f.purpose, f.original_name, f.deleted_at
  from app.files f join app.projects p on p.id = f.project_id
  where p.code = 'LUM' and f.original_name ilike '%final%' order by f.deleted_at desc nulls last"
```
(The audit log at `/admin/audit` shows when it was deleted and by whom.)

**Erasures survive a restore: the check** (launch checklist section 5). Do it in the drill, never
on the live database: erase a test person in the portal, then run
`deploy/backup/drill.sh --pitr "<a time before the erasure, with zone>" --keep`. The drill's
checks run `app.privacy_reapply()`, but the drill's copy carries only the ledger rows it was
restored with; to prove the restore path, copy the live ledger in as `restore.sh` does:
```sh
xp exec -T postgres psql -U postgres -d xperienz -c '\copy app.privacy_requests to pstdout' > /tmp/ledger.copy
docker compose -p xperienz-drill -f deploy/backup/docker-compose.drill.yml --env-file deploy/.env \
  exec -T drill-postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 \
  -c 'create temp table l (like app.privacy_requests)' -c '\copy l from pstdin' \
  -c 'insert into app.privacy_requests select * from l on conflict (id) do nothing' \
  -c 'select app.privacy_reapply()' \
  -c "select display_name, email, phone, erased_at from app.users where id = '<test person id>'" < /tmp/ledger.copy
rm /tmp/ledger.copy
docker compose -p xperienz-drill -f deploy/backup/docker-compose.drill.yml down -v
```
The last select must show the anonymous name, no email or phone, and `erased_at` set.

## 2. Restore

Both ways ask you to type `RESTORE`, stop `api`, `web`, both media workers and the `notifier` first
(a stop releases the workers' leases; nothing can write any more; a rewound database would otherwise
make the notifier resend notices that were already delivered), then take a safety dump of the current
database (`backup.sh --safety`: it deletes no other local dump) and copy the privacy log, replace
the database, put the privacy log back and re-apply every erasure, and start the writers again on
the release in `deploy/.env` (`XP_IMAGE_TAG`; the scripts refuse to run without it, rather than
start `:latest`). The `migrate` step re-runs and applies any migrations newer than the restored
state.

While a restore runs the site is down on purpose: the watchdog (not stopped, it needs only
Postgres) sees it and, if `ALERT_FALLBACK_EMAIL` is set, **emails "site down" and "database does not
answer" directly** during the restore, and a "back" notice after it. Expect those emails; they are not
a second incident.

### To a moment in time (WAL-G; the normal way)

```sh
deploy/backup/restore.sh --list-backups                              # base backups and when they finished
deploy/backup/restore.sh --pitr "2026-12-02 10:15:00+05:30"          # the database as it was then
deploy/backup/restore.sh --pitr latest                               # everything archived
```

The time **must carry a day, a time and a time zone** (`+05:30` for IST, `Z` for UTC): a day
alone would mean midnight and a time without a zone would be read in the server's zone; both
are refused. Before anything is replaced, the live database's newest WAL is archived
(`pg_switch_wal()`, then the script waits until the archiver has shipped that segment, at most
5 minutes; if archiving is broken it stops and says so, because restoring then would lose the
newest changes). A time in the **future** is refused before anything is stopped, and a time **after** that moment is refused at once (`--pitr latest` restores
everything archived). If the database stops during recovery because the archive ends before the
time, the script says so instead of waiting. The newest base backup that finished before it is fetched into a fresh
data directory, the archived WAL is replayed up to the moment and the database is promoted. The
old data directory is **moved aside, not deleted** (the script prints where, next to the new one
in the `pgdata` volume): delete it once the restore is verified, or move it back if you changed
your mind. **It holds the old personal data** (including people erased since), so do not keep it
longer than needed:
```sh
xp run --rm --no-deps -T --user root --entrypoint sh postgres -c 'ls -d /var/lib/postgresql/18/docker.pre-pitr-*'
xp run --rm --no-deps -T --user root --entrypoint sh postgres -c 'rm -rf /var/lib/postgresql/18/docker.pre-pitr-<utc>'
``` Pick the moment just before the mistake (the audit log shows when it happened);
`--pitr` stops at the last transaction committed at or before it. With `--skip-safety` the script
does not dump the live database first (use it only when the database can no longer be dumped; the
privacy log is then not carried over, see below). Afterwards take a new base backup
(`basebackup.sh`): the restored database continues on a new timeline.

**Recovery settings never stay behind.** The one-off settings of a recovery (`restore_command`,
`recovery_target_time`, `recovery_target_action`) are removed from the running database after it is
promoted, each in its own statement (`ALTER SYSTEM` cannot share a transaction block), and the script
checks that none is left in `postgresql.auto.conf`; if one cannot be removed it stops and says so
instead of carrying on. A base backup fetched for a later restore also has any such lines stripped
first. (Before this fix a left-over target made the NEXT restore stop at the OLD time and lose the rows
written after it.)

If the live database is destroyed (disk lost) or the whole server is gone: follow "Server lost"
below, in its order.

**The empty cluster must not overwrite the old archive.** A brand-new cluster starts again at
timeline 1, segment 1, names the old archive already holds. `xp-walg` therefore runs WAL-G with
`WALG_PREVENT_WAL_OVERWRITE=true` (the default in `deploy/postgres/walg-env.sh`): `wal-push` refuses
to replace an archived segment with different content, so the old history stays intact. Until the
restore replaces the empty cluster, the archiver reports failures for those segments (the System page
and the watchdog's "archiver failing" alert say so): expected, and it clears once the restore is done and
the restored cluster, on its new timeline, archives normally. Re-sending a segment with identical
content (a retry) still succeeds. Do not set the variable to `false`.

### From a dump (the independent copy)

```sh
deploy/backup/restore.sh --list-bucket                          # what is there
deploy/backup/restore.sh --from-bucket xperienz-20261201T021500Z.dump
# or a local file:
deploy/backup/restore.sh deploy/backup/local/xperienz-20261201T021500Z.dump
```

It recreates the `xperienz` database from the dump (`drop database ... with (force)`, so a
forgotten `psql` session cannot block it). If anything fails after the writers were stopped, they
are started again anyway and the script says where the safety dump is (the newest file in
`deploy/backup/local/`): restore that one to get back to where you were. Everyone stays signed in
only if their session existed at the time of the restored state. Media objects are not restored:
see "Restore and media" in section 7.

**Erasures survive a restore (Plan 8 H5).** Before replacing the database, `restore.sh` copies
the privacy ledger (`app.privacy_requests`: ids, kinds, instants and reasons, no personal data)
to `deploy/backup/local/privacy-ledger-*.copy`; after the restore it puts those rows back and
runs `select app.privacy_reapply()`, which erases again everyone erased after the restored moment
and removes again every agreement note redacted after it (idempotent). The script prints how many
it re-applied. Backups themselves keep the old details until they age out (about 65 days: 35 visible, 30 hidden); that is what
the erasure dialog tells the Admin. See `docs/operations/personal-data.md`.

### Server lost (or its disk)

One order, from nothing to a running site on the last release (round 2 of the 23 Dec audit, 6.6).
What it needs, kept off the server: the **copy of `deploy/.env` in the team password manager**
(re-saved after every release, so it names the release that ran: `XP_IMAGE_TAG`), the WAL-G
archive and the dumps in the backup bucket, and the release's images in GHCR, kept as `:live`
(`ghcr-cleanup` with `live_tag=<sha>` after every release; the weekly clean-up never deletes it).

1. **A new server:** `docs/operations/deploy.md` section 1 (provision, Docker, the `xp` user)
   and section 2 (point the DNS name at the new address; Caddy gets a new certificate on its own
   once the name resolves).
2. **The code of the release that ran.** Read `XP_IMAGE_TAG=<sha>` in the password manager's copy
   of `deploy/.env` (if it has none, an `.env` saved before 24 Dec: GHCR > `xperienz-api` > the
   version tagged `live` names the sha). The repository is public (D10):

   ```bash
   cd /opt/xperienz && git clone https://github.com/viplavXpz/project-management.git . && git checkout <sha>
   ```

3. **`deploy/.env`** from the password manager, `chmod 600 deploy/.env`. Check it names the same
   sha: `grep -E '^XP_(IMAGE_TAG|POSTGRES_TAG|REGISTRY)=' deploy/.env`.
4. **The images:** log in to GHCR if the packages are private (`deploy.md` section 3), then
   `xp pull` (the tags in `deploy/.env`). If the `:<sha>` images were pruned, pull `:live` and
   tag it locally as the sha, for each of `xperienz-api`, `-web`, `-worker` and `-render`:

   ```bash
   docker pull ghcr.io/viplavxpz/xperienz-api:live && docker tag ghcr.io/viplavxpz/xperienz-api:live ghcr.io/viplavxpz/xperienz-api:<sha>
   ```

5. **An empty database:** `xp up -d --no-deps postgres` (its first start creates the roles from the
   passwords in `deploy/.env`). Its archiver reports failures until the restore: expected (below).
6. **The restore:** `deploy/backup/restore.sh --pitr latest --skip-safety` (the WAL-G archive), or,
   if that cannot be read, the newest dump: `restore.sh --list-bucket`, then
   `restore.sh --from-bucket <file>`. It starts the writers itself on `XP_IMAGE_TAG` (with
   `XP_MIGRATE_DB_AHEAD=1`, so a database a little ahead of that release still starts).
7. **Everything else:** `xp up -d` (Caddy, the watchdog, render). Check: `xp ps` all running or
   healthy, `curl -fsS https://<APP_HOST>/api/health/ready`, sign in.
8. **After:** record the restored release in `deploy/releases.log` (the new server's log is
   empty, so without this line the next release names no previous one, and `rollback.sh` can
   never go back to the release that runs now: "there is no previous release" or "never
   released on this server"):

   ```bash
   printf '%s tag=%s previous=none migrations=expand action=release restored=server-lost\n' "$(date -u +%FT%TZ)" "<sha>" >>deploy/releases.log
   ```

   Then a new base backup at once (`deploy/backup/basebackup.sh`), the cron lines (section 1,
   step 7), the media bucket is the same (nothing to restore: section 7), and save `deploy/.env`
   in the password manager again.

## 3. Updating to a new release, and rolling back

Releases are tagged images (`ghcr.io/viplavxpz/xperienz-{api,web,worker,render}:<tag>`, the
commit SHA CI published). On the server, as the deploy user:

```sh
deploy/release.sh <tag>              # pull, migrate, replace api, web, workers, render in order;
                                     # then only this and the previous release's images stay on disk
# Images are built in CI, never on the server (2 vCPU, 8 GB): --build is refused.
deploy/rollback.sh                   # back to the previous tag in deploy/releases.log
deploy/rollback.sh <tag>             # back to a given tag
```

`release.sh` refuses to start if `deploy/.env` does not pass `docker compose config` or holds
placeholder or short secrets (every database password, `OTP_HMAC_SECRET`, `RENDER_SECRET` and
`NOTIFY_UNSUBSCRIBE_SECRET` must be at least 32 hex characters; the WAL-G key exactly 64; the storage
and backup-bucket keys must be set and not placeholders; with `XP_REGISTRY` set, `XP_POSTGRES_TAG`
must be `main` or a sha) or a `deploy/Caddyfile` the pinned Caddy refuses (`caddy validate`),
starts postgres if it is not running (first deploy), takes a local
pre-release dump (skipped on the very first release: an empty, never-migrated database is not worth
a dump; it is never reported as a backup either, round 2 of the 23 Dec audit), pulls the images,
writes `action=release-started` to `deploy/releases.log`, runs the migrations (each waits at most
3 s for a lock and is run again, up to 3 times, when it did not get one; **if they fail,
nothing running is touched**, but some may be applied, so it writes `XP_MIGRATE_DB_AHEAD=1`: start
single services with `--no-deps`, fix the cause and run the release again), then replaces `api` and waits until it is healthy (at most 90 s),
checks `https://<APP_HOST>/api/health/ready` **through Caddy right after the api was replaced** (a
bad image then stops the release after one service, with web and the workers untouched, instead of
minutes later), then `web`, the workers, `render` (and the notifier and watchdog), checks the same
address again, recreates Caddy when its Caddyfile is not `deploy/Caddyfile` any more (a
single-file mount keeps the old file after a new checkout), writes `action=release` and sets
`XP_IMAGE_TAG=<tag>` and `XP_MIGRATE_DB_AHEAD=0` in `deploy/.env`. `rollback.sh` and `restore.sh`
set `XP_MIGRATE_DB_AHEAD=1`: the database may then hold migrations the release does not know, and
its `migrate` (which `xp up -d <service>` runs first) accepts them. A release from before 24 Dec
2026 does not know the switch: after rolling back to one, start single services with
`xp up -d --no-deps <service>` (`docs/operations/deploy.md`, section 5).

`deploy/releases.log`, one line per event:
`<utc> tag=<t> previous=<p> migrations=expand|contract action=release-started|release|rollback [from=<f>]`.
`previous` is always what ran before `<t>` was first released, so running `rollback.sh` twice
goes back twice, never forward. After a failed release, `rollback.sh` alone returns to the last
good release.
While `api` or `web` restarts, Caddy holds incoming requests for up to 30 seconds instead of
answering 502 (see `docs/operations/deploy.md`, "What zero-downtime-ish means").

Migrations follow section 5 (expand, then contract), so the previous release keeps working on the
new schema and **a rollback never needs a database restore**. The one exception: a release with
a *contract* migration (drops or renames something the previous code still reads) is deployed with
`release.sh <tag> --contract`, which marks it in `releases.log` (already on the
`release-started` line, before migrating); `rollback.sh` then refuses to go to any tag released
before it (also when that release failed after migrating) and tells you to restore the database
to just before that release (`restore.sh --pitr`, section 2) and start the previous tag. **Set
`XP_IMAGE_TAG=<the previous tag>` in `deploy/.env` first**: `restore.sh` starts the writers on the tag
in that file, and on the failed release the `migrate` step would apply the contract migration to the
restored database all over again. `rollback.sh` checks this: while `XP_IMAGE_TAG` is not the target it
says "do not run restore.sh yet" and names the value to set. It also
refuses a tag that was never released on this server. Release notes say when a release is a
contract release.

**Rolling back over the pauses and moved dates release (migration 0128, 18 Dec 2026).** Its history
rows of kind `dates_shifted`, `project_paused` and `project_resumed` are unknown to the release before
it, which answers an error instead of the client's home page and project page when it meets one.
`rollback.sh` sees that it goes back over 0128 and sets those rows aside first
(`app.rollback_history_held`, which the portal's own roles cannot read), then once more behind the older
api. If it cannot, it stops and nothing is replaced. The next `release.sh` forward puts them back as
they were, ids, times and order included, and emails nobody about them again. By hand, for example when
one of the scripts says so, or after a restore that starts the older release on a newer database:

```sh
cd /opt/xperienz
# going back: set them aside
xp exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -f - \
    < deploy/rollback/set-aside-delay-history.sql
# going forward, once the newer api runs and before its notifier: put them back
xp exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -f - \
    < deploy/rollback/put-back-delay-history.sql
```

Each prints how many rows it moved, changes everything or nothing, and may be run twice. What else is
different while the older release runs:

- **Reminders to clients start again on projects that are on hold**, and nothing says "On hold".
- Projects with rounds on each step count their rounds across the whole project.
- Emails about pauses, moved dates and late steps that were waiting (quiet hours, a paused email
  channel) keep waiting until the next release forward. Putting the rows back also clears the tries the
  older notifier counted on them, or they would be given up; run it even when no row was set aside.
- New dates the client was asked to approve together are separate requests again, each with its own
  Yes or No; internal steps and tasks do not move along with them.
- A new-project draft the AI helper made on the newer release does not open.
- In a sales import, rows held for a newer reason (moved company, a client's contact, the same name at
  the company, a bad email, a failed save) are listed but cannot be decided.
- The bell may count a notice it does not list (pauses, moved dates, late steps), and the activity log
  shows the newer actions by their raw names (`project.paused`). Neither breaks a page.

The database image has its own tag (`XP_POSTGRES_TAG`): a normal release never restarts Postgres.
Changing it (a new WAL-G or Postgres patch version) is a deliberate step in
`docs/operations/deploy.md`.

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
| `BACKUP_S3_*` key | create a new B2 application key for the backup bucket **without delete permission** (section 1, step 3), update `deploy/.env`, `xp up -d postgres` (the archiver reads it from the container environment; this restarts the database for a few seconds, so do it in a quiet hour), run `basebackup.sh` and `backup.sh` once, run `b2-bucket.ps1 -Check -Kind backup`, delete the old key |
| `WALG_LIBSODIUM_KEY` | Do not rotate it without a reason: backups made with the old key need it until they age out. If it must change: keep the old value in the password manager for 65 days (35 visible + 30 hidden), set the new one, `xp up -d postgres`, run `basebackup.sh` at once (a base backup under the new key), and run a drill (`drill.sh --pitr latest`) before deleting the old key |
| `WORKER_DB_PASSWORD` (xp_worker) | put the new value in `deploy/.env`, `xp up -d postgres` (the container reads it), then `xp exec -T postgres sh -c 'psql -U postgres -d postgres -v ON_ERROR_STOP=1 -v worker_pw="$WORKER_DB_PASSWORD" -f -' < deploy/roles/add-worker-role.sql` (it sets the password of an existing role), `xp up -d worker-video worker-general` |
| `RENDER_SECRET` (the 3D render service, Plan 4) | Required from the Plan 4 release on (`docker compose` stops without it). Put a new value in `deploy/.env`, then `xp up -d render worker-general` (both read it; renders in flight in between are retried) |
| `STORAGE_ACCESS_KEY_ID` / `STORAGE_SECRET_ACCESS_KEY` (media bucket) | create a second B2 application key for the media bucket (same capabilities: read, write, delete, list, multipart), update `deploy/.env`, `xp up -d api worker-video worker-general`, check an upload and a playback, then delete the old key in B2. Signed URLs already handed out stop working when the old key is deleted (they last at most an hour) |

The `POSTGRES_PASSWORD`, `APP_DB_PASSWORD` and `MIGRATOR_DB_PASSWORD` values in `deploy/.env` are
read by Postgres only on the very first start (when the data directory is created); afterwards
only the `alter role` above changes a password.

**A changed `deploy/.env` restarts the database on the next `xp up -d`.** The postgres container's
environment holds `POSTGRES_PASSWORD`, `WORKER_DB_PASSWORD`, `NOTIFIER_DB_PASSWORD`,
`WATCHDOG_DB_PASSWORD` and the `BACKUP_S3_*` and `WALG_*` values: compose sees the changed value and
recreates the container (a few seconds of errors, then the app reconnects) the next time you run
`xp up -d` without a service name, even if you only meant to restart `api`. After rotating any of
them, either run `xp up -d postgres` yourself in a quiet hour, or use `xp up -d --no-deps <service>`
until you do.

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
`xp up -d` of section 3 fails otherwise (compose stops on the missing `STORAGE_*` and
`WORKER_DB_PASSWORD` values, and migration 0016 stops when the role `xp_worker` is missing:
the role is created by `01-roles.sh` only when the data directory is first initialised).

1. **Backup** first, while the checkout is still on the previous release:
   `deploy/backup/backup.sh --local-only`. (The script runs `docker compose` with the checked-out
   `deploy/docker-compose.yml`; once that is the Plan 3 file, compose refuses to run until
   step 4 is done, so a checkout that is already pulled does step 4 first, then the backup.)
   Keep the running images for a rollback, since the build below replaces their tags:
   `docker tag xperienz-api:latest xperienz-api:pre-plan3` and the same for `xperienz-web`.
2. **Get the release** without building or starting it yet: `git fetch origin && git checkout <sha>`. The next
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
7. **Build and start**: `xp build && xp up -d` (on the small server never build there: pull the CI images with `deploy/release.sh <tag>`). Then `xp ps`: `migrate`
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

**Un-hiding a file** (a mistaken deletion within 30 days of the object's deletion):
`pwsh scripts/b2-bucket.ps1 -Unhide -Key <object key>` (the key is
`s/{studio}/p/{project}/f/{file}/original`; the database's `app.files.object_key` has it), or in
the B2 web UI: Browse Files > the media bucket > tick "Show hidden files" > open the file's key >
select the hidden file and use "Unhide"; or `b2 file unhide b2://<media bucket>/<key>`. The
database row must exist too (restore it from a backup if needed, section 2) and its deletion
cleared by the developer. `deploy/backup/drill.sh --unhide-final <file-id>` rehearses exactly this
(section 1).

**Release check for the media bucket** (before launch, and after any change to it):
`pwsh scripts/b2-bucket.ps1 -Check -Origin https://<APP_HOST>` exits 0 only when the bucket is
private, the lifecycle is exactly the rule above and the only CORS rule is `xperienz-app` for
that origin with GET, HEAD and PUT; it prints what differs otherwise.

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

