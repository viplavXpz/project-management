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
# A recognisable backup-bucket secret: it must never appear on a recorded command line.
backup_secret="BKSECRET-$RANDOM-do-not-print"

# new_dir: a scratch deploy directory; prints its path.
new_dir() {
	local d
	d="$(mktemp -d)"
	mkdir -p "$d/lib" "$d/backup" "$d/rollback" "$d/sql"
	cp "$deploy_src/release.sh" "$deploy_src/rollback.sh" "$d/"
	cp "$deploy_src/lib/release-common.sh" "$deploy_src/lib/backup-common.sh" "$deploy_src/lib/shares.sh" "$deploy_src/lib/delay-history.sh" "$d/lib/"
	cp "$deploy_src/rollback/"*.sql "$d/rollback/"
	cp "$deploy_src/sql/"*.sql "$d/sql/"
	cp "$deploy_src/backup/restore.sh" "$deploy_src/backup/basebackup.sh" "$d/backup/"
	cp "$deploy_src/backup/backup.sh" "$d/backup/real-backup.sh"
	# The fake backup.sh fails like the real one when postgres is not running (FAKE_NO_POSTGRES).
	cat >"$d/backup/backup.sh" <<'FAKE'
#!/usr/bin/env bash
echo "backup.sh $*" >>"$FAKE_LOG"
if [[ -n "${FAKE_NO_POSTGRES:-}" ]] && ! grep -q '^up -d postgres' "$FAKE_LOG"; then
	echo "service postgres is not running" >&2
	exit 1
fi
FAKE
	chmod +x "$d/release.sh" "$d/rollback.sh"
	: >"$d/docker-compose.yml"
	printf 'portal.example.test {\n\trespond "the new Caddyfile"\n}\n' >"$d/Caddyfile"
	{
		echo "APP_HOST=portal.example.test"
		echo "ACME_EMAIL=ops@example.test"
		for k in POSTGRES_PASSWORD APP_DB_PASSWORD MIGRATOR_DB_PASSWORD WORKER_DB_PASSWORD NOTIFIER_DB_PASSWORD WATCHDOG_DB_PASSWORD OTP_HMAC_SECRET RENDER_SECRET NOTIFY_UNSUBSCRIBE_SECRET; do
			echo "$k=$(hex $RANDOM)"
		done
		echo "WALG_LIBSODIUM_KEY=$(hex $RANDOM)"
		echo "STORAGE_ACCESS_KEY_ID=storekeyid01"
		echo "STORAGE_SECRET_ACCESS_KEY=$(hex $RANDOM)"
		echo "BACKUP_S3_ENDPOINT=https://s3.example.test"
		echo "BACKUP_S3_BUCKET=backups"
		echo "BACKUP_S3_ACCESS_KEY_ID=keyid0001"
		echo "BACKUP_S3_SECRET_ACCESS_KEY=$backup_secret"
	} >"$d/.env"
	chmod +x "$d/backup/"*.sh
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
		FAKE_FAIL_STATUS="${FAKE_FAIL_STATUS:-}" FAKE_FAIL_TIMES="${FAKE_FAIL_TIMES:-}" \
		FAKE_CADDY_STALE="${FAKE_CADDY_STALE:-}" FAKE_CADDY_CURRENT="${FAKE_CADDY_CURRENT:-}" XP_MIGRATE_RETRY_SECS=0 \
		FAKE_NO_POSTGRES="${FAKE_NO_POSTGRES:-}" FAKE_FAIL_CURL="${FAKE_FAIL_CURL:-}" FAKE_ANSWERS="${FAKE_ANSWERS:-}" \
		FAKE_SLOW_SERVICES="${FAKE_SLOW_SERVICES:-}" \
		RESTORE_ARCHIVE_WAIT_SECS=3 RESTORE_WAIT_STEP=1 RESTORE_WAIT_SECS=3 \
		bash "$d/$script" "$@" 2>&1 <<<"${STDIN_TEXT:-}")"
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
	if grep -q "action=release$" "$d/releases.log" 2>/dev/null; then fail release_stops_on_failed_migrate "a release was recorded"; return; fi
	grep -q "Nothing running was touched" <<<"$out" || { fail release_stops_on_failed_migrate "no 'untouched' message: $out"; return; }
	pass release_stops_on_failed_migrate
}

# --- release_rolls_notifier_when_compose_lists_slowly --------------------------------------------
# 9 Dec 2026: on the server the release stopped the notifier and never started it again, and left
# the watchdog on the old image. `has_service` piped `compose config --services` into `grep -q`,
# which stops at its match; under `set -o pipefail` the writer's broken pipe made the check false.
case_roll_with_slow_service_list() {
	local d svc
	d="$(new_dir)"
	FAKE_SLOW_SERVICES=1 run_in "$d" release.sh abc123
	if ((status != 0)); then fail release_rolls_notifier_when_compose_lists_slowly "release failed: $out"; return; fi
	for svc in notifier watchdog; do
		grep -F "up -d --no-deps $svc" <<<"$log" | grep -q "tag=abc123" ||
			{ fail release_rolls_notifier_when_compose_lists_slowly "release did not start $svc with the new tag"; return; }
	done
	pass release_rolls_notifier_when_compose_lists_slowly
}

# --- release_and_rollback_roll_notifier_and_watchdog --------------------------------------------
# They run the api image: a release (and a rollback) must replace them too, with the new tag.
case_roll_all_api_image_services() {
	local d svc
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	if ((status != 0)); then fail release_and_rollback_roll_notifier_and_watchdog "release failed: $out"; return; fi
	for svc in notifier watchdog; do
		grep -F "up -d --no-deps $svc" <<<"$log" | grep -q "tag=abc123" ||
			{ fail release_and_rollback_roll_notifier_and_watchdog "release did not start $svc with the new tag"; return; }
	done
	grep -F "pull " <<<"$log" | grep -q "notifier" || { fail release_and_rollback_roll_notifier_and_watchdog "release did not pull notifier"; return; }
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	if ((status != 0)); then fail release_and_rollback_roll_notifier_and_watchdog "rollback failed: $out"; return; fi
	for svc in notifier watchdog; do
		grep -F "up -d --no-deps $svc" <<<"$log" | grep -q "tag=aaa111" ||
			{ fail release_and_rollback_roll_notifier_and_watchdog "rollback did not start $svc with aaa111"; return; }
	done
	# The compose file gives them the registry/tag image form, like api.
	local f="$deploy_src/docker-compose.yml"
	for svc in notifier watchdog; do
		awk -v s="  $svc:" '$0==s{on=1;next} on&&/^  [a-z]/{on=0} on&&/image:/{print}' "$f" |
			grep -qF 'image: ${XP_REGISTRY:-}xperienz-api:${XP_IMAGE_TAG:-latest}' ||
			{ fail release_and_rollback_roll_notifier_and_watchdog "$svc image is not the registry/tag form"; return; }
	done
	pass release_and_rollback_roll_notifier_and_watchdog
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
	tail -n 1 "$d/releases.log" | grep -q "tag=aaa111 previous=none .*action=rollback from=bbb222" || { fail rollback_uses_previous_tag "releases.log: $(tail -n 1 "$d/releases.log")"; return; }
	pass rollback_uses_previous_tag
}

# --- the same tag released again never becomes its own rollback target --------------------------
case_rollback_after_a_repeat() {
	local d name=rollback_after_the_same_tag_released_twice
	d="$(new_dir)"
	run_in "$d" release.sh aaa111
	run_in "$d" release.sh bbb222
	run_in "$d" release.sh bbb222
	tail -n 1 "$d/releases.log" | grep -q "tag=bbb222 previous=aaa111 .*action=release" || { fail $name "the repeat recorded the wrong previous: $(tail -n 1 "$d/releases.log")"; return; }
	run_in "$d" rollback.sh
	if ((status != 0)); then fail $name "rollback failed: $out"; return; fi
	grep -F 'up -d --no-deps api' <<<"$log" | grep -q "tag=aaa111" || { fail $name "did not go back to aaa111: $log"; return; }
	# An old log that already holds previous=<itself> is read the same way.
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
		echo "2026-12-02T11:00:00Z tag=bbb222 previous=bbb222 migrations=expand action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	if ((status != 0)); then fail $name "rollback of the old log failed: $out"; return; fi
	grep -F 'up -d --no-deps api' <<<"$log" | grep -q "tag=aaa111" || { fail $name "old log: did not go back to aaa111: $log"; return; }
	# The failure hint of a repeated release names the real previous release.
	d="$(new_dir)"
	run_in "$d" release.sh aaa111
	run_in "$d" release.sh bbb222
	FAKE_UNHEALTHY=web run_in "$d" release.sh bbb222
	grep -q "rollback.sh aaa111" <<<"$out" || { fail $name "the hint does not name aaa111: $out"; return; }
	pass $name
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

# --- rollback_contract_refuses_the_unsafe_restore_order (OPS-16) --------------------------------
# After a contract release, restore.sh starts the writers on the tag in deploy/.env, and that
# release's migrate step would apply the contract migration to the restored database all over
# again. So rollback.sh must say so (and what to do first) while deploy/.env still names a
# release other than the target, and only point at restore.sh once the file names the target.
case_rollback_contract_order() {
	local d
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=contract action=release"
	} >"$d/releases.log"
	# (a) deploy/.env still starts the contract release: unsafe order.
	echo "XP_IMAGE_TAG=bbb222" >>"$d/.env"
	run_in "$d" rollback.sh
	if ((status == 0)) || grep -q "up -d" <<<"$log"; then fail rollback_contract_refuses_the_unsafe_restore_order "(a) rollback went ahead or touched a container"; return; fi
	grep -q "do not run restore.sh yet" <<<"$out" || { fail rollback_contract_refuses_the_unsafe_restore_order "(a) no unsafe-order sentence: $out"; return; }
	grep -q "XP_IMAGE_TAG=aaa111" <<<"$out" || { fail rollback_contract_refuses_the_unsafe_restore_order "(a) does not name the tag to set: $out"; return; }
	# (b) no tag at all in deploy/.env is the same danger (restore.sh would refuse, but say it here).
	d="$(new_dir)"
	cp "$d/.env" "$d/.env.keep"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=contract action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	grep -q "do not run restore.sh yet" <<<"$out" || { fail rollback_contract_refuses_the_unsafe_restore_order "(b) no sentence without a tag: $out"; return; }
	# (c) deploy/.env names the target: still refused (the database is what must go back), but the
	# next step is the restore, with no unsafe-order warning.
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=contract action=release"
	} >"$d/releases.log"
	echo "XP_IMAGE_TAG=aaa111" >>"$d/.env"
	run_in "$d" rollback.sh
	if ((status == 0)) || grep -q "up -d" <<<"$log"; then fail rollback_contract_refuses_the_unsafe_restore_order "(c) rollback went ahead or touched a container"; return; fi
	if grep -q "do not run restore.sh yet" <<<"$out"; then fail rollback_contract_refuses_the_unsafe_restore_order "(c) warned although deploy/.env is right: $out"; return; fi
	grep -q "restore.sh --pitr" <<<"$out" || { fail rollback_contract_refuses_the_unsafe_restore_order "(c) no pointer to the restore: $out"; return; }
	pass rollback_contract_refuses_the_unsafe_restore_order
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


