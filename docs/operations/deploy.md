# Deploying Xperienz to the VPS

One Linux VPS runs the whole Docker Compose stack (Caddy, web, API, workers, render service,
Postgres); media lives in Backblaze B2; backups go to a second B2 bucket. This page takes a new
server from nothing to a released, backed-up system. Backups, restores and drills:
`deploy/backup/README.md`. The launch checklist (H9) links here.

Who does what: steps marked **(owner)** need an account, a payment or a decision only the owner
can make; everything else is a command. Nothing here has been run against a real server yet: the
scripts were rehearsed locally (see "Rehearsal" at the end).

## 1. Provision the server

**(owner)** Buy one VPS in or near Mumbai (Hetzner, DigitalOcean or Lightsail): **Ubuntu 24.04
LTS, 2 vCPU, 8 GB RAM, 80 GB SSD, IPv4**. The whole product is sized for that one server (the
small-server plan, 3 Dec 2026): the site, comments, uploads and playback stay smooth, and media
processing is allowed to be slow. Add your SSH public key at purchase, or note the root password
the provider emails.

### The small server: limits, priorities and the 80 GB budget

Every value below is the default in `deploy/docker-compose.yml` (still overridable in
`deploy/.env`; see `deploy/.env.example`). `scripts/check-compose.ps1` (run in CI) fails if the
memory ceilings add up to more than 7.2 GiB, if a pool of database connections no longer fits
`max_connections`, or if one of the values below drifts.

| Container | Memory (no swap) | CPU | CPU share | Notes |
|---|---|---|---|---|
| postgres | 1280m | all | 1024 | `shared_buffers` 320MB, `max_connections` 40 (`deploy/postgres/conf.d/tuning.conf`) |
| api | 512m | all | 1024 | 10 database connections (`DB_POOL_SIZE`) |
| web | 512m | all | 1024 | Node heap limit 320 MB (`WEB_NODE_HEAP_MB`) |
| caddy | 256m | all | 1024 | |
| notifier | 192m | all | 512 | |
| watchdog | 128m | all | 512 | |
| worker-video | 1536m | at most 1 CPU, 1 tool thread, 1 job | 64 | optional disk priority |
| worker-general | 1536m | at most 1 CPU, 1 tool thread, 1 job | 64 | optional disk priority |
| render | 1g | at most 1 CPU | 64 | optional disk priority |
| **Total** | **6976 MiB (6.8 GiB)** | | | the host keeps about 1.2 GB for the system and its page cache |

"At most 7.2 GB" in the plan is read as 7.2 GiB (7373 MiB): the plan's own numbers add up to
6976 MiB, which is more than 7.2 decimal GB.

- **The site first.** CPU shares are relative weights: with both CPUs busy with media, Postgres,
  the API, the web app and Caddy get about sixteen times the time of a worker, so pages and
  comments stay quick while a film is converted. A low disk priority for the workers and the
  render service is **optional and off by default** (see "Disk priority" below): the CPU priority
  is what keeps the site quick, and the workers keep their scratch on a volume, not the database's.
