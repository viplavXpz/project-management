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
# Optional low disk priority for the media containers: only when XP_IO_WEIGHT=1 in deploy/.env (after
# the preflight in docs/operations/deploy.md); a kernel without cgroup io.weight would not start them.
if [[ "$(grep -E '^XP_IO_WEIGHT=' "$env_file" 2>/dev/null | tail -n 1 | cut -d= -f2- | tr -d ' "')" == 1 ]]; then
	compose=("$docker_bin" compose -f "$deploy/docker-compose.yml" -f "$deploy/docker-compose.ioweight.yml" --env-file "$env_file")
fi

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
	for k in POSTGRES_PASSWORD APP_DB_PASSWORD MIGRATOR_DB_PASSWORD WORKER_DB_PASSWORD NOTIFIER_DB_PASSWORD WATCHDOG_DB_PASSWORD OTP_HMAC_SECRET RENDER_SECRET NOTIFY_UNSUBSCRIBE_SECRET; do
		v="$(setting "$k")"
		[[ "$v" =~ ^[0-9a-fA-F]{32,}$ ]] || bad+=("$k")
	done
	# Object-storage and backup-bucket keys come from the provider (not hex): they must be set and
	# not a placeholder.
	for k in STORAGE_ACCESS_KEY_ID STORAGE_SECRET_ACCESS_KEY BACKUP_S3_ACCESS_KEY_ID BACKUP_S3_SECRET_ACCESS_KEY; do
		v="$(setting "$k")"
		if [[ -z "$v" || "${#v}" -lt 8 || "$v" =~ ^(change-?me|changeme|example|placeholder|xxx+|your[_-]) ]]; then bad+=("$k"); fi
	done
	# The WAL-G key is exactly 32 bytes, as 64 hex characters.
	v="$(setting WALG_LIBSODIUM_KEY)"
	[[ "$v" =~ ^[0-9a-fA-F]{64}$ ]] || bad+=("WALG_LIBSODIUM_KEY(64 hex)")
	# Images from a registry: the database image needs its own explicit tag (CI publishes :<sha>
	# and :main, never :latest), or the first start pulls an image that does not exist.
	if [[ -n "$(setting XP_REGISTRY)" ]]; then
		v="$(setting XP_POSTGRES_TAG)"
		[[ -n "$v" && "$v" != latest ]] || bad+=("XP_POSTGRES_TAG(main or a sha, with XP_REGISTRY)")
	fi
	if ((${#bad[@]} > 0)); then
		echo "release: these settings in deploy/.env are empty, placeholders or too short (secrets: 32+ hex characters): ${bad[*]}" >&2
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

# Services of this stack that exist in the compose file (an older stack may lack the notifier or the watchdog).
# The whole list is read first: piping Compose straight into `grep -q`, which stops at its match,
# broke Compose's pipe and, under `set -o pipefail`, made a present service read as missing (9 Dec
# 2026: a release left the notifier stopped).
has_service() {
	local services
	services="$("${compose[@]}" config --services 2>/dev/null)" || return 1
	grep -qx -- "$1" <<<"$services"
}

# Check the public address through Caddy (the path real users take): /api/health/ready must answer.
# $1 names the step in the log. Fails (non-zero) after the retries.
probe_site() {
	local host
	host="$(setting APP_HOST)"
	[[ -n "$host" ]] || { echo "release: APP_HOST is not set in deploy/.env" >&2; return 1; }
	say "checking https://$host/api/health/ready through Caddy ($1)"
	"${XP_CURL:-curl}" -fsS --retry 6 --retry-delay 5 --retry-connrefused --max-time 15 -o /dev/null "https://$host/api/health/ready"
}

# A replaced container takes its log with it (json-file driver), so roll_services saves the api's
# and the workers' to deploy/logs/<utc>-<service>.log.gz first. Kept XP_LOG_KEEP_DAYS days (14) and
# at most XP_LOG_KEEP_MB (500) together, oldest removed first. A failure only warns: a release is
# never held up by its log copy.
save_logs() {
	local svc="$1" dir="$deploy/logs" file max_kb files
	# Nothing to save before the service's first start.
	[[ -n "$("${compose[@]}" ps -a -q "$svc" 2>/dev/null)" ]] || return 0
	file="$dir/$(date -u +%Y%m%dT%H%M%SZ)-$svc.log.gz"
	if ! (
		umask 077
		mkdir -p "$dir" && "${compose[@]}" logs --no-color --timestamps "$svc" </dev/null | gzip >"$file"
	); then
		echo "WARNING: the $svc log was not saved; the old one goes with its container." >&2
	fi
	find "$dir" -name '*.log.gz' -type f -mtime "+${XP_LOG_KEEP_DAYS:-14}" -delete 2>/dev/null || true
	max_kb=$((${XP_LOG_KEEP_MB:-500} * 1024))
	# The names start with the time, so they sort oldest first. The newest always stays.
	files=("$dir"/*.log.gz)
	while ((${#files[@]} > 1)) && (($(du -sk "$dir" | cut -f1) > max_kb)); do
		rm -f "${files[0]}"
		files=("${files[@]:1}")
	done
}

# Replace the app services one at a time, each after the previous is healthy, then check the
# public address through Caddy. Expects XP_IMAGE_TAG exported.
#
# OPS-7: the api is probed through Caddy RIGHT AFTER it was rolled, before anything else is
# touched. An image that is "healthy" for Docker but broken for users (502 through Caddy) then
# stops the release after one service, not after all of them.
roll_services() {
	local svc
	save_logs api
	"${compose[@]}" up -d --no-deps api
	wait_healthy api
	# What has to happen between the new api and the new notifier (the caller's, when it has any).
	if declare -F after_api_roll >/dev/null; then after_api_roll; fi
	# On the very first deploy Caddy is not running yet: it starts at the end, and the final check
	# below covers it.
	if [[ -n "$("${compose[@]}" ps -q caddy 2>/dev/null)" ]]; then
		probe_site "right after the api was replaced" || {
			echo "release: the api answers inside Docker but not through Caddy after the roll; web and the workers were NOT touched. Roll back with deploy/rollback.sh." >&2
			return 1
		}
	fi
	# notifier and watchdog run the api image: they roll with it. The notifier first: release.sh
	# stopped the old one, and messages wait for it.
	for svc in notifier web worker-video worker-general render watchdog; do
		if [[ "$svc" == "notifier" || "$svc" == "watchdog" ]] && ! has_service "$svc"; then continue; fi
		if [[ "$svc" == worker-* ]]; then save_logs "$svc"; fi
		"${compose[@]}" up -d --no-deps "$svc"
		wait_healthy "$svc"
	done
	apply_caddyfile
	probe_site "all services replaced"
}

# Round 2, 6.2: the Caddyfile is a single-file bind mount, so after `git pull` (which writes a new
# file) a running Caddy still sees the OLD one, and `caddy reload` inside it reloads the old one.
#
# validate_caddyfile: checks deploy/Caddyfile with the pinned Caddy image of the compose file, in
# a throwaway container with the caddy service's settings (APP_HOST, ACME_EMAIL...). Nothing
# running is touched. Fails, with Caddy's message, when Caddy would refuse it. Once per run.
caddyfile_checked=false
validate_caddyfile() {
	$caddyfile_checked && return 0
	[[ -f "$deploy/Caddyfile" ]] || { echo "release: $deploy/Caddyfile does not exist" >&2; return 1; }
	local email host
	email="$(setting ACME_EMAIL)"
	host="$(setting APP_HOST)"
	# The caddy service's start command refuses an empty ACME_EMAIL for a real host, and fills in
	# a placeholder on localhost. `validate` bypasses that command: the same rule here.
	if [[ -z "$email" ]]; then
		case "$host" in
		localhost | *.localhost | 127.0.0.1 | ::1) email=acme-contact-not-set@localhost.invalid ;;
		*)
			echo "release: ACME_EMAIL is empty in deploy/.env, and Caddy does not start without it for APP_HOST=$host" >&2
			return 1
			;;
		esac
	fi
	say "checking deploy/Caddyfile with the pinned Caddy image"
	if ! "${compose[@]}" run --rm --no-deps -T -e "ACME_EMAIL=$email" \
		--entrypoint caddy caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile </dev/null >/dev/null; then
		echo "release: Caddy refuses deploy/Caddyfile (its message is above); the running Caddy keeps its configuration." >&2
		return 1
	fi
	caddyfile_checked=true
}

# apply_caddyfile: starts Caddy, and recreates it when the file it runs with is not
# deploy/Caddyfile (the site is away for a second or two). A Caddy that runs the same file is
# left alone (`up -d` still recreates it when its compose settings changed).
apply_caddyfile() {
	local running
	if [[ -z "$("${compose[@]}" ps -q caddy 2>/dev/null)" ]]; then
		validate_caddyfile || return 1
		"${compose[@]}" up -d --no-deps caddy
		return
	fi
	running="$("${compose[@]}" exec -T caddy cat /etc/caddy/Caddyfile </dev/null 2>/dev/null)" || running=""
	if [[ "$running" == "$(cat "$deploy/Caddyfile")" ]]; then
		"${compose[@]}" up -d --no-deps caddy
		return
	fi
	validate_caddyfile || return 1
	say "deploy/Caddyfile changed: recreating Caddy so it reads the new file"
	"${compose[@]}" up -d --no-deps --force-recreate caddy
	wait_healthy caddy
	running="$("${compose[@]}" exec -T caddy cat /etc/caddy/Caddyfile </dev/null 2>/dev/null)" || running=""
	if [[ "$running" != "$(cat "$deploy/Caddyfile")" ]]; then
		echo "release: Caddy still does not run deploy/Caddyfile after it was recreated: xp up -d --no-deps --force-recreate caddy" >&2
		return 1
	fi
}

# releases.log has one line per event (Plan 8 H8; fix round C-2):
#   <utc> tag=<t> previous=<p> migrations=expand|contract action=release-started   before migrating
#   <utc> tag=<t> previous=<p> migrations=expand|contract action=release           release done
#   <utc> tag=<t> previous=<p> migrations=expand action=rollback from=<f>          rollback done
# `previous` is always the release that ran before <t> was first released, so a second
# rollback.sh goes further back, never forward.

# The last finished release or rollback line (not a release-started line), or nothing.
last_release() { [[ -s "$releases_log" ]] && grep -E ' action=(release|rollback)( |$)' "$releases_log" | tail -n 1 || true; }
# The very last line of releases.log, whatever it records, or nothing.
last_line() { [[ -s "$releases_log" ]] && tail -n 1 "$releases_log" || true; }
# The last `action=release` line of tag $1, or nothing.
release_line_of() { [[ -s "$releases_log" ]] && grep -F " tag=$1 " "$releases_log" | grep -E ' action=release( |$)' | tail -n 1 || true; }

# The tags of contract migrations recorded after the last release of tag $1 (release-started lines
# count: a contract migration that ran and then failed changed the schema all the same). Prints
# them space-separated; prints "unknown" when $1 was never released here.
contract_after() {
	[[ -s "$releases_log" ]] || { echo unknown; return; }
	awk -v t=" tag=$1 " '
		{ line[NR] = $0 }
		index($0, t) && $0 ~ / action=release( |$)/ { start = NR }
		END {
			if (!start) { print "unknown"; exit }
			out = ""
			for (i = start + 1; i <= NR; i++)
				if (line[i] ~ / migrations=contract( |$)/) {
					tag = line[i]; sub(/.* tag=/, "", tag); sub(/ .*/, "", tag)
					if (index(" " out " ", " " tag " ") == 0) out = out (out == "" ? "" : " ") tag
				}
			print out
		}' "$releases_log"
}

# Record in deploy/.env which release runs (fix round C-1): restore.sh, drill.sh and a plain
# `docker compose ... up -d` then start that release, never :latest. Replaces the line in place
# (the file keeps its mode); the tag was validated by the caller.
persist_tag() {
	local tag="$1"
	if grep -q '^XP_IMAGE_TAG=' "$env_file"; then
		sed -i "s/^XP_IMAGE_TAG=.*/XP_IMAGE_TAG=$tag/" "$env_file"
	else
		printf '\n# Written by release.sh and rollback.sh: the release this server runs.\nXP_IMAGE_TAG=%s\n' "$tag" >>"$env_file"
	fi
}

# Round 2, 6.4: XP_MIGRATE_DB_AHEAD in deploy/.env (0 or 1). 1 when the database may hold
# migrations newer than XP_IMAGE_TAG (after a rollback, or a release that failed after migrating),
# so `xp up -d <service>`, whose `migrate` runs first, does not refuse it. 0 after a release.
persist_db_ahead() {
	local v="$1"
	if grep -q '^XP_MIGRATE_DB_AHEAD=' "$env_file"; then
		sed -i "s/^XP_MIGRATE_DB_AHEAD=.*/XP_MIGRATE_DB_AHEAD=$v/" "$env_file"
	else
		printf '\n# Written by release.sh, rollback.sh and restore.sh: 1 when the database may be ahead of XP_IMAGE_TAG.\nXP_MIGRATE_DB_AHEAD=%s\n' "$v" >>"$env_file"
	fi
}
# The value of key=... on a releases.log line.
field() { local l="$1" k="$2"; sed -n "s/.*[ ]$k=\\([^ ]*\\).*/\\1/p" <<<"$l"; }

# The tag of the most recent release or rollback in releases.log that is NOT tag $1 (the image
# a rollback would need), or nothing. Releasing the same tag twice must not make it its own
# "previous": the real rollback image would then be pruned.
last_other_release() {
	[[ -s "$releases_log" ]] || return 0
	grep -E ' action=(release|rollback)( |$)' "$releases_log" | grep -o ' tag=[^ ]*' | cut -d= -f2 | grep -vxF -- "$1" | tail -n 1 || true
}

# Disk: keep at most the images of the release that runs ($1) and of the last different one ($2),
# small-server plan S3. With no known $2 nothing is removed: a rollback target must never be
# guessed. Removes every other tag of xperienz-api, -web, -worker and -render (the database image
# has its own deliberate tag and is never touched here, nor is any other project's image). An
# image a container still uses is refused by Docker and kept. A failure here never fails a
# release: the disk alert is the backstop.
prune_old_images() {
	local keep_a="$1" keep_b="${2:-}" ref repo tag name
	[[ -n "$keep_b" ]] || { say "no earlier release on record: no old images removed"; return 0; }
	while IFS= read -r ref; do
		[[ -n "$ref" ]] || continue
		repo="${ref%:*}"
		tag="${ref##*:}"
		name="${repo##*/}"
		case "$name" in xperienz-api | xperienz-web | xperienz-worker | xperienz-render) ;; *) continue ;; esac
		[[ "$tag" == "$keep_a" || "$tag" == "$keep_b" || "$tag" == "<none>" ]] && continue
		say "removing the old image $ref"
		"$docker_bin" image rm "$ref" >/dev/null 2>&1 || true
	done < <("$docker_bin" image ls --format '{{.Repository}}:{{.Tag}}' 2>/dev/null || true)
}
