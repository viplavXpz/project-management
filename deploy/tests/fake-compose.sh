#!/usr/bin/env bash
# A fake `docker` for deploy/tests/release-selftest.sh and `drill.sh --selftest` (set XP_DOCKER to
# this file). It records every call in $FAKE_LOG, with the image tags in effect: a compose call as
# everything after `compose [-p <project>] [-f <file>] [--env-file <file>]`, any other docker call
# (`docker run ...`) as `docker <args>`. It fails and answers on demand:
#
#   FAKE_FAIL        a substring: a call whose recorded text contains it exits 1
#   FAKE_FAIL_STATUS the exit status of such a call instead of 1
#   FAKE_FAIL_TIMES  only the first N calls that contain FAKE_FAIL fail; later ones succeed
#   FAKE_CADDY_STALE   set: Caddy keeps the old Caddyfile even when recreated. Otherwise `exec -T
#                      caddy cat /etc/caddy/Caddyfile` prints an old file until `--force-recreate
#                      caddy` was recorded, then deploy/Caddyfile of $XP_DEPLOY_DIR
#   FAKE_CADDY_CURRENT set: Caddy already runs deploy/Caddyfile
#   FAKE_UNHEALTHY   a service name that never becomes healthy
#   FAKE_NO_POSTGRES set: `ps -q postgres` prints nothing until an `up -d postgres` was recorded
#   FAKE_NO_START    set: `docker start` fails
#   FAKE_ANSWERS     a file of `substring<TAB>output` lines: a call containing the substring prints
#                    the output (printf %b, so \n works). When several lines share a substring the
#                    Nth call that matches gets the Nth line (the last line repeats): a sequence.
#
# Nothing here talks to Docker.
set -u

log="${FAKE_LOG:?FAKE_LOG is not set}"
io=""
if [[ "${1:-}" == "compose" ]]; then
	shift
	[[ " $* " == *"docker-compose.ioweight.yml "* ]] && io=" [io]"
	while [[ "${1:-}" == "-p" || "${1:-}" == "-f" || "${1:-}" == "--env-file" ]]; do shift 2; done
	call="$*"
	kind=compose
else
	call="docker $*"
	kind=docker
fi
# How often this call was made before (for FAKE_ANSWERS sequences), counted before recording it.
printf '%s [tag=%s pgtag=%s ahead=%s]%s\n' "$call" "${XP_IMAGE_TAG:-}" "${XP_POSTGRES_TAG:-}" "${XP_MIGRATE_DB_AHEAD:-}" "$io" >>"$log"

if [[ -n "${FAKE_FAIL:-}" && "$call" == *"$FAKE_FAIL"* ]]; then
	if [[ -z "${FAKE_FAIL_TIMES:-}" ]] || (($(grep -c -F -- "$FAKE_FAIL" "$log") <= FAKE_FAIL_TIMES)); then
		echo "fake docker: failing on demand: $call" >&2
		exit "${FAKE_FAIL_STATUS:-1}"
	fi
fi

if [[ -n "${FAKE_NO_START:-}" && "$call" == "docker start "* ]]; then exit 1; fi

if [[ -n "${FAKE_ANSWERS:-}" && -s "${FAKE_ANSWERS}" ]]; then
	pattern=""
	outputs=()
	while IFS=$'\t' read -r p o; do
		[[ -n "$p" ]] || continue
		if [[ -z "$pattern" && "$call" == *"$p"* ]]; then pattern="$p"; fi
		[[ "$p" == "$pattern" ]] && outputs+=("$o")
	done <"$FAKE_ANSWERS"
	if [[ -n "$pattern" ]]; then
		n="$(grep -c -F -- "$pattern" "$log")"
		i=$((n - 1))
		((i < ${#outputs[@]})) || i=$((${#outputs[@]} - 1))
		printf '%b\n' "${outputs[$i]}"
		exit 0
	fi
fi

[[ "$kind" == compose ]] || exit 0
case "${1:-}" in
exec)
	if [[ "$*" == "exec -T caddy cat /etc/caddy/Caddyfile" ]]; then
		if [[ -n "${FAKE_CADDY_CURRENT:-}" ]] ||
			{ [[ -z "${FAKE_CADDY_STALE:-}" ]] && grep -q -- '^up -d --no-deps --force-recreate caddy' "$log"; }; then
			cat "$XP_DEPLOY_DIR/Caddyfile"
		else
			echo "# the Caddyfile Caddy started with"
		fi
	fi
	;;
start)
	# As Compose does: `start` wants the containers of what the service depends on too, and nothing in
	# these scripts leaves a migrate container behind (`run --rm`, `up --no-deps`).
	if ! grep -qE '^up [^[]*migrate' "$log"; then
		echo 'service "migrate" has no container to start' >&2
		exit 1
	fi
	;;
config)
	if [[ " $* " == *" --services "* ]]; then
		if [[ -n "${FAKE_SLOW_SERVICES:-}" ]]; then
			# Like real Compose on a busy server: the names arrive one by one, so a reader that stops at
			# its match (grep -q) has closed the pipe while names are still being written.
			for name in postgres notifier watchdog migrate api web worker-video worker-general render caddy; do
				printf '%s\n' "$name" || exit 141
				sleep 0.05
			done
		else
			printf '%s\n' postgres migrate api web worker-video worker-general render notifier watchdog caddy
		fi
	fi
	;;
logs)
	echo "a line of the old ${*: -1} log"
	;;
ps)
	if [[ " $* " == *" -q "* ]]; then
		if [[ -n "${FAKE_NO_POSTGRES:-}" && "${*: -1}" == postgres ]] && ! grep -q '^up -d postgres' "$log"; then
			:
		else
			echo "fakecontainerid"
		fi
	else
		svc="${*: -1}"
		if [[ "$svc" == "${FAKE_UNHEALTHY:-}" ]]; then echo "running starting"; else echo "running healthy"; fi
	fi
	;;
esac
exit 0
