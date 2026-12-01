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
LTS, 4 vCPU, 16 GB RAM, 160 GB+ SSD, IPv4** (the container limits add up to about 10 GB; a second
volume for worker scratch is recommended, section 5). Add your SSH public key at purchase, or note
the root password the provider emails.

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
git clone <the private repo url> .     # a deploy key or token with read access
cp deploy/.env.example deploy/.env && chmod 600 deploy/.env
```

**Images from GHCR.** CI (the `publish` job on `main`) pushes
`ghcr.io/viplavxpz/xperienz-{api,web,worker,render,postgres}:<commit sha>` and `:main`, once the
repository variable `REGISTRY` is set to `ghcr.io/viplavxpz` (owner task). The repository is
private, so the packages are too: **(owner)** create a **read-only token** (a GitHub fine-grained
or classic personal access token with only `read:packages`) and log the server in once:

```sh
echo "<token>" | docker login ghcr.io -u viplavxpz --password-stdin
```

(Type the token yourself; it is stored in `~/.docker/config.json`, mode 600. Do not put it in
`deploy/.env`.) Then in `deploy/.env`: `XP_REGISTRY=ghcr.io/viplavxpz/` (trailing slash) and `XP_POSTGRES_TAG=<sha or main>` (CI publishes `:<sha>` and `:main`, never `:latest`). Without a
registry (before CI publishes), use `release.sh <tag> --build`, which builds on the server.

Fill in `deploy/.env` (every key is described in `deploy/.env.example`). Generate each secret
with `openssl rand -hex 32` and **copy the finished file into the team password manager**,
findable by a second person, together with `WALG_LIBSODIUM_KEY` (losing it makes the WAL-G
backups unreadable). `release.sh` refuses placeholders and values shorter than 32 hex characters.

## 4. First start

```sh
alias xp='docker compose -f deploy/docker-compose.yml --env-file deploy/.env'
export XP_IMAGE_TAG=<tag>             # the commit sha CI published, or `main`
xp pull postgres                      # the database image (its own tag, XP_POSTGRES_TAG, default latest)
deploy/release.sh <tag>               # the first release: starts postgres, migrates, starts everything
xp run --rm bootstrap --studio-name "Xperienz" --admin-email you@your-domain.com
```

`release.sh` handles an empty server: it starts the database first (the first start creates the
roles and begins WAL archiving to the backup bucket) and skips nothing else. Check: `xp ps`
shows everything `healthy`, `curl -fsS https://<APP_HOST>/api/health/ready` answers
`{"status":"ok",...}`, and the bootstrap's invitation email arrives. Then set up the backups
(`deploy/backup/README.md` section 1: first base backup, first dump, cron lines) and run a drill
(`deploy/backup/drill.sh`) before inviting anyone.

## 5. Releasing and rolling back

Each release is a commit that passed CI on `main`, identified by its SHA (the image tag).

```sh
cd /opt/xperienz && git pull --ff-only           # the scripts and compose file of that release
deploy/release.sh <sha>                           # about 2 to 5 minutes
deploy/rollback.sh                                # if it misbehaves: back to the previous tag
```

What `release.sh` does, and what it will not do:

1. Refuses a `deploy/.env` that compose rejects or that holds weak secrets (names the keys, never
   the values).
2. Takes a local database dump (`backup.sh --local-only`).
3. Pulls the images for the tag (`--build` builds instead).
4. Runs the migrations. **If this fails, nothing running has been touched** and the old release
   keeps serving.
5. Replaces `api` and waits until it is healthy (at most 90 seconds), then `web`, then the workers,
   `render` and the watchdog, each after the previous is healthy. Postgres and Caddy are not
   restarted (Caddy reloads its configuration).
6. Checks `https://<APP_HOST>/api/health/ready` through Caddy.
7. Appends `{time, tag, previous, migrations}` to `deploy/releases.log`.

If anything fails after the migration, it prints the rollback command. `rollback.sh [<tag>]` goes
back to the previous tag (or the one you name) the same way, without migrating: the old images
run on the new schema because migrations follow expand then contract
(`deploy/backup/README.md` section 5). The exception, a release with a *contract* migration, is
marked by `release.sh <tag> --contract`; `rollback.sh` refuses it and points to a point-in-time
restore (`restore.sh --pitr "<time before the release>"`). Release notes say when a release is a
contract release; it should be rare and always follows a release that stopped using the old shape.

**Changing the database image** (a new WAL-G or Postgres patch release) is separate on purpose,
because it restarts Postgres (a few seconds of errors, then the app reconnects): change the pinned
version in `deploy/postgres.Dockerfile`, let CI publish it, set `XP_POSTGRES_TAG=<sha>` in
`deploy/.env`, take a base backup (`basebackup.sh`), then `xp up -d postgres` in a quiet hour.
Postgres **major** upgrades are a project of their own (dump and restore), not a release.

**Worker scratch disk.** Media processing copies up to 10 GB originals; if the VPS has a second
volume, mount it at `/mnt/scratch`, `chown 10001:10001 /mnt/scratch`, and set
`XP_SCRATCH_HOST_PATH=/mnt/scratch` in `deploy/.env` (never the disk Postgres uses).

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
- **Backup bucket:** private; lifecycle "keep only the last version" (hidden versions deleted
  after 1 day); no CORS rule.
- Retention is **30 days** in both senses: the app deletes the objects of deleted files 30 days
  after deletion, and B2 keeps the hidden version 30 more days. A deleted final is recoverable
  for about 60 days; `drill.sh --unhide-final` rehearses it.

## 7. Owner tasks for deploy and backups

None of these block the build; all block launch.

- **Buy the VPS** (section 1) and give the builder SSH access with the deploy key.
- **Choose the domain**, set the A/AAAA record, set `APP_HOST` and `ACME_EMAIL` (section 2).
- **Backup bucket and key:** create the private B2 bucket and an application key restricted to it
  (`BACKUP_S3_*`), with "keep only the last version" lifecycle.
- **WAL-G key:** run `openssl rand -hex 32` once, store it as `WALG_LIBSODIUM_KEY` **in the team
  password manager together with a copy of `deploy/.env`**, reachable by a second person.
- **Password manager:** make that entry and share it before the first backup runs.
- **GHCR:** set the repository variable `REGISTRY=ghcr.io/viplavxpz`, create the read-only
  `read:packages` token and log the server in (section 3).
- **Alerts and uptime check:** a free healthchecks.io check for `BACKUP_ALERT_URL`, optionally an
  external uptime monitor on `https://<APP_HOST>/api/health/ready` (`docs/operations/alerts.md`).
- **Run the drill** and record the RTO in the launch checklist: `deploy/backup/drill.sh`.

## Rehearsal (what was run locally, and what was not)

Rehearsed on a workstation, with a local S3 server standing in for B2: the postgres image build,
WAL archiving and a base backup, a point-in-time restore drill to a moment between two writes,
the sentinel un-hide drill, `release.sh` and `rollback.sh` against a fake `docker` (self-test),
and `provision.sh --check` in an `ubuntu:24.04` container. **Not run:** `provision.sh` for real
(needs a VM with systemd), certificate issuance, a pull from GHCR, a restore against B2 itself.
The first real deployment is therefore also the first test of those; do the drill the same day.
