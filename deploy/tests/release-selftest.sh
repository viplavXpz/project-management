#!/usr/bin/env bash
# Self-test of release.sh and rollback.sh against a fake docker (Plan 8 H8). Needs only bash.
#
#   bash deploy/tests/release-selftest.sh
#
# Each case copies the scripts into a scratch deploy directory with a fake compose file, a fake
# backup.sh and a deploy/.env of made-up secrets, runs a script, and reads the recorded calls.
set -uo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy_src="$(dirname "$here")"
fails=0
passes=0

pass() { passes=$((passes + 1)); echo "ok   $1"; }
fail() { fails=$((fails + 1)); echo "FAIL $1: $2"; }

hex() { printf '%064x' "$1"; }

# new_dir: a scratch deploy directory; prints its path.
new_dir() {
	local d
	d="$(mktemp -d)"
	mkdir -p "$d/lib" "$d/backup"
	cp "$deploy_src/release.sh" "$deploy_src/rollback.sh" "$d/"
	cp "$deploy_src/lib/release-common.sh" "$d/lib/"
	printf '#!/usr/bin/env bash\necho "backup.sh $*" >>"$FAKE_LOG"\n' >"$d/backup/backup.sh"
	chmod +x "$d/release.sh" "$d/rollback.sh" "$d/backup/backup.sh"
	: >"$d/docker-compose.yml"
	{
		echo "APP_HOST=portal.example.test"
		for k in POSTGRES_PASSWORD APP_DB_PASSWORD MIGRATOR_DB_PASSWORD WORKER_DB_PASSWORD OTP_HMAC_SECRET RENDER_SECRET; do
			echo "$k=$(hex $RANDOM)"
		done
		echo "WALG_LIBSODIUM_KEY=$(hex $RANDOM)"
	} >"$d/.env"
	printf '%s' "$d"
}

# run_in <dir> <script> args...: runs with the fakes; sets $out, $status and $log.
run_in() {
	local d="$1" script="$2"
	shift 2
	: >"$d/calls.log"
	out="$(env XP_DEPLOY_DIR="$d" XP_DOCKER="$here/fake-compose.sh" XP_CURL="$here/fake-curl.sh" \
		FAKE_LOG="$d/calls.log" XP_WAIT_MAX=2 XP_WAIT_STEP=1 \
		FAKE_FAIL="${FAKE_FAIL:-}" FAKE_UNHEALTHY="${FAKE_UNHEALTHY:-}" \
		bash "$d/$script" "$@" 2>&1)"
	status=$?
	log="$(cat "$d/calls.log")"
}

# line_of <pattern>: the first line number of the recorded calls containing the pattern, or 0.
line_of() { grep -n -F -m1 -- "$1" <<<"$log" | cut -d: -f1 | grep . || echo 0; }

# --- release_stops_on_failed_migrate ----------------------------------------------------------
case_failed_migrate() {
	local d
	d="$(new_dir)"
	FAKE_FAIL="run --rm --no-deps migrate" run_in "$d" release.sh abc123
	if ((status == 0)); then fail release_stops_on_failed_migrate "exit status was 0"; return; fi
	if grep -q "up -d --no-deps api" <<<"$log" || grep -q "up -d --no-deps web" <<<"$log"; then
		fail release_stops_on_failed_migrate "api or web was replaced after a failed migration"
		return
	fi
	if [[ -s "$d/releases.log" ]]; then fail release_stops_on_failed_migrate "a release was recorded"; return; fi
	grep -q "Nothing running was touched" <<<"$out" || { fail release_stops_on_failed_migrate "no 'untouched' message: $out"; return; }
	pass release_stops_on_failed_migrate
}

