#!/usr/bin/env bash
# CI only (GitHub-hosted Ubuntu runners); never run it on a workstation or a server.
#
# On 16 Dec 2026 Docker Hub refused every anonymous pull from GitHub's shared runners
# ("toomanyrequests: too many failed login attempts for username or IP address", "401 incorrect
# username or password" from auth.docker.io), and every job failed. So CI pulls Docker Hub images
# through Google's Docker Hub mirror, mirror.gcr.io: the same images under the same digests.
#
# This script, run as a job's first step:
#   1. gives the runner's Docker daemon mirror.gcr.io as its registry mirror, reloaded with SIGHUP
#      (registry-mirrors is a live-reload option), so the job's service containers keep running.
#      It covers `docker run`, `docker compose` and the daemon's own builder (`docker build`);
#   2. makes Docker Hub's registry, login and download hosts unreachable on the runner
#      (/etc/hosts), so a pull that would still go to Docker Hub fails at once and names the
#      image, instead of quietly depending on Docker Hub again.
# Service containers are pulled before any step runs, so the workflows name them on the mirror
# (mirror.gcr.io/library/postgres:...). BuildKit builders (docker/setup-buildx-action) get the
# same mirror in their buildkitd config, and run on the host network so they see step 2.
set -euo pipefail

mirror="https://mirror.gcr.io"

# GitHub's runners come logged in to Docker Hub. The daemon sends those Docker Hub credentials to
# the mirror too, which refuses them ("unauthorized: authentication failed"), and they are what
# Docker Hub itself refused on 16 Dec. The mirror is anonymous: log out of Docker Hub.
if [[ -f "$HOME/.docker/config.json" ]]; then
	echo "Docker client logins before: $(jq -c '(.auths // {}) | keys' "$HOME/.docker/config.json")"
fi
docker logout >/dev/null 2>&1 || true
docker logout https://index.docker.io/v1/ >/dev/null 2>&1 || true
conf=/etc/docker/daemon.json

current='{}'
if sudo test -s "$conf"; then current="$(sudo cat "$conf")"; fi
tmp="$(mktemp)"
jq --arg m "$mirror" '."registry-mirrors" = [$m]' <<<"$current" >"$tmp"
sudo install -m 0644 "$tmp" "$conf"
rm -f "$tmp"
sudo kill -HUP "$(pidof dockerd)"

for host in docker.io index.docker.io registry-1.docker.io registry.hub.docker.com \
	auth.docker.io production.cloudflare.docker.com; do
	printf '0.0.0.0 %s\n:: %s\n' "$host" "$host" | sudo tee -a /etc/hosts >/dev/null
done

taken=
for _ in $(seq 1 30); do
	if docker info --format '{{json .RegistryConfig.Mirrors}}' | grep -q 'mirror.gcr.io'; then taken=1; break; fi
	sleep 1
done
docker info --format 'docker {{.ServerVersion}}, storage {{.Driver}}, {{json .DriverStatus}}, mirrors {{json .RegistryConfig.Mirrors}}'
[[ -n "$taken" ]] || { echo "the Docker daemon did not take the registry mirror; see $conf" >&2; exit 1; }

# Proof: a Docker Hub name pulls although Docker Hub is unreachable, so it came from the mirror.
if ! docker pull -q hello-world:latest; then
	echo "a Docker Hub image did not come through $mirror; the daemon's log:" >&2
	sudo journalctl -u docker --no-pager -n 80 >&2 || true
	exit 1
fi
docker rmi -f hello-world:latest >/dev/null
echo "Docker Hub pulls go through $mirror; Docker Hub itself is blocked on this runner."