# --- Plan 8 fix round (gate findings C-1, C-2, C-3) ---------------------------------------------

# release_logs_started_before_migrate (C-2): the intent is on record before the schema changes.
case_release_started() {
	local d
	d="$(new_dir)"
	run_in "$d" release.sh abc123 --contract
	((status == 0)) || { fail release_logs_started_before_migrate "release failed: $out"; return; }
	grep -q " tag=abc123 previous=none migrations=contract action=release-started" "$d/releases.log" ||
		{ fail release_logs_started_before_migrate "no release-started line: $(cat "$d/releases.log")"; return; }
	tail -n 1 "$d/releases.log" | grep -q " tag=abc123 previous=none migrations=contract action=release$" ||
		{ fail release_logs_started_before_migrate "last line: $(tail -n 1 "$d/releases.log")"; return; }
	# The started line is written before the migration runs: a failed migration leaves it behind.
	d="$(new_dir)"
	FAKE_FAIL="run --rm --no-deps migrate" run_in "$d" release.sh abc123 --contract
	grep -q "action=release-started" "$d/releases.log" 2>/dev/null ||
		{ fail release_logs_started_before_migrate "a failed migration left no trace in releases.log"; return; }
	grep -q "action=release$" "$d/releases.log" && { fail release_logs_started_before_migrate "a failed release was logged as done"; return; }
	pass release_logs_started_before_migrate
}

# rollback_refuses_contract_after_target (C-2 a): a contract release anywhere after the target.
case_contract_after_target() {
	local d
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=contract action=release-started"
		echo "2026-12-02T10:01:00Z tag=bbb222 previous=aaa111 migrations=contract action=release"
		echo "2026-12-03T10:00:00Z tag=ccc333 previous=bbb222 migrations=expand action=release-started"
		echo "2026-12-03T10:01:00Z tag=ccc333 previous=bbb222 migrations=expand action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh aaa111
	if ((status == 0)) || grep -q "up -d" <<<"$log"; then
		fail rollback_refuses_contract_after_target "rolled back across the contract release bbb222"
		return
	fi
	grep -q "bbb222" <<<"$out" || { fail rollback_refuses_contract_after_target "the contract release is not named: $out"; return; }
	# Back to bbb222 itself is fine: its own contract migration is what it runs on.
	run_in "$d" rollback.sh
	((status == 0)) || { fail rollback_refuses_contract_after_target "rollback ccc333 -> bbb222 refused: $out"; return; }
	grep -F 'up -d --no-deps api' <<<"$log" | grep -q "tag=bbb222" || { fail rollback_refuses_contract_after_target "api not on bbb222"; return; }
	pass rollback_refuses_contract_after_target
}

# rollback_refuses_after_failed_contract_release (C-2 b): the contract migration ran, the release
# then failed (no action=release line); a rollback must still refuse.
case_failed_contract() {
	local d
	d="$(new_dir)"
	echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release" >"$d/releases.log"
	FAKE_UNHEALTHY=api run_in "$d" release.sh bbb222 --contract
	((status != 0)) || { fail rollback_refuses_after_failed_contract_release "the release did not fail"; return; }
	run_in "$d" rollback.sh
	if ((status == 0)) || grep -q "up -d" <<<"$log"; then
		fail rollback_refuses_after_failed_contract_release "rolled back over a failed contract release"
		return
	fi
	grep -q "restore.sh" <<<"$out" || { fail rollback_refuses_after_failed_contract_release "no pointer to restore.sh: $out"; return; }
	# A failed EXPAND release: rollback.sh with no tag goes back to the last good release.
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	FAKE_UNHEALTHY=web run_in "$d" release.sh ccc333
	run_in "$d" rollback.sh
	((status == 0)) || { fail rollback_refuses_after_failed_contract_release "rollback after a failed expand release: $out"; return; }
	grep -F 'up -d --no-deps api' <<<"$log" | grep -q "tag=bbb222" || { fail rollback_refuses_after_failed_contract_release "not back on bbb222: $log"; return; }
	pass rollback_refuses_after_failed_contract_release
}

# rollback_records_right_previous (C-2 c): after a rollback, "previous" is the target's own
# previous release, never the release rolled back from (a second rollback.sh must not go forward).
case_rollback_previous() {
	local d
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	((status == 0)) || { fail rollback_records_right_previous "first rollback failed: $out"; return; }
	tail -n 1 "$d/releases.log" | grep -q " tag=aaa111 previous=none .*action=rollback" ||
		{ fail rollback_records_right_previous "rollback line: $(tail -n 1 "$d/releases.log")"; return; }
	run_in "$d" rollback.sh
	if ((status == 0)) || grep -q "up -d" <<<"$log"; then
		fail rollback_records_right_previous "a second rollback went forward to bbb222"
		return
	fi
	# A release after the rollback records the rolled-back-to tag as its previous.
	run_in "$d" release.sh ccc333
	tail -n 1 "$d/releases.log" | grep -q " tag=ccc333 previous=aaa111 " ||
		{ fail rollback_records_right_previous "release after rollback: $(tail -n 1 "$d/releases.log")"; return; }
	pass rollback_records_right_previous
}

# release_persists_tag (C-1): deploy/.env says which release runs, so restore.sh, drill.sh and a
# plain `xp up -d` start that release, never :latest.
case_persist_tag() {
	local d n
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail release_persists_tag "release failed: $out"; return; }
	grep -qx "XP_IMAGE_TAG=abc123" "$d/.env" || { fail release_persists_tag "deploy/.env has no XP_IMAGE_TAG=abc123"; return; }
	run_in "$d" release.sh def456
	n="$(grep -c '^XP_IMAGE_TAG=' "$d/.env")"
	((n == 1)) && grep -qx "XP_IMAGE_TAG=def456" "$d/.env" || { fail release_persists_tag "after a second release: $(grep '^XP_IMAGE_TAG' "$d/.env")"; return; }
	run_in "$d" rollback.sh
	grep -qx "XP_IMAGE_TAG=abc123" "$d/.env" || { fail release_persists_tag "rollback did not persist abc123"; return; }
	# A failed release leaves the tag alone.
	FAKE_UNHEALTHY=api run_in "$d" release.sh bad999
	grep -qx "XP_IMAGE_TAG=abc123" "$d/.env" || { fail release_persists_tag "a failed release changed XP_IMAGE_TAG"; return; }
	pass release_persists_tag
}

# release_requires_postgres_tag_with_registry (C-1, P-7): pulling from a registry needs an
# explicit database image tag (CI publishes no :latest).
case_postgres_tag() {
	local d
	d="$(new_dir)"
	echo "XP_REGISTRY=ghcr.io/example/" >>"$d/.env"
	run_in "$d" release.sh abc123
	if ((status == 0)) || grep -qE "pull|up -d|run --rm" <<<"$log"; then
		fail release_requires_postgres_tag_with_registry "released without XP_POSTGRES_TAG"
		return
	fi
	grep -q "XP_POSTGRES_TAG" <<<"$out" || { fail release_requires_postgres_tag_with_registry "XP_POSTGRES_TAG not named: $out"; return; }
	echo "XP_POSTGRES_TAG=main" >>"$d/.env"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail release_requires_postgres_tag_with_registry "refused with XP_POSTGRES_TAG=main: $out"; return; }
	pass release_requires_postgres_tag_with_registry
}

# release_first_deploy_on_empty_server (C-3): postgres is started and healthy before the dump.
case_first_deploy() {
	local d up dump
	d="$(new_dir)"
	FAKE_NO_POSTGRES=1 run_in "$d" release.sh abc123
	((status == 0)) || { fail release_first_deploy_on_empty_server "first release failed: $out"; return; }
	up="$(line_of 'up -d postgres')"
	dump="$(line_of 'backup.sh --local-only')"
	((up > 0 && dump > up)) || { fail release_first_deploy_on_empty_server "postgres up at $up, dump at $dump"; return; }
	pass release_first_deploy_on_empty_server
}

# --- restore.sh and the backup scripts (C-1, C-4, C-9, C-11, S-2, S-8) --------------------------

# A WAL-G listing with entries out of order and one unreadable finish time.
walg_listing='[{"backup_name":"base_B","finish_time":"2026-11-30T20:45:10Z"},{"backup_name":"base_C","finish_time":"not a time"},{"backup_name":"base_A","finish_time":"2026-11-29T20:45:10Z"}]'

