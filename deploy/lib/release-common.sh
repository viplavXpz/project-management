#!/usr/bin/env bash
# Shared by deploy/release.sh and deploy/rollback.sh (Plan 8 H8, D18). Sourced, never run.
#
# XP_DOCKER (default: docker) is the command used for every docker call; the self-test
# (deploy/tests/release-selftest.sh) points it at a fake that records the calls.
# XP_WAIT_MAX (seconds, default 90) and XP_WAIT_STEP (default 3) bound the health waits.

# Expects: $deploy (the deploy directory: docker-compose.yml, .env, releases.log, backup/).
deploy="${deploy:?the caller sets deploy}"
env_file="$deploy/.env"
releases_log="$deploy/releases.log"
docker_bin="${XP_DOCKER:-docker}"
compose=("$docker_bin" compose -f "$deploy/docker-compose.yml" --env-file "$env_file")

say() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*"; }

# The value of KEY in deploy/.env (last assignment; quotes removed). Never printed by this file.
setting() {
	local v
	v="$(grep -E "^$1=" "$env_file" 2>/dev/null | tail -n 1 | cut -d= -f2- | sed -e 's/^ *//' -e 's/ *$//' -e 's/^"\(.*\)"$/\1/')" || true
	printf '%s' "${v:-${2:-}}"
}

# Refuse to release with a .env that compose rejects, or with weak or placeholder secrets
# (O3-7): every password and key must be at least 32 hex characters (openssl rand -hex 32).
# Prints key names only, never values.
check_env() {
	[[ -f "$env_file" ]] || { echo "release: $env_file does not exist" >&2; return 1; }
	if ! "${compose[@]}" config -q >/dev/null 2>"${TMPDIR:-/tmp}/xp-config-err.$$"; then
		# compose names the missing variable; show that (it never prints values).
		echo "release: docker compose rejects deploy/.env:" >&2
		sed -e 's/^/  /' "${TMPDIR:-/tmp}/xp-config-err.$$" >&2
		rm -f "${TMPDIR:-/tmp}/xp-config-err.$$"
		return 1
	fi
	rm -f "${TMPDIR:-/tmp}/xp-config-err.$$"
	local bad=() k v
	for k in POSTGRES_PASSWORD APP_DB_PASSWORD MIGRATOR_DB_PASSWORD WORKER_DB_PASSWORD OTP_HMAC_SECRET RENDER_SECRET; do
		v="$(setting "$k")"
		[[ "$v" =~ ^[0-9a-fA-F]{32,}$ ]] || bad+=("$k")
	done
	# The WAL-G key is exactly 32 bytes, as 64 hex characters.
	v="$(setting WALG_LIBSODIUM_KEY)"
	[[ "$v" =~ ^[0-9a-fA-F]{64}$ ]] || bad+=("WALG_LIBSODIUM_KEY(64 hex)")
	if ((${#bad[@]} > 0)); then
		echo "release: these settings in deploy/.env are empty, placeholders or shorter than 32 hex characters: ${bad[*]}" >&2
		echo "         generate each with: openssl rand -hex 32" >&2
		return 1
	fi
}

# Wait until service $1 is running (and healthy, when it has a health check): at most
# XP_WAIT_MAX seconds.
wait_healthy() {
	local svc="$1" waited=0 max="${XP_WAIT_MAX:-90}" step="${XP_WAIT_STEP:-3}" out state health
	while :; do
		out="$("${compose[@]}" ps --format '{{.State}} {{.Health}}' "$svc" 2>/dev/null | head -n 1)" || out=""
		state="${out%% *}"
		health=""
		[[ "$out" == *" "* ]] && health="${out#* }"
		if [[ "$state" == "running" && ( "$health" == "healthy" || -z "$health" ) ]]; then
			say "$svc is up${health:+ ($health)}"
			return 0
		fi
		if ((waited >= max)); then
			echo "release: $svc is not healthy after ${max}s (state: ${state:-unknown}, health: ${health:-none})" >&2
			return 1
		fi
		sleep "$step"
		waited=$((waited + step))
	done
}

# Services of this stack that exist in the compose file (the watchdog arrives with H7).
has_service() { "${compose[@]}" config --services 2>/dev/null | grep -qx "$1"; }

# Replace the app services one at a time, each after the previous is healthy, then check the
# public address through Caddy. Expects XP_IMAGE_TAG exported.
roll_services() {
	local svc
	"${compose[@]}" up -d --no-deps api
	wait_healthy api
	"${compose[@]}" up -d --no-deps web
	wait_healthy web
	for svc in worker-video worker-general render watchdog; do
		if [[ "$svc" == "watchdog" ]] && ! has_service watchdog; then continue; fi
		"${compose[@]}" up -d --no-deps "$svc"
		wait_healthy "$svc"
	done
	# Caddy is only recreated when its own configuration changed; a new Caddyfile is reloaded.
	"${compose[@]}" up -d --no-deps caddy
	"${compose[@]}" exec -T caddy caddy reload --config /etc/caddy/Caddyfile </dev/null >/dev/null 2>&1 || true
	local host
	host="$(setting APP_HOST)"
	[[ -n "$host" ]] || { echo "release: APP_HOST is not set in deploy/.env" >&2; return 1; }
	say "checking https://$host/api/health/ready through Caddy"
	"${XP_CURL:-curl}" -fsS --retry 6 --retry-delay 5 --retry-connrefused --max-time 15 -o /dev/null "https://$host/api/health/ready"
}

# The last line of releases.log, or nothing.
last_release() { [[ -s "$releases_log" ]] && tail -n 1 "$releases_log" || true; }
# The value of key=... on a releases.log line.
field() { local l="$1" k="$2"; sed -n "s/.*[ ]$k=\\([^ ]*\\).*/\\1/p" <<<"$l"; }
