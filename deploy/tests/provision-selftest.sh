#!/usr/bin/env bash
# Self-test of deploy/vps/provision.sh's Docker step (OPS-1) in a throwaway ubuntu:24.04 container.
# Needs Docker and network access (it reads Docker's apt repository). Nothing on this machine changes.
#
#   deploy/tests/provision-selftest.sh
#
# Case 1: the lists are stale (the repository was only just added): docker_apply must refresh them
#         itself and find a docker-ce 28.x version (the bug: `apt-cache madison` came back empty
#         and, under `set -e` + pipefail, the script exited without a word).
# Case 2: `apt-get update` fails: docker_apply must say so on stderr and exit non-zero.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
vps="$(cd "$here/../vps" && pwd)"
dk="${XP_DOCKER:-docker}"
MSYS_NO_PATHCONV=1 "$dk" run --rm -v "$vps:/vps:ro" -v "$here/provision-selftest-inner.sh:/inner.sh:ro" ubuntu:24.04 bash /inner.sh