# answers <file> <line>...: writes a FAKE_ANSWERS file.
answers() { local f="$1"; shift; printf '%s\n' "$@" >"$f"; }

restore_answers() {
	local d="$1" left="${2:-0}"
	# The switch is at 2026-12-01T00:00:00Z (epoch 1796083200).
	answers "$d/answers" \
		"backup-list --detail --json	$walg_listing" \
		"pg_switch_wal()	1796083200|000000010000000000000005" \
		"from pg_stat_archiver	000000010000000000000004" \
		"from pg_stat_archiver	000000010000000000000005" \
		"pg_is_in_recovery()	f" \
		"from pg_file_settings	$left" \
		"to_regclass('app.privacy_requests')	t" \
		"privacy_reapply()	0"
}

# restore_starts_the_current_release (C-1)
case_restore_tag() {
	local d
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	: >"$d/backup/local.dump"
	echo x >"$d/backup/local.dump"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh "$d/backup/local.dump"
	((status == 0)) || { fail restore_starts_the_current_release "restore failed: $out"; return; }
	grep -F 'up -d web api worker-video worker-general' <<<"$log" | grep -q "tag=abc123" ||
		{ fail restore_starts_the_current_release "writers not started on abc123: $(grep -F 'up -d' <<<"$log")"; return; }
	d="$(new_dir)"
	restore_answers "$d"
	echo x >"$d/backup/local.dump"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh "$d/backup/local.dump"
	if ((status == 0)) || grep -qE "^stop|^up -d" <<<"$log"; then
		fail restore_starts_the_current_release "ran without XP_IMAGE_TAG in deploy/.env"
		return
	fi
	pass restore_starts_the_current_release
}

# restore_stops_writers_before_safety_dump (C-9)
case_restore_order() {
	local d stop safety ledger
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	echo x >"$d/backup/local.dump"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh "$d/backup/local.dump"
	((status == 0)) || { fail restore_stops_writers_before_safety_dump "restore failed: $out"; return; }
	stop="$(line_of 'stop web api worker-video worker-general')"
	safety="$(line_of 'backup.sh --safety')"
	ledger="$(line_of 'copy app.privacy_requests to')"
	((stop > 0 && safety > stop && ledger > stop)) ||
		{ fail restore_stops_writers_before_safety_dump "stop at $stop, safety dump at $safety, ledger copy at $ledger"; return; }
	pass restore_stops_writers_before_safety_dump
}

# restore_pitr_archives_live_wal_first (C-4): switch WAL and wait for the archiver before
# stopping postgres; refuse a target after the newest archived moment.
case_restore_switch_wal() {
	local d switch arch stop
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh --pitr "2026-11-30 23:00:00Z"
	((status == 0)) || { fail restore_pitr_archives_live_wal_first "pitr failed: $out"; return; }
	switch="$(line_of 'pg_switch_wal()')"
	stop="$(line_of 'stop postgres')"
	arch="$(grep -c -F 'from pg_stat_archiver' <<<"$log")"
	((switch > 0 && stop > switch && arch >= 2)) ||
		{ fail restore_pitr_archives_live_wal_first "switch at $switch, stop postgres at $stop, archiver polled $arch times"; return; }
	grep -q "base_B" <<<"$log" || { fail restore_pitr_archives_live_wal_first "did not fetch base_B: $(grep -F 'restore' <<<"$log")"; return; }
	# A target after the switch (the newest archived moment) is refused before postgres stops.
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh --pitr "2026-12-01 06:00:00+05:30"
	if ((status == 0)) || grep -q "^stop postgres" <<<"$log"; then
		fail restore_pitr_archives_live_wal_first "a target after the newest archived WAL was not refused"
		return
	fi
	grep -q "^up -d web api worker-video worker-general" <<<"$log" || { fail restore_pitr_archives_live_wal_first "writers not restarted after the refusal"; return; }
	# An archiver that never catches up: refused, postgres untouched.
	d="$(new_dir)"
	restore_answers "$d"
	answers "$d/answers" "backup-list --detail --json	$walg_listing" "pg_switch_wal()	1796083200|000000010000000000000005" \
		"from pg_stat_archiver	000000010000000000000004" "to_regclass('app.privacy_requests')	t"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh --pitr "2026-11-30 23:00:00Z"
	if ((status == 0)) || grep -q "^stop postgres" <<<"$log"; then
		fail restore_pitr_archives_live_wal_first "went on although the WAL was never archived"
		return
	fi
	pass restore_pitr_archives_live_wal_first
}

# restore_pitr_needs_time_and_zone (C-11)
case_restore_time() {
	local d t ok=true
	for t in "2026-12-02+05:30" "2026-12-02 Z" "2026-12-02" "2026-12-02 10:15:00" "yesterday 10:00+05:30"; do
		d="$(new_dir)"
		restore_answers "$d"
		echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
		STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh --pitr "$t"
		if ((status != 64)); then fail restore_pitr_needs_time_and_zone "'$t' gave exit $status"; ok=false; fi
	done
	$ok && pass restore_pitr_needs_time_and_zone
}

# backup_secret_never_on_a_command_line (S-8) and backups_never_delete (S-2)
case_backup_secret() {
	local d ok=true
	d="$(new_dir)"
	run_in "$d" backup/restore.sh --list-bucket
	grep -q "^docker run" <<<"$log" || { fail backup_secret_never_on_a_command_line "restore.sh --list-bucket ran no container: $out"; return; }
	if grep -qF -- "$backup_secret" <<<"$log"; then fail backup_secret_never_on_a_command_line "restore.sh put the secret on the command line"; ok=false; fi
	grep -q -- "-e RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY " <<<"$log" || { fail backup_secret_never_on_a_command_line "restore.sh: no bare -e NAME"; ok=false; }
	d="$(new_dir)"
	run_in "$d" backup/real-backup.sh
	((status == 0)) || { fail backup_secret_never_on_a_command_line "backup.sh failed: $out"; return; }
	if grep -qF -- "$backup_secret" <<<"$log"; then fail backup_secret_never_on_a_command_line "backup.sh put the secret on the command line"; ok=false; fi
	grep -q -- "-e RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY " <<<"$log" || { fail backup_secret_never_on_a_command_line "backup.sh: no bare -e NAME"; ok=false; }
	$ok && pass backup_secret_never_on_a_command_line
	# S-2: the server key cannot delete; pruning is the bucket's lifecycle.
	if grep -qE "rclone.* delete |^docker run.* delete " <<<"$log"; then fail backups_never_delete "backup.sh deletes uploads: $(grep delete <<<"$log")"; return; fi
	d="$(new_dir)"
	run_in "$d" backup/basebackup.sh
	((status == 0)) || { fail backups_never_delete "basebackup.sh failed: $out"; return; }
	if grep -q "delete" <<<"$log"; then fail backups_never_delete "basebackup.sh deletes: $(grep delete <<<"$log")"; return; fi
	pass backups_never_delete
}

# restore_resets_each_recovery_setting_alone (OPS-2): every one-off recovery setting is reset in
# its own psql call (ALTER SYSTEM cannot share a transaction block), and a failed reset stops the
# restore loudly instead of being ignored.
case_restore_reset_settings() {
	local d s
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh --pitr "2026-11-30 23:00:00Z"
	((status == 0)) || { fail restore_resets_each_recovery_setting_alone "pitr failed: $out"; return; }
	for s in recovery_target_time recovery_target_action restore_command; do
		grep -qF "alter system reset $s [tag=" <<<"$log" ||
			{ fail restore_resets_each_recovery_setting_alone "no separate 'alter system reset $s' call: $(grep -F 'alter system' <<<"$log")"; return; }
	done
	if grep -F 'alter system' <<<"$log" | grep -q ';'; then
		fail restore_resets_each_recovery_setting_alone "several statements in one call"
		return
	fi
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	STDIN_TEXT=RESTORE FAKE_FAIL="alter system reset restore_command" FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh --pitr "2026-11-30 23:00:00Z"
	if ((status == 0)); then fail restore_resets_each_recovery_setting_alone "a failed reset was ignored"; return; fi
	grep -q "could not reset restore_command" <<<"$out" || { fail restore_resets_each_recovery_setting_alone "no loud message: $out"; return; }
	# Settings still in postgresql.auto.conf after the resets: also a failure.
	d="$(new_dir)"
	restore_answers "$d" 2
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh --pitr "2026-11-30 23:00:00Z"
	if ((status == 0)); then fail restore_resets_each_recovery_setting_alone "leftover settings were ignored"; return; fi
	pass restore_resets_each_recovery_setting_alone
}

# restore_stops_the_notifier (OPS-5)
case_restore_notifier() {
	local d stop
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	echo x >"$d/backup/local.dump"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh "$d/backup/local.dump"
	((status == 0)) || { fail restore_stops_the_notifier "restore failed: $out"; return; }
	stop="$(line_of 'stop web api worker-video worker-general notifier')"
	((stop > 0)) || { fail restore_stops_the_notifier "notifier not stopped: $(grep -F stop <<<"$log")"; return; }
	grep -q "^up -d web api worker-video worker-general notifier" <<<"$log" || { fail restore_stops_the_notifier "notifier not restarted"; return; }
	pass restore_stops_the_notifier
}

# restore_refuses_a_future_time_before_stopping_anything (OPS-12)
case_restore_future() {
	local d
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh --pitr "2999-01-01 00:00:00Z"
	if ((status == 0)) || grep -qE "^stop " <<<"$log"; then
		fail restore_refuses_a_future_time_before_stopping_anything "status $status; stop calls: $(grep -E '^stop ' <<<"$log")"
		return
	fi
	grep -q "in the future" <<<"$out" || { fail restore_refuses_a_future_time_before_stopping_anything "no message: $out"; return; }
	pass restore_refuses_a_future_time_before_stopping_anything
}

