#!/usr/bin/env bash
# Runs INSIDE the container (see provision-selftest.sh).
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends ca-certificates curl gnupg >/dev/null

docker_key="/etc/apt/keyrings/docker.asc"
install -m 0755 -d /etc/apt/keyrings
curl -fsSL https://download.docker.com/linux/ubuntu/gpg -o "$docker_key"
chmod a+r "$docker_key"
cat >/etc/apt/sources.list.d/docker.sources <<SRC
Types: deb
URIs: https://download.docker.com/linux/ubuntu
Suites: noble
Components: stable
Architectures: $(dpkg --print-architecture)
Signed-By: $docker_key
SRC

# The functions under test, cut out of the real script (they read these through eval).
# shellcheck disable=SC2034
docker_major=28
# shellcheck disable=SC2034
docker_pkgs=(docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin)
eval "$(sed -n '/^apt_updated=false/,/^# --- Packages/p' /vps/provision.sh | sed '$d')"
eval "$(sed -n '/^docker_apply() {/,/^}/p' /vps/provision.sh)"
# Do not install Docker for real: record what would be installed.
apt_install() { echo "WOULD INSTALL: $*" >/tmp/installed; }

fails=0
# Case 1: stale lists (the new repository has never been fetched).
if [[ -n "$(apt-cache madison docker-ce 2>/dev/null)" ]]; then
	echo "FAIL setup: madison already knows docker-ce before any update"
	exit 1
fi
if (docker_apply); then :; else echo "FAIL provision_refreshes_apt_before_madison: docker_apply failed"; fails=$((fails + 1)); fi
if grep -q "docker-ce=5:28\." /tmp/installed 2>/dev/null; then
	echo "ok   provision_refreshes_apt_before_madison ($(cut -c1-60 /tmp/installed))"
else
	echo "FAIL provision_refreshes_apt_before_madison: nothing installed: $(cat /tmp/installed 2>/dev/null)"
	fails=$((fails + 1))
fi

# Case 2: apt-get update fails: loud, non-zero.
rm -f /tmp/installed
# shellcheck disable=SC2034
apt_updated=false
fakebin="$(mktemp -d)"
printf '#!/bin/sh\nexit 100\n' >"$fakebin/apt-get"
chmod +x "$fakebin/apt-get"
set +e
out="$(PATH="$fakebin:$PATH" bash -c "$(declare -f apt_update apt_install docker_apply); docker_major=28; docker_pkgs=(docker-ce); set -euo pipefail; apt_updated=false; docker_apply" 2>&1)"
status=$?
set -e
if ((status != 0)) && grep -q "apt-get update failed" <<<"$out" && [[ ! -e /tmp/installed ]]; then
	echo "ok   provision_fails_loudly_when_apt_update_fails"
else
	echo "FAIL provision_fails_loudly_when_apt_update_fails: status=$status out=$out"
	fails=$((fails + 1))
fi
echo "provision-selftest: $fails failed"
((fails == 0))
