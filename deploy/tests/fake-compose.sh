#!/usr/bin/env bash
# A fake `docker` for deploy/tests/release-selftest.sh (set XP_DOCKER to this file). It records
# every call (everything after `compose -f <file> --env-file <file>`) in $FAKE_LOG, with the
# image tag in effect, and fails on demand:
#
#   FAKE_FAIL      a substring: a call whose recorded text contains it exits 1
#   FAKE_UNHEALTHY a service name that never becomes healthy
#
# Nothing here talks to Docker.
set -u

[[ "${1:-}" == "compose" ]] || { echo "fake docker: unexpected call: $*" >&2; exit 2; }
shift
# compose [-p <project>] [-f <file>] [--env-file <file>] <rest...>
while [[ "${1:-}" == "-p" || "${1:-}" == "-f" || "${1:-}" == "--env-file" ]]; do shift 2; done
call="$*"
printf '%s [tag=%s]\n' "$call" "${XP_IMAGE_TAG:-}" >>"${FAKE_LOG:?FAKE_LOG is not set}"

if [[ -n "${FAKE_FAIL:-}" && "$call" == *"$FAKE_FAIL"* ]]; then
	echo "fake docker: failing on demand: $call" >&2
	exit 1
fi

case "${1:-}" in
config)
	if [[ " $* " == *" --services "* ]]; then
		printf '%s\n' postgres migrate api web worker-video worker-general render caddy
	fi
	;;
ps)
	if [[ " $* " == *" -q "* ]]; then
		echo "fakecontainerid"
	else
		svc="${*: -1}"
		if [[ "$svc" == "${FAKE_UNHEALTHY:-}" ]]; then echo "running starting"; else echo "running healthy"; fi
	fi
	;;
esac
exit 0