# release_probes_the_api_through_caddy_right_after_rolling_it (OPS-7)
case_early_probe() {
	local d api web probe
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail release_probes_the_api_through_caddy_right_after_rolling_it "release failed: $out"; return; }
	api="$(line_of 'up -d --no-deps api')"
	web="$(line_of 'up -d --no-deps web')"
	probe="$(grep -n -F -m1 'curl ' <<<"$log" | cut -d: -f1)"
	((api > 0 && web > api && probe > api && probe < web)) ||
		{ fail release_probes_the_api_through_caddy_right_after_rolling_it "api at $api, probe at ${probe:-none}, web at $web"; return; }
	# A probe that fails stops the release before web and the workers are touched.
	d="$(new_dir)"
	FAKE_FAIL_CURL=1 run_in "$d" release.sh abc123
	if ((status == 0)); then fail release_probes_the_api_through_caddy_right_after_rolling_it "a failing probe did not fail the release"; return; fi
	if grep -q "up -d --no-deps web" <<<"$log"; then
		fail release_probes_the_api_through_caddy_right_after_rolling_it "web was rolled after a failed probe"
		return
	fi
	pass release_probes_the_api_through_caddy_right_after_rolling_it
}

# release_never_builds_on_the_server and release_keeps_two_images (small-server S3)
case_small_server() {
	local d name
	name=release_never_builds_on_the_server
	d="$(new_dir)"
	run_in "$d" release.sh abc123 --build
	if ((status == 0)); then fail $name "--build was accepted"; return; fi
	grep -q "built in CI" <<<"$out" || { fail $name "no explanation: $out"; return; }
	if grep -qE "^(build|pull|up|run) " <<<"$log"; then fail $name "docker was called: $log"; return; fi
	pass $name

	name=release_keeps_the_current_and_the_previous_images
	d="$(new_dir)"
	run_in "$d" release.sh prev111
	((status == 0)) || { fail $name "first release failed: $out"; return; }
	answers "$d/answers" "image ls	ghcr.io/o/xperienz-api:abc123\nghcr.io/o/xperienz-api:prev111\nghcr.io/o/xperienz-api:old000\nghcr.io/o/xperienz-web:old000\nghcr.io/o/xperienz-worker:older1\nghcr.io/o/xperienz-postgres:main\ncaddy:2.11\nxperienz-render:abc123"
	FAKE_ANSWERS="$d/answers" run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	for gone in xperienz-api:old000 xperienz-web:old000 xperienz-worker:older1; do
		grep -qF "image rm ghcr.io/o/$gone" <<<"$log" || { fail $name "$gone was not removed: $(grep -F image <<<"$log")"; return; }
	done
	for kept in xperienz-api:abc123 xperienz-api:prev111 xperienz-postgres:main caddy:2.11 xperienz-render:abc123; do
		if grep -qF "image rm ${kept}" <<<"$log" || grep -qF "image rm ghcr.io/o/${kept}" <<<"$log"; then fail $name "$kept was removed"; return; fi
	done
	# Never a host-wide prune: other projects' images are not ours to remove.
	if grep -q "image prune" <<<"$log"; then fail $name "a host-wide image prune ran"; return; fi
	# A failing removal never fails the release.
	d="$(new_dir)"
	answers "$d/answers" "image ls	ghcr.io/o/xperienz-api:old000"
	FAKE_FAIL="image rm" FAKE_ANSWERS="$d/answers" run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "a failed image rm failed the release: $out"; return; }
	pass $name

	# Releasing the same tag again must not turn it into its own "previous": the real rollback
	# image (the last different release) stays.
	name=release_again_keeps_the_real_rollback_images
	d="$(new_dir)"
	run_in "$d" release.sh aaa111
	run_in "$d" release.sh bbb222
	answers "$d/answers" "image ls	ghcr.io/o/xperienz-api:bbb222\nghcr.io/o/xperienz-api:aaa111\nghcr.io/o/xperienz-api:ccc333"
	FAKE_ANSWERS="$d/answers" run_in "$d" release.sh bbb222
	((status == 0)) || { fail $name "re-release failed: $out"; return; }
	if grep -qF "image rm ghcr.io/o/xperienz-api:aaa111" <<<"$log" || grep -qF "image rm ghcr.io/o/xperienz-api:bbb222" <<<"$log"; then
		fail $name "the rollback image or the current one was removed: $(grep -F 'image rm' <<<"$log")"
		return
	fi
	grep -qF "image rm ghcr.io/o/xperienz-api:ccc333" <<<"$log" || { fail $name "the old image ccc333 was not removed"; return; }
	# With no other release on record, nothing is pruned at all.
	d="$(new_dir)"
	run_in "$d" release.sh aaa111
	FAKE_ANSWERS="$d/answers" run_in "$d" release.sh aaa111
	if grep -qF "image rm" <<<"$log"; then fail $name "pruned with no known rollback release: $(grep -F 'image rm' <<<"$log")"; return; fi
	pass $name
}

# waiting_shares_end_with_a_rollback_and_a_restore (final review O1, O2), and restore.sh keeps the
# disk priority (O9).
case_waiting_shares() {
	local d name=waiting_shares_end_with_a_rollback_and_a_restore last_up end reapply up
	local draft="KES-1, Film, Draft 2 (version v1)"
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	printf '%s\t%s\n' "to_regclass('app.pending_shares')" t "app.fail_share" "$draft" >"$d/answers"
	FAKE_ANSWERS="$d/answers" run_in "$d" rollback.sh
	((status == 0)) || { fail $name "rollback failed: $out"; return; }
	last_up="$(line_of 'up -d --no-deps watchdog')"
	end="$(line_of 'app.fail_share')"
	((end > last_up && last_up > 0)) || { fail $name "shares ended at $end, the last service rolled at $last_up"; return; }
	grep -qF "$draft" <<<"$out" || { fail $name "the versions are not printed: $out"; return; }
	# A database from before 0050 has no such table.
	printf '%s\t%s\n' "to_regclass('app.pending_shares')" f >"$d/answers"
	: >"$d/calls.log"
	FAKE_ANSWERS="$d/answers" run_in "$d" rollback.sh aaa111
	if ((status != 0)) || grep -q "app.fail_share" <<<"$log"; then fail $name "not guarded: $out"; return; fi

	d="$(new_dir)"
	restore_answers "$d"
	printf '%s\t%s\n' "to_regclass('app.pending_shares')" t "app.fail_share" "$draft" >>"$d/answers"
	printf 'XP_IMAGE_TAG=abc123\nXP_IO_WEIGHT=1\n' >>"$d/.env"
	echo x >"$d/backup/local.dump"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh "$d/backup/local.dump"
	((status == 0)) || { fail $name "restore failed: $out"; return; }
	reapply="$(line_of 'select app.privacy_reapply()')"
	end="$(line_of 'app.fail_share')"
	up="$(line_of 'up -d web api')"
	((reapply > 0 && reapply < end && end < up)) || { fail $name "reapply at $reapply, shares ended at $end, writers up at $up"; return; }
	grep -qF "$draft" <<<"$out" || { fail $name "restore does not print the versions: $out"; return; }
	grep -F 'up -d web api' <<<"$log" | grep -qF '[io]' || { fail $name "restore.sh ignores XP_IO_WEIGHT=1"; return; }
	pass $name
}

# release_stops_the_notifier_first (final review O10)
case_notifier_first() {
	local d name=release_stops_the_notifier_first stop migrate api up
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	stop="$(line_of 'stop notifier')"
	migrate="$(line_of 'run --rm --no-deps migrate')"
	api="$(line_of 'up -d --no-deps api')"
	up="$(line_of 'up -d --no-deps notifier')"
	((stop > 0 && stop < migrate && migrate < api && api < up)) || { fail $name "stop $stop, migrate $migrate, api $api, notifier $up"; return; }
	# A failed migration: the old one runs again.
	d="$(new_dir)"
	FAKE_FAIL="run --rm --no-deps migrate" run_in "$d" release.sh abc123
	((status != 0)) || { fail $name "a failed migration was no failure"; return; }
	if grep -q "has no container to start" <<<"$out"; then fail $name "compose start cannot work here: $out"; return; fi
	stop="$(line_of 'stop notifier')"
	up="$(line_of 'docker start fakecontainerid')"
	((stop > 0 && up > stop)) || { fail $name "not started again after a failed migration: $log"; return; }
	if grep -q "did not start again" <<<"$out"; then fail $name "a hint although it started: $out"; return; fi
	# It does not start: the hint is a command that works as typed.
	d="$(new_dir)"
	FAKE_NO_START=1 FAKE_FAIL="run --rm --no-deps migrate" run_in "$d" release.sh abc123
	grep -qF "docker start fakecontainerid" <<<"$out" || { fail $name "no hint that works: $out"; return; }
	pass $name
}