- **Disk priority (optional preflight).** `deploy/docker-compose.ioweight.yml` gives the workers
  and render `blkio_config.weight` 100 (default 500). It is not in the main compose file because
  a kernel without the cgroup file `io.weight` makes Docker refuse to start such a container (seen
  on Docker Desktop's WSL2 kernel). Check the server before using it, as root:
  1. `ls /sys/fs/cgroup/cgroup.controllers` must exist (cgroup v2) and list `io`;
  2. `cat /sys/fs/cgroup/system.slice/io.weight` (or any slice below the root) must exist, and
     `docker run --rm --blkio-weight 100 alpine true` must start without an error;
  3. the disk scheduler must honour weights: `cat /sys/block/<disk>/queue/scheduler` shows
     `bfq` (use io.bfq.weight) or the kernel has iocost (`io.cost.qos` exists); with `none` or
     `mq-deadline` the file may exist but the weight does nothing.
  Only if 1 and 2 pass, put `XP_IO_WEIGHT=1` in `deploy/.env`: `release.sh` and `rollback.sh`
  then add the file, and `docker inspect -f '{{.HostConfig.BlkioWeight}}' xperienz-worker-video-1`
  must print `100`. If it does nothing (step 3), it is harmless but useless: leave it off.
  `scripts/check-compose.ps1` checks both forms (the default has no `blkio_config`).
- **No swap for containers** (`memswap_limit` equals `mem_limit`). The host keeps its 4 GB swap
  file (`provision.sh`) for the system itself. A worker that runs out of memory is killed first
  (`oom_score_adj`), and its job runs again later.
- **Slow is fine, a stuck site is not.** The video limit is 15 minutes + 25 times the film's
  length, images and 3D models get an hour; a long job keeps its lease because a heartbeat renews
  it every 30 seconds for as long as it runs (`a_job_that_outlasts_its_lease_keeps_it`).

**Disk budget (80 GB).** One unit, GiB. "80 GB" is 74.5 GiB; ext4 keeps 5 % (3.7 GiB) back for
root, which `df` and the watchdog do not count as free, so plan with **70.8 GiB usable**. Sizes
are planning figures, to be replaced by the measured ones in the S4 proof run.

| What | GiB | How it is kept in check |
|---|---|---|
| Ubuntu, packages, journal (500 MB cap) | 6 | `provision.sh` |
| Swap file | 4 | `provision.sh --swap` |
| Docker images: this release and the last different one (api, web, worker, render) plus Postgres and Caddy | 8 | `release.sh` removes every other older tag after a release |
| Postgres data | 8 | grows with the studio's records; media itself lives in B2 |
| Postgres WAL (`max_wal_size` 2 GB, plus archive backlog) | 3 | `tuning.conf`; archived to the backup bucket every 5 minutes |
| Local database dumps (the three newest) | 3 | `backup.sh` |
| Container logs (10 MB x 5 files x 9 containers; the api 10 MB x 20) | 0.6 | `x-logging`, `x-logging-api` in the compose file |
| Saved logs of replaced containers (`deploy/logs/`) | 0.5 | `release.sh`, `rollback.sh`: 14 days, at most 500 MB |
| Worker scratch, two workers | 24 | `SCRATCH_MAX_BYTES` 12 GiB **each** (a worker's own jobs; the floor below counts both) |
| **Planned total** | **57.1** | of 70.8 usable: 13.7 GiB spare |
| Kept free for Postgres | 10 | `SCRATCH_MIN_FREE_BYTES` 10 GiB: a worker takes no job that would leave less free |

Reading it: without media in flight about 33.1 GiB is used. The watchdog raises **Disk space is
low once more than 80 % of the disk is used**; as it counts the ext4 reserve as used, that is
about 55.9 GiB of real use, so the alert also fires when both workers' scratch is nearly full
(33.1 + 24). That is on purpose: it means the media queue is working at its limit. The workers
stop taking jobs when less than 10 GiB is free (about 60.8 GiB used). The scratch one job needs
is its original plus about 1 MB per second of film for the one 1080p copy, 64 MiB of stills and
0.5 GiB of margin (a 2 GiB, 60 minute film: about 5.9 GiB); a 3D model needs four times its size
plus the margin. Both fit a worker's 12 GiB.

**Proof run on a laptop (S4, 3 Dec 2026).** The production containers, with their limits, ran as a
separate Compose project (`deploy/load/`), held together to 2 CPUs (cpuset 0,1, so the CPU shares
compete as on the server), 20 people at work for 10 minutes, and during the first minutes the
uploads of a 4K ProRes film (30 s, 587 MB), an 8K EXR (201 MB), 12 JPG photographs of 6000 x 4000,
a 33 MB GLB (720k triangles, three 4096 textures) and a decision PDF, so both workers and the render
service were busy. Reproduce: `node deploy/load/start.mjs`, `seed.mjs`, then
`node deploy/load/load.mjs --minutes 10 --drain 45` (add `--no-media` for the baseline).

| Milliseconds | with media: p50 / p95 / p99 | baseline, no media: p50 / p95 / p99 | errors |
|---|---|---|---|
| Pages (HTML, 1663 / 1585 requests) | 23 / 105 / 145 | 20 / 128 / 158 | 0 |
| API reads (2259 / 2273) | 9 / 47 / 68 | 8 / 54 / 85 | 0 |
| Comments written (436 / 420) | 14 / 30 / 54 | 13 / 20 / 32 | 0 |
| Video ranges of 1 MiB from the store (1785 / 1868) | 8 / 12 / 28 | 8 / 11 / 13 | 0 |

20 live-update streams stayed open for the whole run (about 11,000 events) in both runs. Target
(pages and API p95 under 500 ms): met with a wide margin. No container was killed or restarted (the
kernel's `oom_kill` counter is 0 for all nine), no job failed or was retried (13 image jobs, 1 video,
1 model, 1 poster, 1 brief, all done), no file was rejected.

| Container | Limit MiB | Idle MiB | Peak MiB with media | Peak MiB baseline |
|---|---|---|---|---|
| postgres | 1280 | 270 | 471 | 392 |
| api | 512 | 12 | 17 | 17 |
| web | 512 | 31 | 110 | 119 |
| worker-video | 1536 | 81 | 1108 | 210 |
| worker-general | 1536 | 112 | 1088 | 168 |
| render | 1024 | 257 | 472 | 211 |
| notifier | 192 | 6 | 5 | 5 |
| watchdog | 128 | 6 | 5 | 7 |
| caddy | 256 | 26 | 33 | 40 |
| **Sum of the peaks** | 6976 | about 0.8 GiB | 3.3 GiB (3.5 GiB if every peak came at once; the highest total seen in one 5 s sample of the earlier run was 2.5 GiB) | 1.1 GiB |

Idle figures are right after a fresh start (page cache counts towards them and grows to roughly
1.3 GiB over hours). Memory limits are therefore not close for any container; the closest are the
workers at about 72 % (a 4K ProRes film and an 8K EXR) and render at 46 % (Chromium drawing a 720k
triangle model). **Disk, measured** (compare with the table above): worker scratch peaked at 0.86 GiB
for both workers together (12 GiB each allowed) and was empty again after the jobs; Postgres 94 MB
after the seed and four runs (1,263 comments); its WAL directory 49 MB; Caddy's log 17 MB and the API's
6.5 MB for about 20,000 requests (rotation keeps each at 50 MB); the five images 3.4 GB of
application images per release plus Postgres 0.75 GB and Caddy 0.09 GB (so the "this release and the
last" figure of 8 GiB holds, about 7.6 GiB). The movie, EXR and photo originals live in the object
store, not on this disk.

What this does **not** prove, plainly:
- **It is not the real server.** The laptop's cores are several times faster than a 2 vCPU VPS: the 4K
  ProRes film took 58 s here and will take many minutes there (the limit is 15 min + 25 x the length). The site stayed quick because the workers were held to one CPU
  each at weight 64 against 1024, which is the same on the server, but the absolute timings are not.
- **Disk priority is not proven.** Docker Desktop has no cgroup `io.weight`, so the run was without
  it (that is why it is optional, see "Disk priority"). A real SSD under heavy writes (several GB of
  uploaded media landing in scratch while Postgres commits) was not tested.
- **The object store was Garage on the same laptop**, not Backblaze B2: no internet latency or B2 rate
  limits; uploads of 587 MB took 3 s here. People's video ranges were fast for the same reason.
- No browser ran JavaScript: pages are the server-rendered HTML plus the scripts of the first visit;
  the clients' own rendering is not measured. Email and WhatsApp were captured, not sent; WAL archiving
  to the backup bucket was off; TLS was Caddy's local certificate.
- Media ended within 2.5 minutes of the 10, so the last 7 minutes are the quiet baseline with
  streams open. A second film or a longer queue on the real server would keep the workers busy much
  longer, which the CPU shares are made for but this run did not hold for 10 minutes.
- Twenty people is the size of the studio plus a few clients; it is not a stress test (the API used
  at most 7 % of a CPU).

**Images are never built on the server.** A Rust and Node build would use both CPUs and most of
the memory for many minutes and starve the site. CI builds and publishes the images
(section 3); `release.sh <tag>` only pulls them and refuses `--build`
(`XP_ALLOW_SERVER_BUILD=1` exists for a rehearsal on a bigger machine). Likewise do not run
`docker compose up --build` here.

On your workstation create a dedicated deploy key if you do not have one, then copy the repo's
`deploy/vps/` folder to the server and run the provisioning script as root:

```sh
ssh-keygen -t ed25519 -f ~/.ssh/xperienz_deploy -C "xperienz deploy"
scp -r deploy/vps root@<server-ip>:/root/vps
scp ~/.ssh/xperienz_deploy.pub root@<server-ip>:/root/xp_deploy.pub
ssh root@<server-ip>
bash /root/vps/provision.sh --authorized-key-file /root/xp_deploy.pub --check   # what it would change
bash /root/vps/provision.sh --authorized-key-file /root/xp_deploy.pub
```

It is safe to run again. It creates the `xp` user (key only), turns off password and root SSH
login, enables the firewall (deny incoming; allow SSH, 80/tcp, 443/tcp, 443/udp), turns on
security-only unattended upgrades (**no automatic reboot** unless you pass `--auto-reboot 03:30`),
installs and configures fail2ban (sshd), chrony and a journald size cap, installs Docker Engine
28.x and the compose plugin from Docker's repository (held, so Docker never updates behind your
back), adds log rotation and `live-restore` to Docker, creates 4 GB of swap and `/opt/xperienz`.
**Before closing the root session, open a second terminal and log in as `xp`**
(`ssh -i ~/.ssh/xperienz_deploy xp@<server-ip>`): root login is off from now on. Flags and the
details: `deploy/vps/README.md`.

Two things to know:
- **Docker publishes ports around the firewall.** A port in `docker-compose.yml` is open to the
  internet even if `ufw` says deny. Only Caddy publishes ports (80, 443/tcp, 443/udp), and
  `scripts/check-compose.ps1` (run in CI) fails if another service ever does.
- Members of the `docker` group are root-equivalent. Only deploy keys belong to `xp`.

Kernel updates need a reboot: check `/var/run/reboot-required` monthly, or pick a window and use
`--auto-reboot`. The stack restarts by itself (`restart: unless-stopped`; Docker starts at boot).

## 2. Domain, DNS and TLS

**(owner)** The domain is not decided yet: everything takes it from `APP_HOST`. When it is chosen:

1. Create an **A record** (and an **AAAA** record if the VPS has IPv6) for `APP_HOST` pointing at
   the server. Wait until `dig +short <APP_HOST>` shows it.
2. Put `APP_HOST=<host>` and `ACME_EMAIL=<a mailbox someone reads>` in `deploy/.env`.
   `ACME_EMAIL` may stay empty only when `APP_HOST` is `localhost`; for any other host Caddy
   refuses to start without it. `powershell -File scripts/check-caddy.ps1` proves both, and that the
   access log holds no cookie, no query string (code, state, unsubscribe token, Exotel key,
   searches) and no Apollo webhook token.
3. Caddy obtains the certificate from Let's Encrypt by itself on the first request to that host
   and renews it (the `caddy_data` volume keeps it: do not delete that volume). Ports 80 and 443
   must be reachable for that.
4. **Rehearse with staging first** (Let's Encrypt limits real certificates to 5 a week per host):
   set `ACME_CA=https://acme-staging-v02.api.letsencrypt.org/directory` in `deploy/.env`, start
   the stack, open the site (the browser warns: the staging CA is not trusted; `curl -k` works),
   then remove the line, `xp up -d caddy` and delete the staging certificate with
   `xp exec caddy rm -rf /data/caddy/certificates` followed by `xp restart caddy`.
5. **(owner)** Elsewhere: add `https://<APP_HOST>/api/auth/google/callback` to the Google OAuth
   client, verify the domain in SES (DKIM, SPF, DMARC), and submit the WhatsApp templates with
   the real base URL (`docs/superpowers/plans/2026-12-01-plans-6-8-owner-answers.md`, ruling 7).
6. Media bucket: `pwsh scripts/b2-bucket.ps1 -Apply -Origin https://<APP_HOST>` then `-Check`
   (section 6).

## 3. Get the code and the images

The server needs the repository checkout (for `deploy/`) and the images.

```sh
sudo -u xp -i                      # or ssh in as xp
cd /opt/xperienz
git clone https://github.com/viplavXpz/project-management.git .   # the repository is public (D10)
git checkout <the sha this server is to run>                     # a new server: the :live release
cp deploy/.env.example deploy/.env && chmod 600 deploy/.env      # or the copy from the password manager
```

The repository is public (owner decision D10, 23 Dec 2026), so the clone and every later
`git fetch` need no key. (Until then it was private and the server read it with a read-only deploy
key; a server set up that way keeps working, and `git remote set-url origin
https://github.com/viplavXpz/project-management.git` drops the key.)

**Images from GHCR.** CI (the `publish` job on `main`) pushes
`ghcr.io/viplavxpz/xperienz-{api,web,worker,render,postgres}:<commit sha>` and `:main`, once the
repository variable `REGISTRY` is set to `ghcr.io/viplavxpz` (owner task). A package keeps the
visibility it was created with (GitHub > the package > Package settings shows it), and the
`xperienz-*` packages were created while the repository was private: while they are private,
**(owner)** create a **read-only token** (a GitHub fine-grained or classic personal access token
with only `read:packages`) and log the server in once:

```sh
echo "<token>" | docker login ghcr.io -u viplavxpz --password-stdin
```

(Type the token yourself; it is stored in `~/.docker/config.json`, mode 600. Do not put it in
`deploy/.env`.) Then in `deploy/.env`: `XP_REGISTRY=ghcr.io/viplavxpz/` (trailing slash) and
`XP_POSTGRES_TAG=main` (or a sha; CI publishes `:<sha>` and `:main`, never `:latest`;
`release.sh` refuses a registry without it). Without a registry nothing can be released: images are never built on the server
(section 1), so wait for the CI `publish` job.

Fill in `deploy/.env` (every key is described in `deploy/.env.example`). Generate each secret
with `openssl rand -hex 32` and **copy the finished file into the team password manager**,
findable by a second person, together with `WALG_LIBSODIUM_KEY` (losing it makes the WAL-G
backups unreadable). `release.sh` refuses placeholders and values shorter than 32 hex characters.

## 4. First start

```sh
# once: the xp alias in every shell of the deploy user
echo "alias xp='docker compose -f /opt/xperienz/deploy/docker-compose.yml --env-file /opt/xperienz/deploy/.env'" >> ~/.bashrc
. ~/.bashrc
deploy/release.sh <tag>               # <tag>: the commit sha CI published. Starts postgres, dumps, migrates, starts everything
xp run --rm bootstrap --studio-name "Xperienz" --admin-email you@your-domain.com
```

`release.sh` handles an empty server: it starts the database first and waits until it is
healthy (the first start creates the roles and the empty database and begins WAL archiving to
the backup bucket; with a registry it pulls `xperienz-postgres:$XP_POSTGRES_TAG`), then takes
the pre-release dump and skips nothing else. When it finishes it writes `XP_IMAGE_TAG=<tag>` into
`deploy/.env`: from then on every `xp` command, `restore.sh` and `drill.sh` use that release.
Never `export XP_IMAGE_TAG` in your shell (it overrides the file). Check: `xp ps`
shows everything `healthy`, `curl -fsS https://<APP_HOST>/api/health/ready` answers
`{"status":"ok",...}`, and the bootstrap printed "Studio ready ... has been invited as the first
Admin". **The bootstrap sends no email**: open `https://<APP_HOST>/sign-in` and sign in with that
address (Google, or ask for a code; the code email goes out only when email sending is configured and
on). Then set up the backups
(`deploy/backup/README.md` section 1: first base backup, first dump, cron lines) and run a drill
(`deploy/backup/drill.sh`) before inviting anyone.

## 5. Releasing and rolling back

Each release is a commit that passed CI on `main`, identified by its SHA (the image tag).

```sh
cd /opt/xperienz && git fetch origin && git checkout <sha>   # the scripts and compose file of that release
deploy/release.sh <sha>                           # about 2 to 5 minutes
deploy/rollback.sh                                # if it misbehaves: back to the previous tag
```

What `release.sh` does, and what it will not do:

1. Refuses a `deploy/.env` that compose rejects or that holds weak secrets (names the keys, never
   the values), and a `deploy/Caddyfile` that the pinned Caddy image refuses (`caddy validate` in a
   throwaway container with the caddy service's settings; an empty `ACME_EMAIL` for a real host is
   refused here too). Nothing running has been touched yet.
2. Takes a local database dump (`backup.sh --local-only`). It stays on the server and is not
   reported as a backup: the watchdog's "No good backup in 26 hours" counts the nightly upload only.
   Local dumps are pruned to the three newest, **except** when the last line of
   `deploy/releases.log` is `action=release-started` (a release that stopped part way, run
   again): then it says `the last release did not finish: this dump keeps every older one` and
   prunes nothing (`--no-prune`), so the dump taken before any data moved survives every re-run.
   The next nightly dump prunes back to the three newest.
3. Pulls the images for the tag (it never builds them: `--build` is refused, section 1).
4. Runs the migrations, strict (the release must know every migration already applied). Each
   migration waits at most 3 seconds for a lock (`lock_timeout`), so a migration stuck behind a
   long query fails at once instead of stalling the site; one that did not get its lock, or that
   Postgres cancelled to break a deadlock with a live query (`40P01`), is rolled back whole and run
   again, up to 3 times, 10 seconds apart. **If this fails, nothing running has
   been touched** and the old release keeps serving. Each migration is its own transaction, so the
   ones before the failed one stay applied: `release.sh` writes `XP_MIGRATE_DB_AHEAD=1`. Start
   single services with `--no-deps` (below), fix the cause and run the release again.
5. Replaces `api` and waits until it is healthy (at most 90 seconds). Right then, before anything
   else can fail, it runs the data fixes again for what the old `api` wrote during the deploy:
   `deploy/sql/retag-bulk-entries.sql` (migration 0144's `UPDATE` once more: its bulk status
   changes), `deploy/sql/confirm-meetings.sql` (0146's backfill once more: its bookings) and
   `deploy/sql/b20-call-backs.sql` (0144's B20 move once more: the never-reached leads its
   "Call back on…" made Call backs), `deploy/sql/meeting-scheduled.sql` (0149's Meeting
   scheduled clean-up once more: the leads it moved to Meeting scheduled or booked) and
   `deploy/sql/ms-overdue-next-actions.sql` (28 Dec, one-off: a Meeting scheduled lead with a
   booked meeting ahead whose due next action was set before its move to MS, which 0149 skipped
   because it is dated after the move's day, gets the call after the meeting). A failure
   only warns, with the command to run by hand. Then `web`, the workers, `render` and the
   watchdog, each after the previous is healthy. Postgres is not restarted.
6. **Caddy:** its Caddyfile is a single-file mount, so after the new code is checked out a running
   Caddy still has
   the old file (and `caddy reload` inside it reloads the old one). `release.sh` compares the file
   Caddy runs (`xp exec -T caddy cat /etc/caddy/Caddyfile`) with `deploy/Caddyfile`; when they
   differ it recreates Caddy (`up -d --no-deps --force-recreate caddy`: the site is away for a
   second or two), and fails if Caddy still runs the old file afterwards. An unchanged Caddyfile
   leaves Caddy alone.
7. Checks `https://<APP_HOST>/api/health/ready` through Caddy.
8. Appends `action=release` to `deploy/releases.log` (an `action=release-started` line was
   written just before the migration) and sets `XP_IMAGE_TAG=<tag>` and `XP_MIGRATE_DB_AHEAD=0` in
   `deploy/.env`.
9. Removes the images of every older release: only this one and the previous one stay on disk
   (the database image is never touched; a rollback to an older tag pulls it again).
10. Prints the two owner steps of every release: save `deploy/.env` again in the team password
    manager, and run `ghcr-cleanup` with `live_tag=<tag>` (`deploy/backup/README.md`, "Server
    lost").

If anything fails once the migration has started, it writes `XP_MIGRATE_DB_AHEAD=1`; after the
migration it also prints the rollback command (the database is then ahead of the release
`deploy/.env` names). `rollback.sh [<tag>]` goes
back to the previous tag (or the one you name) the same way, without migrating: the old images
run on the new schema because migrations follow expand then contract
(`deploy/backup/README.md` section 5). The exception, a release with a *contract* migration, is
marked by `release.sh <tag> --contract`; `rollback.sh` refuses to go back past it (even when that
release failed after migrating) and points to a point-in-time restore
(`restore.sh --pitr "<time before the release>"`). At its end `rollback.sh` runs the data
fixes of step 5 again (the older `api` writes without them); a failure only warns. The older `api`
keeps writing without them while it serves: the next release runs them again. Format and rules of `deploy/releases.log`:
`deploy/backup/README.md` section 3. Release notes say when a release is a
contract release; it should be rare and always follows a release that stopped using the old shape.

**After a rollback: the database is ahead of the release.** `rollback.sh` and `restore.sh` write
`XP_MIGRATE_DB_AHEAD=1` in `deploy/.env`; compose hands it to the one-shot `migrate`, whose
release then accepts migrations it does not know (it still applies any it knows and the database
lacks). That matters because `xp up -d <service>` (and `restore.sh`) runs `migrate` first for every
service that waits for it (`api`, `notifier`, the workers): with a strict `migrate` the old release
refuses the newer database ("migration ... was previously applied but is missing") and the
service does not start. **A release from before 24 Dec 2026 does not know the switch.** After a
rollback to one, start single services with `--no-deps`, which skips `migrate`:

```sh
xp up -d --no-deps api            # never a plain `xp up -d api` while an older release runs
```

The next `release.sh` runs strict again and writes `XP_MIGRATE_DB_AHEAD=0`.

**Backing out a Caddyfile change: the Caddyfile FIRST, then `rollback.sh`.** `rollback.sh` puts
the old images back, but the Caddyfile comes from the checkout, which is still the new release's:
a rollback keeps (or recreates Caddy with) the new file, and its own check through Caddy then
fails with the old images already running, so it stops half-way (nothing recorded, `deploy/.env`
still names the new release). When the new Caddyfile is the fault (it passed `caddy validate`,
but the site misbehaves through Caddy, or Caddy does not stay up), in this order:

```sh
git checkout <previous sha> -- deploy/Caddyfile
xp up -d --no-deps --force-recreate caddy        # a second or two away
xp exec -T caddy cat /etc/caddy/Caddyfile | diff - deploy/Caddyfile && echo same
deploy/rollback.sh <previous sha>                 # only now, if the images go back too
```

**Backing out the Caddyfile brings back the logging of query strings** when the previous file is
one from before the 23 Dec fix (or round 2's filter of Caddy's own log): lead searches, callers'
numbers and webhook keys are written to Caddy's log again from that moment. Roll forward soon,
recreate Caddy with the fixed file (`xp up -d --no-deps --force-recreate caddy`), then repeat
step 6 of "Release of the audit rounds" below to clear the lines written meanwhile.

**A rollback is done only when it prints `rollback to <tag> done`.** One that stops before that
(a check through Caddy, a service that does not come up) has replaced some services and recorded
nothing: fix the cause, then run the same `deploy/rollback.sh <tag>` again until it prints that
line. Run no other `xp up` in between (`deploy/.env` still names the release you left; after a
failed release that is the last good release, never the failed one, which the message names apart).

Before the next release, restore the checkout's own file (`git checkout HEAD -- deploy/Caddyfile`;
`git status` shows nothing changed), or that release's `git checkout <sha>` stops on the edit.

**Migrations already on `main`.** 0137, 0138 and 0139 are on `origin/main`, so they may be
applied on a server: they are never edited. A fix to them is a new migration.

**The one-company clean-up (migration 0113, a contract release).** 0097 (released 17 Dec 2026,
df97f8d) moved `app.client_companies` and `app.sales_companies` into `app.companies` and
`app.company_sales` and kept the old tables for one release. 0113 drops them. Before it drops
anything it checks, row by row, that every old row is in the new tables as 0097 carried it, and that
nothing points at an old table. A deliberate change since the move is no loss and passes: a value
that differs, when the record's `updated_at` (the company's, or the sales part's) is after the move
(every edit, Apollo fill and merge sets it); an old id that is gone, when a `company.merged` audit
event after the move removed it into a company that is still there. Anything else (a row with no
record and no merge, a difference on a record nobody changed since, a reference to an old id) stops
the migration with the row's id (`company_cleanup: ...; nothing was dropped`) and nothing changes.
Look before releasing, with the read-only check below (no rows: go ahead).

```bash
xp exec -T postgres psql -U postgres -d xperienz <<'SQL'
with recursive moved as (
    select coalesce((select installed_on from _sqlx_migrations where version = 97 and success),
                    'infinity'::timestamptz) as at
), merges as (
    select (a.data ->> 'removed')::uuid as removed, a.target_id as kept
    from app.audit_events a, moved
    where a.action = 'company.merged' and a.target_type = 'company' and a.at > moved.at
      and a.data ? 'removed' and a.target_id is not null
), chain (removed, kept, depth) as (
    select removed, kept, 1 from merges
    union all
    select c.removed, m.kept, c.depth + 1 from chain c join merges m on m.removed = c.kept
    where c.depth < 100
), merged as (
    select distinct c.removed as id from chain c
    where exists (select 1 from app.companies k where k.id = c.kept)
      and not exists (select 1 from app.companies r where r.id = c.removed)
)
select 'app.client_companies' as old_table, cc.id,
       case when c.id is null then 'missing' else 'differs, not changed since' end as problem
from app.client_companies cc cross join moved
left join app.companies c on c.id = cc.id
where (c.id is null and cc.id not in (select id from merged))
   or (c.id is not null
       and (c.studio_id, c.name, c.client_since, c.created_at)
           is distinct from (cc.studio_id, cc.name, cc.created_at, cc.created_at)
       and not (c.updated_at > moved.at and c.updated_at > cc.created_at))
union all
select 'app.sales_companies', sc.id,
       case when c.id is null then 'missing' else 'differs, not changed since' end
from app.sales_companies sc cross join moved
left join app.companies c on c.id = coalesce(sc.client_company_id, sc.id)
where (c.id is null and coalesce(sc.client_company_id, sc.id) not in (select id from merged))
   or (c.id is not null and sc.client_company_id is null
       and (c.studio_id, c.name, c.website, c.location, c.country, c.created_at, c.updated_at)
           is distinct from (sc.studio_id, sc.name, sc.website, sc.location, sc.country,
                             sc.created_at, sc.updated_at)
       and not (c.updated_at > moved.at and c.updated_at > sc.updated_at))
   or (c.id is not null and sc.client_company_id is not null
       and (c.studio_id, c.website, c.location, c.country)
           is distinct from (sc.studio_id, sc.website, sc.location, sc.country)
       and not (c.updated_at > moved.at and c.updated_at > sc.updated_at))
union all
select 'app.sales_companies (sales part)', sc.id,
       case when s.company_id is null then 'missing' else 'differs, not changed since' end
from app.sales_companies sc cross join moved
left join app.company_sales s on s.company_id = coalesce(sc.client_company_id, sc.id)
where (s.company_id is null and coalesce(sc.client_company_id, sc.id) not in (select id from merged))
   or (s.company_id is not null
       and (s.studio_id, s.segment, s.sub_segment, s.notes, s.twenty_id, s.added_by, s.created_at)
           is distinct from (sc.studio_id, sc.segment, sc.sub_segment, sc.notes, sc.twenty_id,
                             sc.owner_id, sc.created_at)
       and not (s.updated_at > moved.at and s.updated_at > sc.updated_at))
order by 1, 2;
SQL
```

Then release with `deploy/release.sh <sha> --contract` (the merge commit CI published). From then
on `rollback.sh` refuses to go back before it; going back means `restore.sh --pitr` to just before
the release (`deploy/backup/README.md` sections 2 and 3). A refused 0113 also writes its
`release-started ... migrations=contract` line, so run the check first rather than relying on the
refusal.

**Changing the database image** (a new WAL-G or Postgres patch release) is separate on purpose,
because it restarts Postgres (a few seconds of errors, then the app reconnects): change the pinned
version in `deploy/postgres.Dockerfile`, let CI publish it, set `XP_POSTGRES_TAG=<sha>` in
`deploy/.env`, take a base backup (`basebackup.sh`), then `xp up -d postgres` in a quiet hour.
Postgres **major** upgrades are a project of their own (dump and restore), not a release.

**"The team runs itself" (migrations 0048 to 0050): deploy the notifier together with the api.**
`release.sh` does it: it stops the notifier before the migration and starts the new one after the api.
By hand, do the same; never leave the old notifier running beside the new api: it does not
know the new events (`comments.handed_over`, `round_assigned`, `qc.requested`, `qc.answered`,
`qc.reset`, `qc.withdrawn`, `version.share_failed`), and what it takes from the outbox without knowing
it is said to nobody. What waits in the outbox is not lost.

**Pauses and moved dates (migration 0128).** `rollback.sh` to a release from before it sets the history
rows that release cannot read aside, and the next `release.sh` forward puts them back. What else changes
meanwhile (reminders on projects that are on hold start again, for one): `deploy/backup/README.md`,
section 3.

**Shares that wait for their 5 minutes** (`app.pending_shares`): `rollback.sh` and `restore.sh` end them
and print the versions; somebody shares those again. The api itself refuses a share that is more than
60 minutes overdue ("It was not sent in time. Share it again."), for example after a long outage.

**The small-server release changes the database image** (`conf.d/tuning.conf`: `max_connections`
100 to 40, `shared_buffers`, `max_wal_size`), so it follows the paragraph above: base backup,
`XP_POSTGRES_TAG`, `xp up -d postgres` in a quiet hour. **Take a fresh base backup
(`basebackup.sh`) right after the restart.** Postgres refuses to replay WAL written with a higher
`max_connections` into a server that has a lower one ("recovery aborted because of insufficient
parameter settings"), so a restore of a base backup made before this change would stop at the
point where the old setting is recorded. The fresh backup (and the WAL after it) is
restorable by the new image as it is; until it exists, restoring an older backup needs
`max_connections = 100` set temporarily.

**Worker scratch disk.** Media processing copies review originals of at most 2 GB (finals of up
to 10 GB are only streamed and hashed, never copied). On the 80 GB server scratch lives on the one
disk, inside the budget in section 1. If the VPS ever has a second volume, mount it at
`/mnt/scratch`, `chown 10001:10001 /mnt/scratch`, and set `XP_SCRATCH_HOST_PATH=/mnt/scratch` in
`deploy/.env` (never the disk Postgres uses).

### Logs from before a release

A container's log is removed with the container, and a release replaces the containers. So
`release.sh` and `rollback.sh` first save the log of `api`, `worker-video` and `worker-general`,
each just before it is replaced, to `deploy/logs/<utc time>-<service>.log.gz` (owner-only files,
not in git). A save that fails prints a warning and the release goes on.

- **Kept:** 14 days from the save, at most 500 MB together (`XP_LOG_KEEP_DAYS`, `XP_LOG_KEEP_MB`
  set in the shell that runs the script). The oldest go first; the newest file always stays. Old
  files are removed when a release or rollback runs, not by a timer.
- **Read old logs** (times are UTC; the lines are JSON after the service name and the time):

  ```sh
  ls /opt/xperienz/deploy/logs/
  zcat /opt/xperienz/deploy/logs/*-api.log.gz | grep '"user_id":"<id>"'      # one person
  zcat /opt/xperienz/deploy/logs/*-api.log.gz | grep '"person_id":"<id>"'    # one lead's history edits
  xp logs api | grep '<id>'                                                 # since the last release
  ```

  A lead's id is also in the path of most of its requests (`/api/sales/people/<id>/...`). A
  deleted note or outcome is in the audit log (`sales.note_deleted`, `sales.outcome_deleted`),
  with its words.
- **Size limits of a running container:** 200 MB for the api, 50 MB for each worker. Lines older
  than that are rotated away before any save.
- **Recreating a service by hand** (`xp up -d api` after an `.env` change, `restore.sh`) saves
  nothing. Save first:

  ```sh
  mkdir -p deploy/logs && xp logs --no-color --timestamps api | gzip > "deploy/logs/$(date -u +%Y%m%dT%H%M%SZ)-api.log.gz"
  ```

### What "zero-downtime-ish" means

- The API and web app are replaced **one at a time**, each only after its new container is
  healthy, with `lb_try_duration 30s` and `lb_try_interval 250ms` on both Caddy proxies. A request
  that arrives while the container behind it is restarting **waits for the new one** (up to 30
  seconds) instead of getting a 502. Only requests that never reached an upstream are retried, so
  a POST is never applied twice.
- Requests already running finish first: the API stops accepting, finishes requests in flight
  (each at most `REQUEST_TIMEOUT_SECS`) and gets `SHUTDOWN_GRACE_SECS` for background sends.
- "Ish": a **WebSocket or streaming response in flight is cut** when its container stops (the
  live-update channels of Plan 7 reconnect by design), and people see a slow page for a few
  seconds rather than an error. A release that adds a *contract* migration, or a database image
  change, is not "ish": plan it for a quiet hour and say so in the studio channel.

## 6. B2 production checks (release checklist)

Run these from a workstation with a copy of the production `deploy/.env` (the script reads the
keys into memory and never prints them) before launch and after any change to either bucket:

```sh
pwsh scripts/b2-bucket.ps1 -Check -Origin https://<APP_HOST>               # media bucket
pwsh scripts/b2-bucket.ps1 -Check -Kind backup -Bucket <backup bucket>     # backup bucket
```

- **Media bucket:** private (`allPrivate`); one lifecycle rule (hidden files deleted after 30
  days, nothing hidden by age, unfinished large files cancelled after 8 days); the only CORS rule
  is `xperienz-app` for exactly `https://<APP_HOST>` with GET, HEAD and PUT. If it fails,
  `-Apply -Origin ...` (with a key that has `writeBuckets`) sets it; otherwise the script prints
  the JSON to paste into the B2 web UI.
- **Backup bucket:** private; lifecycle: every file hidden 35 days after upload, hidden versions
  deleted 30 days later; no CORS rule; and the server's key (`BACKUP_S3_*`) has no
  `deleteFiles` and no `writeBuckets` (the server never deletes a backup; the lifecycle prunes).
  Set the rule with `-Apply -Kind backup -EnvFile <owner key file>` (`deploy/backup/README.md`
  section 1).
- Retention is **30 days** in both senses: the app deletes the objects of deleted files 30 days
  after deletion, and B2 keeps the hidden version 30 more days. A deleted final is recoverable
  for about 60 days; `drill.sh --unhide-final` rehearses it.

## 7. Owner tasks for deploy and backups

None of these block the build; all block launch.

- **Buy the VPS** (section 1) and give the builder SSH access with the deploy key.
- **Choose the domain**, set the A/AAAA record, set `APP_HOST` and `ACME_EMAIL` (section 2).
- **Backup bucket and key:** create the private B2 bucket, set its lifecycle (35 days, then 30
  hidden) and create the server's application key **without delete permission** with the B2
  command-line tool (`deploy/backup/README.md` section 1, steps 1 to 3).
- **Offline copy:** monthly, download the newest dump to an encrypted disk kept offline
  (`deploy/backup/README.md` section 1, step 8).
- **Server's repository access:** none needed since the repository is public (D10, section 3).
- **GitHub plan:** branch protection (requiring the `ci` check before merging to `main`) on a
  **private** repository needs GitHub Pro (personal account) or Team (organisation); on the Free
  plan the setting is not available. GHCR storage for private packages counts against the plan's
  package storage (500 MB on Free, 2 GB on Pro/Team at the time of writing, beyond that billed;
  check GitHub's current billing page, which has at times left the container registry free):
  the weekly `ghcr-cleanup` workflow keeps
  the newest 15 published versions of each image plus `:main`; grant this repository the
  **Admin** role on each `xperienz-*` package (package settings > Manage Actions access) so it
  may delete, run it once by hand with `dry_run`, and check the storage use under Settings >
  Billing after a month.
- **WAL-G key:** run `openssl rand -hex 32` once, store it as `WALG_LIBSODIUM_KEY` **in the team
  password manager together with a copy of `deploy/.env`**, reachable by a second person.
- **Password manager:** make that entry and share it before the first backup runs.
- **GHCR:** set the repository variable `REGISTRY=ghcr.io/viplavxpz`, create the read-only
  `read:packages` token and log the server in (section 3).
- **Alerts and uptime check:** a free healthchecks.io check for `BACKUP_ALERT_URL`, optionally an
  external uptime monitor on `https://<APP_HOST>/api/health/ready` (`docs/operations/alerts.md`).
- **Run the drill** and record the RTO in the launch checklist: `deploy/backup/drill.sh`.

## Clear sign-in lock

After 20 wrong sign-in codes from one browser, sign-in from that browser is paused for a day.
Across browsers, from 10 wrong codes for one email or phone a browser the person never signed in
with must wait between tries, and from 30 such browsers are paused for the day; a browser the
person signed in with before (90-day known-device cookie), or their other email or WhatsApp
number, still works. Code requests are limited to 3 per 15 minutes per browser and 10 per hour
per email or phone across browsers (a known device has 10 per hour to itself). To lift it at once: Admin → People →
the person → **Clear sign-in lock** (also a button on the People list; needs `users.manage`). It
resets the wrong-code count and the code requests on their email and phone, makes their known devices unknown again and is audited
(`user.sign_in_lock_cleared`). Admins get one alert a day when a person reaches 30 failures across browsers (or the hourly ceiling of code requests): if
you did not expect it, someone may be guessing codes for that person.

The correction guide for decisions recorded by mistake is in the portal at
`/help/correcting-recorded-decisions` (Admins, and people who record decisions for clients).

## Access logs: after the 23 Dec fix

**For the server operator, once, after the first release that carries the audit fix A12.** Until
then Caddy's access log kept most query strings and both logs kept Apollo's webhook path, so the
Docker log files on the server may still hold the Exotel webhook key (`EXOTEL_VOIP_WEBHOOK_KEY`),
callers' numbers, lead searches, Meta's verify token and Apollo webhook tokens. The release
replaces `api` (its old container, and the old API log with it, is removed). Until 24 Dec
Caddy was not replaced by a release, and it reads the Caddyfile only when it starts; since the
release of the audit rounds (2 to 7) `release.sh` recreates it whenever its Caddyfile changed, so
step 1 is done by the release itself (check it as step 1 says).

1. **Load the new Caddyfile.** The file is mounted on its own, so a running Caddy still sees the
   old one: recreate the container (the site is away for a second or two; do it in a quiet
   minute). This also removes the old Caddy container and its log files.

   ```bash
   cd /opt/xperienz && git log -1 --format=%h -- deploy/Caddyfile   # the checkout has the fix
   xp up -d --force-recreate caddy
   xp ps caddy                                                       # running
   curl -fsS https://<APP_HOST>/api/health/ready
   ```

2. **Check that no query string is logged any more** (open a lead search in the portal first):

   ```bash
   xp logs --since 5m caddy | grep -o '"uri":"[^"]*"' | grep -F '?'                 # nothing
   xp logs --since 5m caddy | grep -o '"Referer":\["[^"]*"' | grep -F '?'           # nothing
   ```

3. **Rotate the Exotel webhook key**, if one was ever set (calling is not in use since 23 Dec;
   do it before calling is switched on in any case, because older log copies held the key):
   - make a new one: `openssl rand -hex 32`;
   - put it in `deploy/.env` as `EXOTEL_VOIP_WEBHOOK_KEY`, then `xp up -d api` (the API reads it
     at start);
   - in Exotel's dashboard, change `key=` in both callback addresses,
     `https://<APP_HOST>/api/hooks/calls/exotel?key=<new>` and
     `https://<APP_HOST>/api/hooks/calls/exotel/route?key=<new>`. Calls between the two steps are
     refused (the old key no longer matches).

   `WHATSAPP_WEBHOOK_VERIFY_TOKEN` (Meta's `hub.verify_token`) only proves the webhook when it is
   subscribed; change it only if you want to (then verify the webhook again in Meta). Apollo's
   tokens are one per fetch and expire with it: nothing to rotate.

4. **Clear what is left of the old logs.** Steps 1 and the release removed the old containers'
   log files. Make sure no older copy is left on the server:

   As the deploy user (the `docker` group is enough; `xp` has no `sudo`):

   ```bash
   for c in $(docker ps -aq); do docker logs "$c" 2>&1 | grep -qE '"uri":"[^"]*[?]|"Referer":\["[^"]*[?]|[?&]key=|CallFrom=|apollo/numbers/[A-Za-z0-9]' && docker inspect -f '{{.Name}}' "$c"; done
   ```

   It should print nothing (an error it prints is a check that did not run). A name it prints is a
   container whose log still holds such a line: recreate that service
   (`xp up -d --no-deps --force-recreate <service>`), which removes its log files. Delete any copy
   of `docker compose logs` output someone saved (a support ticket, a file in a home directory).
   Database dumps never held these logs.

Record the date in the launch checklist's notes when done.

## Release of the audit rounds (2 to 7, migrations 0140 to 0151): the operator's steps

(Planned for 25 Dec and first written then; other pages still call it "Release of 25 Dec".
Round 7 of the audit changed the same migrations in place before any release and added 0149.)

**Test or staging databases first.** Migrations 0140 to 0149 were edited in place during the
review rounds (they were never released). Production never ran any of them, so it is safe. A test
or staging database that ran an earlier build of the audit-rounds branch is not: sqlx refuses it
(`migration ... was previously applied but has been modified`), and 0148 renamed a column since.
Rebuild such a database from scratch (or from a fresh copy of production) before trying this
release on it, and check the test server before using it for that.

For the server operator, once, for the first release that carries rounds 2 to 7 of the 23 Dec
audit (migrations 0140 to 0149; Caddy's own log filtered, the Caddyfile check and reload, the
migration lock limit and retry, `XP_MIGRATE_DB_AHEAD`, the `:live` image tag, the data fixes run
right after the new api). In this order.

**What the migrations lock or rewrite** (each waits at most 3 seconds for a lock, step 3):
- 0141 and 0144 rewrite rows of `app.sales_timeline` and `app.sales_people` (0144 also
  `app.sales_statuses`); 0141 adds a column to `app.sales_calls`. Two of 0144's moves change what
  the sales team sees:
  - **B20:** never-reached leads that the old "Call back on…" made Call backs go back to **No
    response**, keeping their day, with their tries recounted and one history entry each (marked
    `rule` `b9_backfill`). A lead with no day gets a retry at once, so it is on its rep's Today.
  - **Closed leads' tries go back to 0** (a lead an earlier status change closed with its tries).
    Nobody sees tries on a closed lead; reopened later, it starts again from 0.
- 0142 locks `app.users`, `app.companies`, `app.versions`, `app.version_items`, `app.files` and
  `app.notifications` (row rules and a new column with its check).
- 0145 locks `app.projects` (a new trigger) and `app.project_members` (a new row rule); it
  rewrites no rows.
- 0146 adds a column to `app.sales_meetings` and fills it.
- 0147 locks `app.sales_google_connections` and `app.sales_email_messages` (a new column, an index).
- 0148 locks `app.sales_people` (a new column).
- 0151 locks `app.sales_lists` (a new column, `archived_at`); it rewrites no rows.
- 0140 and 0143 only add or replace functions.
- 0149 changes data only: it rewrites `meeting_at` and the next action (`follow_up_on` and its
  time) of open Meeting scheduled leads in `app.sales_people` and adds one `app.sales_timeline`
  entry for each change. It never writes `app.sales_meetings` and never calls Google.

A long query or an idle transaction on one of these tables (a report, a `psql` left open) is what
makes a migration wait.

1. **Before:** CI is green on the merge sha on `main`, **the `publish` job included** (without
   it there are no images to pull), and the lint job's step "Caddy, for real
   (scripts/check-caddy.ps1)". Pick a quiet minute: Caddy is recreated once (a second or two
   away). Ask the sales team to make **no bulk status changes** until the release says done, and
   tell them: **some Call backs become No response** at the release (B20: the leads nobody ever
   reached that the old "Call back on…" made Call backs). They keep their day; one with no day is
   on Today at once.

   **Check the point-in-time backup is healthy.** It is the only way to undo 0144's data moves
   (B20, the closed leads' tries, the reshuffled leads given back): a rollback does not undo them
   (step 3). As the deploy user:

   ```bash
   deploy/backup/basebackup.sh --list | tail -n 2     # the newest base backup is from last night
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select last_archived_time, last_failed_time, failed_count from pg_stat_archiver"
   ```

   The last archived time is minutes old, and newer than the last failed time. If either check
   fails, fix the backups first (`deploy/backup/README.md`, "Watching the archive") and release
   another day.
2. **Get the code of the release**, then list, before anything migrates, the reshuffled leads
   the new rep has worked since the move (read-only; ids only, never names), and keep the list:

   ```bash
   cd /opt/xperienz && git fetch origin && git checkout <sha>
   grep -c 'format filter' deploy/Caddyfile        # 2: Caddy's own log and the access log
   xp exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -f - <deploy/sql/reshuffled-and-worked.sql >~/worked-before.txt
   tail -n 1 ~/worked-before.txt                   # "N worked reshuffled leads; 0 moved back though worked (must be 0)"
   ```

   0144 must leave these leads with the same rep (step 3 lists them again).

   Then the status Not contactable (read-only):

   ```bash
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select lane from app.sales_statuses where code = 'NC'"
   ```

   Write it down. `closed` is the owner's rule. `working` (or any open lane) means NC leads are
   still on Today, counting tries and parking; 0144 closes the status and its leads, so after the
   release the same query must print `closed`.

   Then the leads B20 will move back to No response, and the closed leads that still have tries
   (read-only; ids only, never names), and keep both:

   ```bash
   xp exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -f - >~/b20-before.txt <<'SQL'
   select p.id
   from app.sales_people p
   cross join lateral (
       select x.kind, x.at, x.data from app.sales_timeline x
       where x.person_id = p.id and x.kind in ('status', 'call')
         and x.data ->> 'from' is distinct from x.data ->> 'to'
       order by x.at desc, x.id desc limit 1) t
   where p.status = 'CB' and p.lane <> 'closed'
     and t.kind = 'call' and t.data ->> 'connected' = 'false'
     and t.data ->> 'from' in ('UNKNOWN', 'FU', 'NR', 'NC', 'NNF') and t.data ->> 'to' = 'CB'
     and not exists (select 1 from app.sales_calls a
                     where a.person_id = p.id and a.result = 'answered' and a.started_at > t.at)
     and not exists (select 1 from app.sales_timeline x
                     where x.person_id = p.id and x.kind = 'call' and x.at > t.at
                       and x.data ->> 'connected' = 'true')
     and p.needs_whatsapp_at is null and p.needs_email_at is null
     and not exists (select 1 from app.sales_wa_messages w
                     where w.person_id = p.id and w.direction = 'in' and w.at > t.at)
     and not exists (select 1 from app.sales_timeline x
                     where x.person_id = p.id and x.kind = 'email' and x.at > t.at
                       and x.data ->> 'direction' = 'in'
                       and coalesce(x.data ->> 'auto_reply', 'false') <> 'true')
   order by p.id;
   SQL
   wc -l <~/b20-before.txt                         # B20's leads: write the number down
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select count(*) from app.sales_people where lane = 'closed' and tries <> 0"
   # B22 (0149): Meeting scheduled leads whose time differs from their booked meeting; write it down.
   # No `m.confirmed_at` here: that column only exists once 0146 has run (after this release).
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select count(*) from app.sales_people p join lateral (select m.at from app.sales_meetings m where m.person_id = p.id and m.state = 'booked' and m.at > now() order by m.at, m.id limit 1) b on true where p.lane = 'meeting' and p.meeting_at is distinct from b.at"
   # B22 (0149), for information: Meeting scheduled leads whose next action is due before the meeting
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select count(*) from app.sales_people p where p.lane = 'meeting' and p.meeting_at > now() and p.follow_up_on <= (now() at time zone coalesce((select z.name from pg_timezone_names z where z.name = p.time_zone), 'Asia/Kolkata'))::date"
   ```
3. **Release:** `deploy/release.sh <sha>` (no `--contract`: these migrations only add).
   Expect, in its output: `checking deploy/Caddyfile with the pinned Caddy image` before the dump,
   and `deploy/Caddyfile changed: recreating Caddy so it reads the new file` near the end. A line
   `a migration waited too long for a lock ... trying again` is fine: each migration waits at
   most 3 seconds (0145 needs a lock on `app.projects`, so a long open query or an idle
   transaction can cost it a try; the list above says which tables each one locks). Three lock
   failures in one release (on the same migration or on different ones) stop it before anything was replaced,
   with the earlier migrations applied (start single services with `--no-deps` until a release
   succeeds): find the long query
   (`xp exec -T postgres psql -U postgres -d xperienz -c "select pid, now() - xact_start, left(query, 80) from pg_stat_activity where state <> 'idle' order by 2 desc nulls last limit 5"`)
   and run the release again. Postgres breaking a deadlock with a live query counts as one of
   these tries too. Right after the api line it prints `N bulk status entries tagged`, the
   meetings line of `confirm-meetings.sql`, the line of `b20-call-backs.sql`, the line of
   `meeting-scheduled.sql` and `N overdue next actions moved after the meeting` from
   `ms-overdue-next-actions.sql`; if it prints a `WARNING:` line for any of them instead, run the
   command it shows.

   **If you run it again after it stopped** (any failure once the migration started), its dump
   step says `the last release did not finish: this dump keeps every older one`: no local dump is
   pruned, so the one taken before the first try (before any data moved) stays in
   `deploy/backup/local/`. Do not delete it by hand before the next morning's check (step 10).

   **If it prints `FAILED` after the migration** (the api is not healthy, a service does not come
   up, a check through Caddy fails): run the `deploy/rollback.sh <previous>` command it prints, or
   fix the cause and run the release again. **Run no other `xp up` command in between:**
   `deploy/.env` still names the previous release until one succeeds, so `xp up` would start the
   old image for that service. What stays after a rollback: 0144's data moves (the reshuffled
   leads it gave back, the leads it closed, **B20's leads moved back to No response, and the
   closed leads' tries set to 0**) and every other migration. **A rollback undoes none of them;
   only a point-in-time restore to before the release does** (`restore.sh --pitr`, losing
   everything written since). The data fixes ran as soon as the new api was healthy, and
   `rollback.sh` runs them again (a data fix whose migration never ran says `skipped` and
   changes nothing). If the fault is the new Caddyfile, back the
   Caddyfile out **first**, then run `rollback.sh` (section 5, "Backing out a Caddyfile change").
   A rollback is done only when it prints `rollback to <previous> done`; one that stops before
   that must be run again until it does.

   **Once it says done, list the leads of step 2 again, right away:**

   ```bash
   xp exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -f - <deploy/sql/reshuffled-and-worked.sql >~/worked-after.txt
   grep '^PROBLEM' ~/worked-after.txt; tail -n 1 ~/worked-after.txt
   diff ~/worked-before.txt ~/worked-after.txt     # for information only
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select lane from app.sales_statuses where code = 'NC'"
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select person_id from app.sales_timeline where data ->> 'rule' = 'b9_backfill' order by person_id" >~/b20-after.txt
   wc -l <~/b20-after.txt                          # about the number of step 2
   diff ~/b20-before.txt ~/b20-after.txt           # see below
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select count(*) from app.sales_people where lane = 'closed' and tries <> 0"   # 0
   ```

   **B20:** each lead of `b20-before.txt` now has one `b9_backfill` entry and is at No response.
   A line `< <id>` (listed before, not moved) is a lead a rep reached, moved on or closed in the
   minutes between: no fault. A line `> <id>` (moved, not listed before) is a lead the old api
   made a Call back during the release, which the data fix then moved: no fault while there are
   a few. Dozens of `>` lines, or a count far above step 2's, are a fault: stop and tell the
   owner, with the ids. The closed leads' count is 0.

   **B22 (0149, the Meeting scheduled clean-up):** run step 2's first B22 count again: it is now 0
   (with `and m.confirmed_at is not null` added after `m.state = 'booked'`, as 0149 reads it;
   without it, a booking never confirmed may still count).
   The release's line from `deploy/sql/meeting-scheduled.sql` (it runs the same body after the
   api roll, for what the old api wrote meanwhile) ends with `0 meeting times…, 0 next actions…,
   N night-time…`: nothing was left to fix. The N night-time leads are Meeting scheduled leads with
   no booked meeting and a meeting time before 07:00 on the lead's clock (probably an AM/PM slip);
   nothing changed for them. List them (ids only) with the query in 0149's header and send each
   rep their ids to check by hand. What 0149 changed:

   ```bash
   xp exec -T postgres psql -U postgres -d xperienz -qtA -c "select data ->> 'rule', count(*) from app.sales_timeline where data ->> 'rule' in ('meeting_time_from_booking', 'ms_next_action') group by 1"
   ```

   0149 changes data only, so the old release keeps working on it. **A rollback does not undo it**
   (only a point-in-time restore does); each history entry keeps the old value (`from`,
   `was_follow_up_on`). After a rollback the SQL file skips itself if 0149 never ran.

   **Overdue next actions (28 Dec, `deploy/sql/ms-overdue-next-actions.sql`):** its line says
   `N overdue next actions moved after the meeting`: N Meeting scheduled leads with a booked
   meeting ahead had a due next action set before their move to MS; each now has a call on the
   day after the meeting and one `ms_overdue_next_action` history entry keeping the old date
   (`was_follow_up_on`). Next actions a rep set after the move, passed meetings and leads with no
   booking are left alone. Run by hand again, it prints `0 overdue…`. **A rollback does not undo
   it** (`rollback.sh` runs it again; only a point-in-time restore undoes it).

   0144 gives back only the reshuffled leads the new rep has not worked, and clears their mark;
   the worked ones keep it. **Only a `PROBLEM moved back though worked: <lead id> from <rep id>`
   line is a fault** (0144 moved back, with a `moved_back` owner change, a lead that rep had
   worked): stop and tell the owner, with the ids. The last line's second number is then not 0.
   A lead that is only missing from the second list is no fault: a rep closed it or moved it on,
   or the manager reassigned it, in the minutes between. The NC query prints `closed`.
4. **Check Caddy runs the new file and sends the right headers:**

   ```bash
   xp exec -T caddy cat /etc/caddy/Caddyfile | diff - deploy/Caddyfile && echo same     # same
   curl -sI https://<APP_HOST>/sign-in | grep -iE '^(server|via):'                       # nothing
   curl -sI https://<APP_HOST>/sign-in | grep -i '^strict-transport-security'            # one line
   ```

5. **Check `deploy/.env`:** `grep -E '^XP_(IMAGE_TAG|MIGRATE_DB_AHEAD)=' deploy/.env` shows the
   sha and `XP_MIGRATE_DB_AHEAD=0`.
6. **Check the old logs hold no query string or Apollo token.** The recreated Caddy and api
   started new logs; the old containers' files went with them. As the deploy user (the `docker`
   group is enough; `xp` has no `sudo`):

   ```bash
   for c in $(docker ps -aq); do docker logs "$c" 2>&1 | grep -qE '"uri":"[^"]*[?]|"Referer":\["[^"]*[?]|[?&]key=|CallFrom=|apollo/numbers/[A-Za-z0-9]' && docker inspect -f '{{.Name}}' "$c"; done
   ```

   It should print nothing (an error it prints is a check that did not run). For a name it prints,
   recreate that service (`xp up -d --no-deps --force-recreate <service>`). Then the 24-hour
   check: `xp logs --since 24h caddy | grep -c '"uri":"[^"]*?'` stays 0 (also after a release,
   when Caddy answers 502 for a moment).
7. **Subscribe the Meta app to `user_preferences`** (B14: a person who stops marketing messages
   in WhatsApp's own settings is opted out of WhatsApp; the portal handles the field from this
   release on, but Meta sends it only to an app subscribed to it). Meta App Dashboard > the app >
   WhatsApp > Configuration > Webhook fields: subscribe **`user_preferences`**, and keep
   **`messages`** subscribed. Then press **Test** next to `user_preferences`: Meta sends a sample
   event, and the request must be answered 200 (a 403 means `WHATSAPP_APP_SECRET` is not this
   app's secret):

   ```bash
   xp logs --since 5m caddy | grep -F '"uri":"/api/hooks/whatsapp"' | grep -o '"status":[0-9]*'   # "status":200
   ```

   Meta says this field is "gradually being rolled out": if the app does not list
   `user_preferences` yet, tell the owner, and look again later. Until it is there, error 131050
   on a send still opts a lead out (B18).
8. **Rotate the Exotel webhook key** if one was ever set (step 3 of the section above); with
   calling off since 23 Dec this can wait until calling is switched on, but not past it.
9. **(owner) Save `deploy/.env` again** in the team password manager (it now holds
   `XP_IMAGE_TAG=<sha>` and `XP_MIGRATE_DB_AHEAD`), and **(owner) mark the release `:live`:**
   GitHub > Actions > ghcr-cleanup > Run workflow, `live_tag=<sha>` (`dry_run` may stay on: the tag
   moves anyway, nothing is deleted). Check its log says `:live is now :<sha>` for
   `xperienz-api`, `-web`, `-worker` and `-render`. The tag needs the same package access the
   clean-up has (each package grants this repository Admin, section 7). From now on: both after
   every release (`release.sh` prints them).
10. **Next morning:** check that the nightly dump ran. The System page's newest dump is the
   nightly upload (02:45 IST), not the
   pre-release dump: since this release a `--local-only` dump is no longer counted as a backup,
   so a broken bucket upload can no longer hide behind releases. If "No good backup in 26 hours"
   fires, the nightly upload is what is broken (`docs/operations/alerts.md`, "Backups").

After a rollback from now on: `xp up -d --no-deps <service>` for single services while a release
from before this one runs (section 5, "After a rollback").

## One-off: remove Indian landline and customer-care numbers (29 Dec 2026)

For the server operator, once, after the release that carries migration 0153, and only on the
owner's yes. Since that release such numbers are no longer stored (imports, Apollo, adding by
hand); this removes the ones already there. Run outside calling hours (before 09:00 or after
19:00 IST).

1. Back up first: `deploy/backup/backup.sh --local-only`.
2. `xp exec -T api unreachable-tidy --dry-run >~/unreachable-dry.txt`, and read it. It does the
   work and rolls it back: every number matched (with its reason and lead id), the numbers and
   leads before and after, the leads it would delete (no number left and no call, meeting, email
   or WhatsApp) and the leads it would keep although no number is left. The file holds phone
   numbers: keep it on the server and delete it when done.
3. Show the owner the counts. On their yes: `xp exec -T api unreachable-tidy --apply`.
4. A second `--dry-run` must say `numbers matched: 0`. Check the kept leads by hand.

## Rehearsal (what was run locally, and what was not)

Rehearsed on a workstation, with a local S3 server standing in for B2: the postgres image build,
WAL archiving and a base backup, a point-in-time restore drill to a moment between two writes,
the sentinel un-hide drill, `release.sh` and `rollback.sh` against a fake `docker` (self-test),
and `provision.sh --check` in an `ubuntu:24.04` container. **Not run:** `provision.sh` for real
(needs a VM with systemd), certificate issuance, a pull from GHCR, a restore against B2 itself.
The first real deployment is therefore also the first test of those; do the drill the same day.
