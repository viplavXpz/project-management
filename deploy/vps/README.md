# VPS provisioning (Ubuntu 24.04 LTS)

`provision.sh` prepares a fresh server for the Xperienz stack. It is idempotent (every step
checks first) and changes nothing outside the server's own configuration. The full walk-through,
including DNS, TLS and the first release, is `docs/operations/deploy.md`.

```sh
sudo bash provision.sh --authorized-key-file ~/xp_deploy.pub --check   # list what would change (exit 1 if anything)
sudo bash provision.sh --authorized-key-file ~/xp_deploy.pub           # do it
```

| Flag | Default | |
|---|---|---|
| `--authorized-key-file FILE` | required | SSH public key(s) for the deploy user. Root and password login are turned off, so this must be right: log in as the deploy user in a second terminal before closing the first |
| `--deploy-user NAME` | `xp` | the unprivileged user that runs deployments (added to `docker`) |
| `--ssh-port N` | `22` | SSH port; also used by the firewall and fail2ban |
| `--swap SIZE` | `4G` | swap file (`0` = none); skipped if the machine already has swap. The host keeps this swap; the containers keep none (their memory limits equal their swap limits) |
| `--auto-reboot HH:MM` | off | reboot at that server time (UTC) when updates need it; without it the server never reboots by itself |
| `--docker-major N` | `28` | Docker Engine major version to install and hold |
| `--check` | | print what would change; exit 0 if nothing, 1 if something |

What it sets up:

- the deploy user, key-only SSH (`10-xperienz.conf` in `sshd_config.d`: no passwords, no root, only
  that user, 3 tries), validated with `sshd -t` before it is applied;
- `ufw`: deny incoming, allow outgoing, allow SSH (rate-limited), 80/tcp, 443/tcp, 443/udp;
- `fail2ban` for sshd, `chrony` for the clock, a 500 MB cap on the journal;
- `unattended-upgrades` for security updates only (`unattended-upgrades.conf`), automatic reboot
  off unless `--auto-reboot`;
- Docker Engine and the compose plugin from Docker's apt repository, pinned to the major version
  and put on hold (`apt-mark hold`), with `daemon.json` (10 MB x 5 log rotation, `live-restore`);
- the swap file and `/opt/xperienz` owned by the deploy user.

The target server is one machine with 2 vCPU, 8 GB RAM and an 80 GB SSD. Its container limits,
CPU priorities and disk budget are in `docs/operations/deploy.md` section 1. Never build images
on it: `release.sh` pulls what CI published.

**Docker bypasses ufw.** Docker writes its own firewall rules for published ports, so a service
that publishes a port is reachable from the internet whatever `ufw` says. The compose file
therefore publishes only Caddy's ports (80, 443/tcp, 443/udp), and `scripts/check-compose.ps1`
fails CI if any other service gets a `ports:` entry. Never add one "just to look" on the server.

Being in the `docker` group is root-equivalent: keep that user's key private and its server
account for deployments only.

CI runs `shellcheck` on this script. `--check` can be tried anywhere with Docker:
`docker run --rm -v "$PWD/deploy/vps:/vps:ro" -v "$HOME/xp_deploy.pub:/k.pub:ro" ubuntu:24.04 bash /vps/provision.sh --authorized-key-file /k.pub --check`
(it lists everything as "would", exit 1; `--check` never changes anything, not even `apt-get update`).
`deploy/tests/provision-selftest.sh` runs the Docker step's package logic (refresh the lists, find
the pinned version, fail with a message when apt fails) in an `ubuntu:24.04` container. The real run
needs a VM with systemd; the first real run on a new server is the test, and it now stops with a
message, never silently, when a step fails.