# rollback_over_0128_sets_delay_history_aside: the release before 0128 answers an error for a history
# row about a pause or a moved date. Rolling back over it sets the rows aside, before anything is
# replaced and again behind the older api; the next release forward puts them back between the api and
# the notifier.
case_delay_history() {
	local d name=rollback_over_0128_sets_delay_history_aside first api again notifier n
	# aaa111 ran before 0128 (applied 2026-12-02T09:59:00Z), bbb222 brought it, ccc333 came after.
	local applied log_lines
	applied="$(date -u -d 2026-12-02T09:59:00Z +%s)"
	log_lines="2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release
2026-12-02T09:58:30Z tag=bbb222 previous=aaa111 migrations=expand action=release-started
2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	d="$(new_dir)"
	echo "$log_lines" >"$d/releases.log"
	printf '%s\t%s\n' "_sqlx_migrations" "$applied" "step=set-aside" "4 history rows are set aside" >"$d/answers"
	FAKE_ANSWERS="$d/answers" run_in "$d" rollback.sh
	((status == 0)) || { fail $name "rollback failed: $out"; return; }
	n="$(grep -c -F 'step=set-aside' <<<"$log")"
	first="$(line_of 'step=set-aside')"
	api="$(line_of 'up -d --no-deps api')"
	again="$(grep -n -F 'step=set-aside' <<<"$log" | tail -n 1 | cut -d: -f1)"
	notifier="$(line_of 'up -d --no-deps notifier')"
	((n == 2 && first > 0 && first < api && api < again && again < notifier)) ||
		{ fail $name "set aside $n times at $first and $again, api $api, notifier $notifier"; return; }
	for n in "4 history rows" "reminders again" "across the whole project" "keep waiting" "does not open" "README.md, section 3"; do
		grep -qF "$n" <<<"$out" || { fail $name "the operator does not read '$n': $out"; return; }
	done
	# They cannot be set aside: nothing is replaced.
	d="$(new_dir)"
	echo "$log_lines" >"$d/releases.log"
	printf '%s\t%s\n' "_sqlx_migrations" "$applied" >"$d/answers"
	FAKE_FAIL="step=set-aside" FAKE_ANSWERS="$d/answers" run_in "$d" rollback.sh
	if ((status == 0)) || grep -q "up -d" <<<"$log"; then fail $name "rolled back although the rows are still there"; return; fi
	grep -qF "Nothing was changed" <<<"$out" || { fail $name "no word of why: $out"; return; }
	# Nor when the database does not say.
	FAKE_FAIL="_sqlx_migrations" run_in "$d" rollback.sh
	if ((status == 0)) || grep -q "up -d" <<<"$log"; then fail $name "rolled back without knowing"; return; fi
	# The older api never starts: the operator hears how to put them back.
	FAKE_UNHEALTHY=api FAKE_ANSWERS="$d/answers" run_in "$d" rollback.sh
	((status != 0)) || { fail $name "an unhealthy api was no failure"; return; }
	grep -qF "put them back by hand" <<<"$out" || { fail $name "no way back after a failed rollback: $out"; return; }
	# Both releases know the kinds: nothing is set aside, and nothing is said.
	d="$(new_dir)"
	{
		echo "$log_lines"
		echo "2026-12-03T10:00:00Z tag=ccc333 previous=bbb222 migrations=expand action=release"
	} >"$d/releases.log"
	printf '%s\t%s\n' "_sqlx_migrations" "$applied" >"$d/answers"
	FAKE_ANSWERS="$d/answers" run_in "$d" rollback.sh
	if ((status != 0)) || grep -qF "step=" <<<"$log" || grep -qF "reminders again" <<<"$out"; then fail $name "ccc333 -> bbb222: $out"; return; fi
	# A database from before 0128.
	printf '%s\t%s\n' "_sqlx_migrations" 0 >"$d/answers"
	FAKE_ANSWERS="$d/answers" run_in "$d" rollback.sh aaa111
	if ((status != 0)) || grep -qF "step=" <<<"$log"; then fail $name "without 0128: $out"; return; fi
	pass $name
}

# release_puts_delay_history_back
case_delay_history_back() {
	local d name=release_puts_delay_history_back put api notifier
	d="$(new_dir)"
	printf '%s\t%s\n' "app.rollback_history_held" t "step=put-back" "4 history rows are back" >"$d/answers"
	FAKE_ANSWERS="$d/answers" run_in "$d" release.sh bbb222
	((status == 0)) || { fail $name "release failed: $out"; return; }
	put="$(line_of 'step=put-back')"
	api="$(line_of 'up -d --no-deps api')"
	notifier="$(line_of 'up -d --no-deps notifier')"
	((api > 0 && put > api && notifier > put)) || { fail $name "api $api, put back $put, notifier $notifier"; return; }
	grep -qF "4 history rows are back" <<<"$out" || { fail $name "not said: $out"; return; }
	# It fails: the release goes on, loudly.
	FAKE_FAIL="step=put-back" FAKE_ANSWERS="$d/answers" run_in "$d" release.sh ccc333
	if ((status != 0)) || ! grep -qF "WARNING: the history rows" <<<"$out"; then fail $name "a failed put-back: $out"; return; fi
	# Nothing is set aside.
	printf '%s\t%s\n' "app.rollback_history_held" f >"$d/answers"
	FAKE_ANSWERS="$d/answers" run_in "$d" release.sh ddd444
	if ((status != 0)) || grep -qF "step=" <<<"$log"; then fail $name "put back nothing: $out"; return; fi
	pass $name
}

# --- round 2, 6.2: a changed Caddyfile is checked first and then really loaded -------------------
case_caddyfile() {
	local d name=release_checks_and_loads_a_changed_caddyfile validate backup migrate api recreate
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	validate="$(line_of 'caddy validate --config /etc/caddy/Caddyfile')"
	backup="$(line_of 'backup.sh --local-only')"
	migrate="$(line_of 'run --rm --no-deps migrate')"
	api="$(line_of 'up -d --no-deps api')"
	recreate="$(line_of 'up -d --no-deps --force-recreate caddy')"
	((validate > 0 && validate < backup && backup < migrate)) || { fail $name "validate at $validate, dump at $backup, migrate at $migrate"; return; }
	((recreate > api)) || { fail $name "Caddy with the old file was not recreated after the roll (at $recreate)"; return; }
	grep -F 'caddy validate' <<<"$log" | grep -q -- '-e ACME_EMAIL=ops@example.test' || { fail $name "validated without the ACME_EMAIL: $(grep -F 'caddy validate' <<<"$log")"; return; }
	if grep -q 'caddy reload' <<<"$log"; then fail $name "still reloads inside the old container"; return; fi
	# Caddy already runs this file: not recreated.
	FAKE_CADDY_CURRENT=1 run_in "$d" release.sh def456
	((status == 0)) || { fail $name "second release failed: $out"; return; }
	if grep -q -- '--force-recreate caddy' <<<"$log"; then fail $name "recreated a Caddy that runs the same file"; return; fi
	grep -q '^up -d --no-deps caddy ' <<<"$log" || { fail $name "caddy not started: $log"; return; }
	# Caddy refuses the file: nothing is touched, not even the dump.
	d="$(new_dir)"
	FAKE_FAIL="caddy validate" run_in "$d" release.sh abc123
	if ((status == 0)) || grep -qE "backup.sh|^pull|run --rm --no-deps migrate|^up -d|^stop" <<<"$log"; then
		fail $name "an invalid Caddyfile did not stop the release first ($status): $log"
		return
	fi
	grep -q "Caddy refuses deploy/Caddyfile" <<<"$out" || { fail $name "no message: $out"; return; }
	# An empty ACME_EMAIL for a real host: refused the same way, before anything.
	d="$(new_dir)"
	sed -i 's/^ACME_EMAIL=.*/ACME_EMAIL=/' "$d/.env"
	run_in "$d" release.sh abc123
	if ((status == 0)) || grep -qE "backup.sh|run --rm --no-deps migrate|^up -d" <<<"$log"; then fail $name "empty ACME_EMAIL: release went on"; return; fi
	# A Caddy that still has the old file after being recreated fails the release loudly.
	d="$(new_dir)"
	FAKE_CADDY_STALE=1 run_in "$d" release.sh abc123
	if ((status == 0)); then fail $name "a Caddy left on the old file passed"; return; fi
	grep -q "Caddy still does not run deploy/Caddyfile" <<<"$out" || { fail $name "no message for the stale Caddy: $out"; return; }
	pass $name
}

# --- round 2, 6.5: a migration that did not get its lock in 3 s is run again ----------------------
case_migrate_lock_retry() {
	local d name=release_runs_a_migration_again_after_a_lock_timeout n
	d="$(new_dir)"
	FAKE_FAIL="run --rm --no-deps migrate" FAKE_FAIL_STATUS=75 FAKE_FAIL_TIMES=2 run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "two lock timeouts then success failed the release: $out"; return; }
	n="$(grep -c 'run --rm --no-deps migrate' <<<"$log")"
	((n == 3)) || { fail $name "$n migrate runs, not 3"; return; }
	# Three in a row: the release stops before anything was rolled.
	d="$(new_dir)"
	FAKE_FAIL="run --rm --no-deps migrate" FAKE_FAIL_STATUS=75 run_in "$d" release.sh abc123
	((status == 75)) || { fail $name "three lock timeouts: exit $status"; return; }
	n="$(grep -c 'run --rm --no-deps migrate' <<<"$log")"
	((n == 3)) || { fail $name "$n migrate runs after three timeouts, not 3"; return; }
	if grep -q "up -d --no-deps api" <<<"$log"; then fail $name "api rolled after the migration failed"; return; fi
	# Any other failure is not retried.
	d="$(new_dir)"
	FAKE_FAIL="run --rm --no-deps migrate" FAKE_FAIL_TIMES=1 run_in "$d" release.sh abc123
	if ((status == 0)); then fail $name "a failed migration (exit 1) was retried into a release"; return; fi
	n="$(grep -c 'run --rm --no-deps migrate' <<<"$log")"
	((n == 1)) || { fail $name "exit 1 was retried ($n runs)"; return; }
	pass $name
}