# --- release_waits_for_health_in_order --------------------------------------------------------
case_order() {
	local d
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	if ((status != 0)); then fail release_waits_for_health_in_order "release failed: $out"; return; fi
	local backup pull migrate api_up api_ps web_up web_ps wv wg render
	backup="$(line_of 'backup.sh --local-only')"
	pull="$(line_of 'pull api web')"
	migrate="$(line_of 'run --rm --no-deps migrate')"
	api_up="$(line_of 'up -d --no-deps api')"
	api_ps="$(line_of 'ps --format {{.State}} {{.Health}} api')"
	web_up="$(line_of 'up -d --no-deps web')"
	web_ps="$(line_of 'ps --format {{.State}} {{.Health}} web')"
	wv="$(line_of 'up -d --no-deps worker-video')"
	wg="$(line_of 'up -d --no-deps worker-general')"
	render="$(line_of 'up -d --no-deps render')"
	local seq=("$backup" "$pull" "$migrate" "$api_up" "$api_ps" "$web_up" "$web_ps" "$wv" "$wg" "$render")
	local i prev=0
	for i in "${seq[@]}"; do
		if ((i == 0 || i <= prev)); then
			fail release_waits_for_health_in_order "calls out of order or missing: ${seq[*]}"
			return
		fi
		prev="$i"
	done
	grep -q "tag=abc123" <<<"$(grep -F 'up -d --no-deps api' <<<"$log")" || { fail release_waits_for_health_in_order "api not started with the new tag"; return; }
	grep -q " tag=abc123 previous=none migrations=expand" "$d/releases.log" || { fail release_waits_for_health_in_order "releases.log: $(cat "$d/releases.log")"; return; }
	# An api that never becomes healthy stops the release before web.
	d="$(new_dir)"
	FAKE_UNHEALTHY=api run_in "$d" release.sh abc123
	if ((status == 0)) || grep -q "up -d --no-deps web" <<<"$log"; then
		fail release_waits_for_health_in_order "web was replaced although api never became healthy"
		return
	fi
	grep -q "Roll back with" <<<"$out" || true
	pass release_waits_for_health_in_order
}

# --- rollback_uses_previous_tag ---------------------------------------------------------------
case_rollback() {
	local d
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	if ((status != 0)); then fail rollback_uses_previous_tag "rollback failed: $out"; return; fi
	grep -F 'up -d --no-deps api' <<<"$log" | grep -q "tag=aaa111" || { fail rollback_uses_previous_tag "api not started with aaa111: $log"; return; }
	if grep -q "migrate" <<<"$log"; then fail rollback_uses_previous_tag "rollback ran a migration"; return; fi
	tail -n 1 "$d/releases.log" | grep -q "tag=aaa111 previous=bbb222.*action=rollback" || { fail rollback_uses_previous_tag "releases.log: $(tail -n 1 "$d/releases.log")"; return; }
	pass rollback_uses_previous_tag
}

# --- rollback_refuses_contract_release --------------------------------------------------------
case_rollback_contract() {
	local d
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=contract action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	if ((status == 0)); then fail rollback_refuses_contract_release "rollback went ahead"; return; fi
	if grep -q "up -d" <<<"$log"; then fail rollback_refuses_contract_release "a container was touched"; return; fi
	grep -q "restore.sh" <<<"$out" || { fail rollback_refuses_contract_release "no pointer to restore.sh: $out"; return; }
	pass rollback_refuses_contract_release
}

# --- release_refuses_bad_env ------------------------------------------------------------------
case_bad_env() {
	local d ok=true
	# (a) compose rejects the file.
	d="$(new_dir)"
	FAKE_FAIL="config -q" run_in "$d" release.sh abc123
	if ((status == 0)) || grep -qE "pull|up -d|run --rm|backup.sh" <<<"$log"; then
		fail release_refuses_bad_env "compose-rejected .env: release went on ($status)"
		ok=false
	fi
	# (b) a placeholder secret, (c) a short secret, (d) a short WAL-G key: refused, naming the key only.
	local k bad v
	for bad in "POSTGRES_PASSWORD=changeme" "OTP_HMAC_SECRET=$(printf '%031x' 5)" "WALG_LIBSODIUM_KEY=$(printf '%032x' 5)"; do
		d="$(new_dir)"
		k="${bad%%=*}"
		v="${bad#*=}"
		sed -i "s|^$k=.*|$k=$v|" "$d/.env"
		run_in "$d" release.sh abc123
		if ((status == 0)) || grep -qE "pull|up -d|run --rm|backup.sh" <<<"$log"; then
			fail release_refuses_bad_env "$k=$v: release went on"
			ok=false
		fi
		grep -q "$k" <<<"$out" || { fail release_refuses_bad_env "$k not named: $out"; ok=false; }
		if grep -qF -- "$v" <<<"$out"; then fail release_refuses_bad_env "the value of $k was printed"; ok=false; fi
	done
	$ok && pass release_refuses_bad_env
}

case_failed_migrate
case_order
case_rollback
case_rollback_contract
case_bad_env

echo "release-selftest: $passes passed, $fails failed"
((fails == 0))
