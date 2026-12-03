#!/usr/bin/env bash
# A fake `docker` for deploy/tests/release-selftest.sh and `drill.sh --selftest` (set XP_DOCKER to
# this file). It records every call in $FAKE_LOG, with the image tags in effect: a compose call as
# everything after `compose [-p <project>] [-f <file>] [--env-file <file>]`, any other docker call
# (`docker run ...`) as `docker <args>`. It fails and answers on demand:
#
#   FAKE_FAIL        a substring: a call whose recorded text contains it exits 1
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
printf '%s [tag=%s pgtag=%s]%s\n' "$call" "${XP_IMAGE_TAG:-}" "${XP_POSTGRES_TAG:-}" "$io" >>"$log"

if [[ -n "${FAKE_FAIL:-}" && "$call" == *"$FAKE_FAIL"* ]]; then
	echo "fake docker: failing on demand: $call" >&2
	exit 1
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
		printf '%s\n' postgres migrate api web worker-video worker-general render notifier watchdog caddy
	fi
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