# --- round 2, 6.4: deploy/.env says when the database may be ahead of its release ----------------
case_db_ahead() {
	local d name=env_records_when_the_database_is_ahead
	d="$(new_dir)"
	run_in "$d" release.sh aaa111
	run_in "$d" release.sh bbb222
	grep -qx "XP_MIGRATE_DB_AHEAD=0" "$d/.env" || { fail $name "a release did not write 0: $(grep AHEAD "$d/.env")"; return; }
	run_in "$d" rollback.sh
	((status == 0)) || { fail $name "rollback failed: $out"; return; }
	grep -qx "XP_MIGRATE_DB_AHEAD=1" "$d/.env" || { fail $name "a rollback did not write 1: $(grep AHEAD "$d/.env")"; return; }
	((1 == $(grep -c '^XP_MIGRATE_DB_AHEAD=' "$d/.env"))) || { fail $name "more than one line"; return; }
	grep -q "xp up -d --no-deps" <<<"$out" || { fail $name "the rollback does not say how to start one service: $out"; return; }
	# The next release migrates strict, whatever the file says, and writes 0 again.
	run_in "$d" release.sh ccc333
	((status == 0)) || { fail $name "release after the rollback failed: $out"; return; }
	grep -F 'run --rm --no-deps migrate' <<<"$log" | grep -q 'ahead=0\]' || { fail $name "release migrated leniently: $(grep -F migrate <<<"$log")"; return; }
	grep -qx "XP_MIGRATE_DB_AHEAD=0" "$d/.env" || { fail $name "release after the rollback did not write 0"; return; }
	# A release that fails after migrating leaves the old tag with a database ahead of it.
	FAKE_UNHEALTHY=api run_in "$d" release.sh ddd444
	((status != 0)) || { fail $name "the unhealthy release passed"; return; }
	grep -qx "XP_IMAGE_TAG=ccc333" "$d/.env" && grep -qx "XP_MIGRATE_DB_AHEAD=1" "$d/.env" ||
		{ fail $name "after a failure past the migration: $(grep -E 'TAG|AHEAD' "$d/.env")"; return; }
	# A restore starts the writers with it, and keeps it in the file.
	d="$(new_dir)"
	restore_answers "$d"
	echo "XP_IMAGE_TAG=abc123" >>"$d/.env"
	echo x >"$d/backup/local.dump"
	STDIN_TEXT=RESTORE FAKE_ANSWERS="$d/answers" run_in "$d" backup/restore.sh "$d/backup/local.dump"
	((status == 0)) || { fail $name "restore failed: $out"; return; }
	grep -F 'up -d web api worker-video worker-general' <<<"$log" | grep -q 'ahead=1\]' || { fail $name "restore started the writers strict: $(grep -F 'up -d' <<<"$log")"; return; }
	grep -qx "XP_MIGRATE_DB_AHEAD=1" "$d/.env" || { fail $name "restore did not write 1"; return; }
	pass $name
}

# --- round 3, 6.3: a migration that fails part way leaves a database that may be ahead ----------
case_failed_migrate_db_ahead() {
	local d name=a_failed_migration_marks_the_database_as_ahead
	d="$(new_dir)"
	FAKE_FAIL="run --rm --no-deps migrate" run_in "$d" release.sh abc123
	((status != 0)) || { fail $name "a failed migration was no failure"; return; }
	grep -qx "XP_MIGRATE_DB_AHEAD=1" "$d/.env" || { fail $name "not written: $(grep AHEAD "$d/.env")"; return; }
	grep -qF 'Start single services with `--no-deps`; fix the cause and run the release again.' <<<"$out" ||
		{ fail $name "the operator is not told: $out"; return; }
	# A failure before the migration says nothing of the kind.
	d="$(new_dir)"
	FAKE_FAIL="pull " run_in "$d" release.sh abc123
	((status != 0)) || { fail $name "a failed pull was no failure"; return; }
	if grep -q "AHEAD" "$d/.env" || grep -qF -- "--no-deps" <<<"$out"; then fail $name "marked before the migration: $out"; return; fi
	pass $name
}

# --- round 3, 6.4: 0144's UPDATE runs again once the new api serves -----------------------------
case_retag_bulk() {
	local d name=release_tags_the_bulk_changes_made_during_the_deploy retag api
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	retag="$(line_of 'task=retag-bulk')"
	api="$(line_of 'up -d --no-deps api')"
	((api > 0 && retag > api)) || { fail $name "api $api, retag $retag"; return; }
	# It fails: the release stands, loudly.
	d="$(new_dir)"
	FAKE_FAIL="task=retag-bulk" run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "a failed retag failed the release: $out"; return; }
	grep -qF "WARNING: the bulk status changes" <<<"$out" || { fail $name "no warning: $out"; return; }
	grep -q " tag=abc123 .*action=release$" "$d/releases.log" || { fail $name "release not recorded"; return; }
	pass $name
}

# --- round 4, 9.2: the retag runs right after the new api, so a later failure cannot skip it -------
case_retag_before_a_late_failure() {
	local d name=release_retags_before_the_rest_of_the_services retag api web
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	retag="$(line_of 'task=retag-bulk')"
	api="$(line_of 'up -d --no-deps api')"
	web="$(line_of 'up -d --no-deps web')"
	((api > 0 && retag > api && web > retag)) || { fail $name "api $api, retag $retag, web $web"; return; }
	# web never becomes healthy: the release fails, but the retag already ran.
	d="$(new_dir)"
	FAKE_UNHEALTHY=web run_in "$d" release.sh abc123
	((status != 0)) || { fail $name "an unhealthy web did not fail the release"; return; }
	(($(line_of 'task=retag-bulk') > 0)) || { fail $name "a late failure skipped the retag: $log"; return; }
	(($(line_of 'task=confirm-meetings') > 0)) || { fail $name "a late failure skipped confirm-meetings: $log"; return; }
	pass $name
}

# --- round 4, 9.2: 0146's backfill runs again once the new api serves -----------------------------
case_confirm_meetings() {
	local d name=release_confirms_the_meetings_booked_during_the_deploy confirm api
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	confirm="$(line_of 'task=confirm-meetings')"
	api="$(line_of 'up -d --no-deps api')"
	((api > 0 && confirm > api)) || { fail $name "api $api, confirm-meetings $confirm"; return; }
	# It fails: the release stands, loudly.
	d="$(new_dir)"
	FAKE_FAIL="task=confirm-meetings" run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "a failed confirm-meetings failed the release: $out"; return; }
	grep -qF "WARNING: the meetings booked during the release" <<<"$out" || { fail $name "no warning: $out"; return; }
	grep -qF "deploy/sql/confirm-meetings.sql" <<<"$out" || { fail $name "no command to run by hand: $out"; return; }
	grep -q " tag=abc123 .*action=release$" "$d/releases.log" || { fail $name "release not recorded"; return; }
	# The file is missing: a warning, not a failure, and nothing is run.
	d="$(new_dir)"
	rm "$d/sql/confirm-meetings.sql"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "a missing confirm-meetings.sql failed the release: $out"; return; }
	grep -qF "WARNING: the meetings booked during the release" <<<"$out" || { fail $name "no warning for a missing file: $out"; return; }
	(($(line_of 'task=confirm-meetings') == 0)) || { fail $name "ran a missing file"; return; }
	pass $name
}

# --- round 4, 9.2: a rollback runs both data fixes again at the end -------------------------------
case_rollback_backfills() {
	local d name=rollback_runs_the_data_fixes_again api retag confirm
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	((status == 0)) || { fail $name "rollback failed: $out"; return; }
	api="$(line_of 'up -d --no-deps api')"
	retag="$(line_of 'task=retag-bulk')"
	confirm="$(line_of 'task=confirm-meetings')"
	((api > 0 && retag > api && confirm > api)) || { fail $name "api $api, retag $retag, confirm $confirm"; return; }
	grep -F 'task=retag-bulk' <<<"$log" | grep -q "tag=aaa111" || { fail $name "not run with the target in effect: $log"; return; }
	# A failure warns; the rollback is done and recorded.
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	FAKE_FAIL="task=" run_in "$d" rollback.sh
	((status == 0)) || { fail $name "a failed data fix failed the rollback: $out"; return; }
	grep -qF "WARNING: the bulk status changes made during the rollback" <<<"$out" || { fail $name "no retag warning: $out"; return; }
	grep -qF "WARNING: the meetings booked during the rollback" <<<"$out" || { fail $name "no confirm warning: $out"; return; }
	tail -n 1 "$d/releases.log" | grep -q "action=rollback from=bbb222" || { fail $name "rollback not recorded"; return; }
	pass $name
}

# --- round 2, 6.3: a pre-release dump is not reported as the nightly backup -----------------------
case_local_dump_not_recorded() {
	local d name=local_dump_is_not_a_backup_run
	d="$(new_dir)"
	run_in "$d" backup/real-backup.sh --local-only
	((status == 0)) || { fail $name "backup.sh --local-only failed: $out"; return; }
	if grep -q "ops_record_backup" <<<"$log"; then fail $name "a local dump was recorded: $(grep ops_record <<<"$log")"; return; fi
	d="$(new_dir)"
	run_in "$d" backup/real-backup.sh
	((status == 0)) || { fail $name "backup.sh failed: $out"; return; }
	grep -q "ops_record_backup" <<<"$log" || { fail $name "the nightly dump was not recorded"; return; }
	pass $name
}

# --- round 5, 9.5: the data fixes the scripts run exist, and each skips a database whose migration
# never ran (a release stopped at an earlier migration, then rolled back) instead of failing ------
case_backfill_files_and_guards() {
	local name=data_fixes_exist_and_skip_an_unmigrated_database f files script guard update
	files="$(grep -ho 'run_backfill [a-z-]* [a-z-]*\.sql' "$deploy_src/release.sh" "$deploy_src/rollback.sh" | awk '{print $3}' | sort -u)"
	[[ -n "$files" ]] || { fail $name "no run_backfill lines found"; return; }
	# Files a branch still has to add (the scripts warn while one is missing); none now.
	local pending=" "
	for f in $files; do
		if [[ ! -f "$deploy_src/sql/$f" && "$pending" == *" $f "* ]]; then continue; fi
		[[ -f "$deploy_src/sql/$f" ]] || { fail $name "deploy/sql/$f is run by the release but missing"; return; }
		# Plain SQL: the api tests run these files with sqlx, which knows no psql meta-commands.
		if grep -q '^[[:space:]]*\\' "$deploy_src/sql/$f"; then fail $name "$f uses a psql meta-command"; return; fi
	done
	script="$deploy_src/sql/confirm-meetings.sql"
	guard="$(grep -n "attname = 'confirmed_at'" "$script" | head -n 1 | cut -d: -f1)"
	update="$(grep -n 'update app.sales_meetings' "$script" | head -n 1 | cut -d: -f1)"
	((${guard:-0} > 0 && ${update:-0} > guard)) || { fail $name "confirm-meetings.sql does not check confirmed_at before its UPDATE"; return; }
	grep -q "return;" "$script" || { fail $name "confirm-meetings.sql does not stop early"; return; }
	script="$deploy_src/sql/retag-bulk-entries.sql"
	guard="$(grep -n 'version = 144' "$script" | head -n 1 | cut -d: -f1)"
	update="$(grep -n 'update app.sales_timeline' "$script" | head -n 1 | cut -d: -f1)"
	((${guard:-0} > 0 && ${update:-0} > guard)) || { fail $name "retag-bulk-entries.sql does not check 0144 before its UPDATE"; return; }
	grep -q "return;" "$script" || { fail $name "retag-bulk-entries.sql does not stop early"; return; }
	script="$deploy_src/sql/ms-overdue-next-actions.sql"
	guard="$(grep -n "'confirmed_at'" "$script" | head -n 1 | cut -d: -f1)"
	update="$(grep -n 'update app.sales_people' "$script" | head -n 1 | cut -d: -f1)"
	((${guard:-0} > 0 && ${update:-0} > guard)) || { fail $name "ms-overdue-next-actions.sql does not check its columns before its UPDATE"; return; }
	grep -q "return;" "$script" || { fail $name "ms-overdue-next-actions.sql does not stop early"; return; }
	pass $name
}

# --- round 5, 9.2: a rollback that stops half-way says it is not done and to run it again ----------
case_rollback_not_done() {
	local d name=rollback_that_stops_says_run_it_again
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	FAKE_UNHEALTHY=web run_in "$d" rollback.sh
	((status != 0)) || { fail $name "an unhealthy web did not fail the rollback"; return; }
	grep -qF "rollback: NOT done" <<<"$out" || { fail $name "no 'NOT done': $out"; return; }
	grep -qF "run deploy/rollback.sh aaa111 again until it prints \"rollback to aaa111 done\"" <<<"$out" ||
		{ fail $name "no 'run it again': $out"; return; }
	grep -qF "Caddyfile" <<<"$out" || { fail $name "no word on backing out the Caddyfile first: $out"; return; }
	if grep -q "action=rollback" "$d/releases.log"; then fail $name "a stopped rollback was recorded"; return; fi
	# Run again (web healthy now): done, recorded.
	run_in "$d" rollback.sh aaa111
	((status == 0)) || { fail $name "the second run failed: $out"; return; }
	grep -qF "rollback to aaa111 done" <<<"$out" || { fail $name "no 'done' on the second run: $out"; return; }
	if grep -qF "NOT done" <<<"$out"; then fail $name "a finished rollback said NOT done"; return; fi
	pass $name
}

# --- round 6, 9.1: a rollback that stops after a FAILED release names what deploy/.env really holds
case_rollback_not_done_after_failed_release() {
	local d name=rollback_that_stops_after_a_failed_release_names_the_last_good_one env_tag
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	printf '\nXP_IMAGE_TAG=bbb222\n' >>"$d/.env"
	# ccc333 fails after its migration: release.sh records release-started and leaves .env alone.
	FAKE_UNHEALTHY=web run_in "$d" release.sh ccc333
	((status != 0)) || { fail $name "an unhealthy web did not fail the release"; return; }
	tail -n 1 "$d/releases.log" | grep -q " tag=ccc333 .*action=release-started" ||
		{ fail $name "no release-started line: $(cat "$d/releases.log")"; return; }
	env_tag="$(sed -n 's/^XP_IMAGE_TAG=//p' "$d/.env" | tail -n 1)"
	[[ "$env_tag" == bbb222 ]] || { fail $name "the failed release changed deploy/.env to $env_tag"; return; }
	# Back to an older release, and that stops too.
	FAKE_UNHEALTHY=web run_in "$d" rollback.sh aaa111
	((status != 0)) || { fail $name "an unhealthy web did not fail the rollback"; return; }
	grep -qF "deploy/.env and deploy/releases.log still name bbb222." <<<"$out" ||
		{ fail $name "does not name what deploy/.env holds (bbb222): $out"; return; }
	grep -qF "The failed release was ccc333" <<<"$out" || { fail $name "the failed release is not named apart: $out"; return; }
	if grep -qF "still name ccc333" <<<"$out"; then fail $name "names the failed release as in deploy/.env: $out"; return; fi
	# The default target after a failure is the last good release; the message says the same.
	FAKE_UNHEALTHY=web run_in "$d" rollback.sh
	((status != 0)) || { fail $name "an unhealthy web did not fail the default rollback"; return; }
	grep -qF "still name bbb222." <<<"$out" && grep -qF "The failed release was ccc333" <<<"$out" ||
		{ fail $name "default rollback after a failure: $out"; return; }
	grep -qF "run deploy/rollback.sh bbb222 again" <<<"$out" || { fail $name "no 'run it again' for bbb222: $out"; return; }
	# After an ordinary release no failed release is mentioned.
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	FAKE_UNHEALTHY=web run_in "$d" rollback.sh
	((status != 0)) || { fail $name "an unhealthy web did not fail the plain rollback"; return; }
	if grep -qF "failed release was" <<<"$out"; then fail $name "a failed release named after a good one: $out"; return; fi
	grep -qF "still name bbb222." <<<"$out" || { fail $name "plain rollback: $out"; return; }
	pass $name
}

# --- round 6, 9.1: over 0128, a stopped rollback to the release .env already starts does not say
# "put them back by hand"; to an older one it names the release in .env
case_rollback_not_done_held_after_failed_release() {
	local d name=stopped_rollback_over_0128_after_a_failed_release_says_the_right_way_back applied
	applied="$(date -u -d 2026-12-02T09:59:00Z +%s)"
	d="$(new_dir)"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T09:58:30Z tag=bbb222 previous=aaa111 migrations=expand action=release-started"
	} >"$d/releases.log"
	printf '\nXP_IMAGE_TAG=aaa111\n' >>"$d/.env"
	printf '%s\t%s\n' "_sqlx_migrations" "$applied" >"$d/answers"
	FAKE_UNHEALTHY=api FAKE_ANSWERS="$d/answers" run_in "$d" rollback.sh
	((status != 0)) || { fail $name "an unhealthy api was no failure"; return; }
	if grep -qF "put them back by hand" <<<"$out"; then fail $name "asks to put back rows aaa111 needs aside: $out"; return; fi
	grep -qF "set aside, as aaa111 needs them" <<<"$out" || { fail $name "no word on the rows: $out"; return; }
	grep -qF "still name aaa111." <<<"$out" && grep -qF "The failed release was bbb222" <<<"$out" ||
		{ fail $name "wrong names: $out"; return; }
	pass $name
}

# --- round 5, 9.9: after "Server lost", the README's releases.log line lets a later rollback come back
case_server_lost_log() {
	local d name=server_lost_line_makes_the_restored_release_a_rollback_target cmd
	cmd="$(grep -m1 "^ *printf '%s tag=%s previous=none migrations=expand action=release" "$deploy_src/backup/README.md")"
	[[ -n "$cmd" ]] || { fail $name "deploy/backup/README.md has no releases.log line for a lost server"; return; }
	d="$(new_dir)"
	cmd="${cmd//<sha>/aaa111}"
	cmd="${cmd//deploy\/releases.log/$d/releases.log}"
	bash -c "$cmd" || { fail $name "the README's line did not run: $cmd"; return; }
	run_in "$d" release.sh bbb222
	((status == 0)) || { fail $name "the next release failed: $out"; return; }
	grep -q " tag=bbb222 previous=aaa111 .*action=release$" "$d/releases.log" || { fail $name "the next release names no previous: $(cat "$d/releases.log")"; return; }
	run_in "$d" rollback.sh
	((status == 0)) || { fail $name "rollback to the restored release failed: $out"; return; }
	grep -qF "rollback to aaa111 done" <<<"$out" || { fail $name "not back on the restored release: $out"; return; }
	pass $name
}

# --- round 7, 7.2: B20's move runs again once the new api serves, and after a rollback -----------
case_b20_call_backs() {
	local d name=release_and_rollback_run_the_b20_fix_again api b20 web
	d="$(new_dir)"
	# The file is another area's (item 2.3); a stand-in where it is not on this branch yet.
	[[ -f "$d/sql/b20-call-backs.sql" ]] || echo "select 1;" >"$d/sql/b20-call-backs.sql"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	api="$(line_of 'up -d --no-deps api')"
	b20="$(line_of 'task=b20-call-backs')"
	web="$(line_of 'up -d --no-deps web')"
	((api > 0 && b20 > api && web > b20)) || { fail $name "release: api $api, b20 $b20, web $web"; return; }
	# It fails: the release stands, loudly, with the command to run by hand.
	d="$(new_dir)"
	[[ -f "$d/sql/b20-call-backs.sql" ]] || echo "select 1;" >"$d/sql/b20-call-backs.sql"
	FAKE_FAIL="task=b20-call-backs" run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "a failed B20 fix failed the release: $out"; return; }
	grep -qF "WARNING: the never-reached leads the old api made Call backs" <<<"$out" || { fail $name "no warning: $out"; return; }
	grep -qF "deploy/sql/b20-call-backs.sql" <<<"$out" || { fail $name "no command to run by hand: $out"; return; }
	grep -q " tag=abc123 .*action=release$" "$d/releases.log" || { fail $name "release not recorded"; return; }
	# The rollback runs it too, with the target in effect.
	d="$(new_dir)"
	[[ -f "$d/sql/b20-call-backs.sql" ]] || echo "select 1;" >"$d/sql/b20-call-backs.sql"
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	((status == 0)) || { fail $name "rollback failed: $out"; return; }
	api="$(line_of 'up -d --no-deps api')"
	b20="$(line_of 'task=b20-call-backs')"
	((api > 0 && b20 > api)) || { fail $name "rollback: api $api, b20 $b20"; return; }
	grep -F 'task=b20-call-backs' <<<"$log" | grep -q "tag=aaa111" || { fail $name "rollback: not run with the target in effect: $log"; return; }
	pass $name
}

# --- round 7, 7.2 (B22 yes): 0149's Meeting scheduled clean-up runs again after the api roll -----
case_meeting_scheduled() {
	local d name=release_and_rollback_run_the_meeting_scheduled_fix_again api ms od f
	d="$(new_dir)"
	# The files are other areas' (items 1.4, 2.3); stand-ins where they are not on this branch yet.
	for f in b20-call-backs meeting-scheduled; do [[ -f "$d/sql/$f.sql" ]] || echo "select 1;" >"$d/sql/$f.sql"; done
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	api="$(line_of 'up -d --no-deps api')"
	ms="$(line_of 'task=meeting-scheduled')"
	((api > 0 && ms > api)) || { fail $name "release: api $api, meeting-scheduled $ms"; return; }
	# 28 Dec: the overdue next actions 0149 skipped, after 0149's own clean-up.
	od="$(line_of 'task=ms-overdue')"
	((od > ms)) || { fail $name "release: meeting-scheduled $ms, ms-overdue $od"; return; }
	d="$(new_dir)"
	for f in b20-call-backs meeting-scheduled; do [[ -f "$d/sql/$f.sql" ]] || echo "select 1;" >"$d/sql/$f.sql"; done
	FAKE_FAIL="task=meeting-scheduled" run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "a failed clean-up failed the release: $out"; return; }
	grep -qF "WARNING: the Meeting scheduled leads the old api changed" <<<"$out" || { fail $name "no warning: $out"; return; }
	grep -qF "deploy/sql/meeting-scheduled.sql" <<<"$out" || { fail $name "no command to run by hand: $out"; return; }
	d="$(new_dir)"
	for f in b20-call-backs meeting-scheduled; do [[ -f "$d/sql/$f.sql" ]] || echo "select 1;" >"$d/sql/$f.sql"; done
	{
		echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release"
		echo "2026-12-02T10:00:00Z tag=bbb222 previous=aaa111 migrations=expand action=release"
	} >"$d/releases.log"
	run_in "$d" rollback.sh
	((status == 0)) || { fail $name "rollback failed: $out"; return; }
	api="$(line_of 'up -d --no-deps api')"
	ms="$(line_of 'task=meeting-scheduled')"
	((api > 0 && ms > api)) || { fail $name "rollback: api $api, meeting-scheduled $ms"; return; }
	od="$(line_of 'task=ms-overdue')"
	((od > ms)) || { fail $name "rollback: meeting-scheduled $ms, ms-overdue $od"; return; }
	pass $name
}

# --- round 7, 7.3: a release run again after one that stopped keeps every pre-release dump --------
case_rerun_keeps_dumps() {
	local d name=rerun_of_a_stopped_release_prunes_no_dump
	# A first release (empty log) and one after a finished release: the usual pruning dump.
	d="$(new_dir)"
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "release failed: $out"; return; }
	grep -qx "backup.sh --local-only" <<<"$log" || { fail $name "first release: $(grep '^backup.sh' <<<"$log")"; return; }
	d="$(new_dir)"
	echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release" >"$d/releases.log"
	run_in "$d" release.sh abc123
	grep -qx "backup.sh --local-only" <<<"$log" || { fail $name "after a finished release: $(grep '^backup.sh' <<<"$log")"; return; }
	# The migration failed: the log ends `release-started`. The run again prunes nothing.
	d="$(new_dir)"
	echo "2026-12-01T10:00:00Z tag=aaa111 previous=none migrations=expand action=release" >"$d/releases.log"
	FAKE_FAIL="run --rm --no-deps migrate" run_in "$d" release.sh abc123
	((status != 0)) || { fail $name "a failed migration did not fail the release"; return; }
	tail -n 1 "$d/releases.log" | grep -q "action=release-started$" || { fail $name "last line: $(tail -n 1 "$d/releases.log")"; return; }
	run_in "$d" release.sh abc123
	((status == 0)) || { fail $name "the run again failed: $out"; return; }
	grep -qx "backup.sh --local-only --no-prune" <<<"$log" || { fail $name "run again: $(grep '^backup.sh' <<<"$log")"; return; }
	# Once it succeeded, the next release prunes again.
	run_in "$d" release.sh def456
	grep -qx "backup.sh --local-only" <<<"$log" || { fail $name "after the run again succeeded: $(grep '^backup.sh' <<<"$log")"; return; }
	# backup.sh itself: --no-prune keeps every local dump; without it the three newest stay.
	d="$(new_dir)"
	mkdir -p "$d/backup/local"
	local i
	for i in 1 2 3 4; do
		: >"$d/backup/local/xperienz-2026120${i}T000000Z.dump"
		touch -d "2026-12-0${i} 00:00:00" "$d/backup/local/xperienz-2026120${i}T000000Z.dump"
	done
	run_in "$d" backup/real-backup.sh --local-only --no-prune
	((status == 0)) || { fail $name "backup.sh --local-only --no-prune failed: $out"; return; }
	[[ -f "$d/backup/local/xperienz-20261201T000000Z.dump" ]] || { fail $name "--no-prune removed the oldest dump"; return; }
	(($(ls -1 "$d/backup/local"/xperienz-*.dump | wc -l) == 5)) || { fail $name "--no-prune: $(ls -1 "$d/backup/local")"; return; }
	run_in "$d" backup/real-backup.sh --local-only
	((status == 0)) || { fail $name "backup.sh --local-only failed: $out"; return; }
	(($(ls -1 "$d/backup/local"/xperienz-*.dump | wc -l) == 3)) || { fail $name "--local-only kept: $(ls -1 "$d/backup/local")"; return; }
	[[ ! -f "$d/backup/local/xperienz-20261201T000000Z.dump" ]] || { fail $name "--local-only kept the oldest dump"; return; }
	# The nightly upload never skips pruning.
	run_in "$d" backup/real-backup.sh --no-prune
	((status == 64)) || { fail $name "--no-prune without --local-only: exit $status"; return; }
	pass $name
}

case_delay_history
case_delay_history_back
case_notifier_first
case_waiting_shares
case_small_server
# --- the api's and the workers' logs are saved before their containers are replaced --------------
case_logs_saved() {
	local d name=release_saves_logs_before_replacing svc saved file
	d="$(new_dir)"
	mkdir -p "$d/logs"
	echo old | gzip >"$d/logs/20200101T000000Z-api.log.gz"
	touch -t 202001010000 "$d/logs/20200101T000000Z-api.log.gz"
	run_in "$d" release.sh abc123
	if ((status != 0)); then fail $name "release failed: $out"; return; fi
	for svc in api worker-video worker-general; do
		saved="$(line_of "logs --no-color --timestamps $svc")"
		if ((saved == 0 || saved >= $(line_of "up -d --no-deps $svc"))); then fail $name "$svc not saved before it was replaced"; return; fi
		file="$(ls "$d"/logs/*-"$svc".log.gz 2>/dev/null | tail -n 1)"
		[[ -n "$file" && "$(gzip -dc "$file")" == "a line of the old $svc log" ]] || { fail $name "no saved log of $svc"; return; }
	done
	[[ ! -e "$d/logs/20200101T000000Z-api.log.gz" ]] || { fail $name "a log older than 14 days was kept"; return; }
	# Over the size cap the oldest go, and a failed save does not fail the release.
	head -c 2000000 /dev/urandom >"$d/logs/20000101T000000Z-api.log.gz"
	XP_LOG_KEEP_MB=1 FAKE_FAIL="logs --no-color" run_in "$d" release.sh bbb222
	if ((status != 0)); then fail $name "a failed log save failed the release: $out"; return; fi
	grep -q "log was not saved" <<<"$out" || { fail $name "no warning: $out"; return; }
	[[ ! -e "$d/logs/20000101T000000Z-api.log.gz" ]] || { fail $name "the size cap was not applied"; return; }
	pass $name
}

case_failed_migrate
case_order
case_roll_all_api_image_services
case_rollback
case_rollback_after_a_repeat
case_rollback_contract
case_rollback_contract_order
case_bad_env
case_release_started
case_contract_after_target
case_failed_contract
case_rollback_previous
case_persist_tag
case_postgres_tag
case_first_deploy
case_restore_tag
case_roll_with_slow_service_list
case_restore_order
case_restore_switch_wal
case_restore_time
case_restore_reset_settings
case_restore_notifier
case_early_probe
case_restore_future
case_backup_secret
case_caddyfile
case_migrate_lock_retry
case_failed_migrate_db_ahead
case_retag_bulk
case_retag_before_a_late_failure
case_confirm_meetings
case_rollback_backfills
case_db_ahead
case_local_dump_not_recorded
case_backfill_files_and_guards
case_rollback_not_done
case_rollback_not_done_after_failed_release
case_rollback_not_done_held_after_failed_release
case_server_lost_log
case_b20_call_backs
case_meeting_scheduled
case_rerun_keeps_dumps
case_logs_saved

echo "release-selftest: $passes passed, $fails failed"
((fails == 0))
