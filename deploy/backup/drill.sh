#!/usr/bin/env bash
# The restore drill (Plan 8 H8, D20): proves, without touching the live stack, that the backups
# can really be restored and that a deleted final can be recovered. Run it after the first base
# backup, then every quarter and before the launch (docs/operations/launch-checklist.md).
#
#   deploy/backup/drill.sh                                 # latest base backup + WAL, checks, un-hide drill
#   deploy/backup/drill.sh --pitr "2026-12-02 10:15:00+05:30"   # the state at that moment (time and zone required)
#   deploy/backup/drill.sh --unhide-final <file-id>        # also check that file's original is recoverable
#   deploy/backup/drill.sh --unhide-final <file-id> --apply     # ...and really un-hide it
#   deploy/backup/drill.sh --selftest                      # the script's own tests (no Docker needed)
#
# Other flags: --dump <file> (the pg_dump to compare; default the newest in deploy/backup/local),
# --skip-dump, --keep (leave the drill stack running to look around; remove it with
# `docker compose -p xperienz-drill -f deploy/backup/docker-compose.drill.yml down -v`),
# --project <name> (must be xperienz-drill or xperienz-drill-<suffix>; never the live project).
#
# What it does:
#   1. fetches the chosen base backup (or the newest) into a fresh database in the compose project
#      xperienz-drill (own network and volume, no published ports, archiving off), replays the WAL
#      to the target, starts it and waits until it has left recovery: the time this takes is the
#      RTO; the API image is the release in deploy/.env (XP_IMAGE_TAG);
#   2. runs the current migrations on it;
#   3. runs drill-checks.sql (migration version, row counts, newest audit event, privacy_reapply);
#   4. restores the newest pg_dump into a second drill database and compares the counts;
#   5. the un-hide drill on the media bucket: uploads drill/sentinel-<utc>, hides it with an
#      ordinary S3 delete, shows that reading fails, un-hides it, shows that reading works, and
#      removes the sentinel. With --unhide-final it also checks, from the restored database row,
#      that the final's original object is listed as a hidden version that can be un-hidden;
#   6. prints the timings, tears the drill stack down and records ONE row in app.ops_backup_runs
#      (kind drill) in the live database; nothing else is written to it.
# The media bucket is reached with STORAGE_* from deploy/.env (override with DRILL_S3_ENDPOINT,
# DRILL_S3_BUCKET, DRILL_S3_ACCESS_KEY_ID, DRILL_S3_SECRET_ACCESS_KEY, DRILL_S3_REGION).
# Un-hiding by hand: scripts/b2-bucket.ps1 -Unhide -Key <object key>, or the B2 web UI
# (Browse Files > Show all versions > the object > delete the "hide" entry).
# walg_restore_script comes from lib/backup-common.sh; compose is used by record_backup there.
# shellcheck disable=SC2154,SC2034
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="${XP_ENV_FILE:-$deploy/.env}"
dk="${XP_DOCKER:-docker}"
drill_file="$here/docker-compose.drill.yml"
aws_image="amazon/aws-cli:2.42.5@sha256:4e569d37c0b93893f660946f9b00a442b1172b1c4ba86338a3a1af3937ed62b5" # amazon/aws-cli:2.42.5
project="xperienz-drill"
pitr="latest"
unhide_final=""
apply=false
keep=false
skip_dump=false
dump_file=""
selftest=false

while [[ $# -gt 0 ]]; do
	case "$1" in
	--pitr) pitr="${2:?a time with a time zone, or latest}"; shift 2 ;;
	--unhide-final) unhide_final="${2:?a file id}"; shift 2 ;;
	--apply) apply=true; shift ;;
	--keep) keep=true; shift ;;
	--skip-dump) skip_dump=true; shift ;;
	--dump) dump_file="${2:?a dump file}"; shift 2 ;;
	--project) project="${2:?a compose project name}"; shift 2 ;;
	--selftest) selftest=true; shift ;;
	-h | --help)
		sed -n '2,/^set -euo/p' "$0" | sed -e '/^set -euo/d' -e 's/^# \{0,1\}//'
		exit 0
		;;
	*) echo "unknown flag: $1" >&2; exit 64 ;;
	esac
done

# --- Self-test ---------------------------------------------------------------------------------
if $selftest; then
	fails=0
	check() { if "$@"; then echo "ok   $CASE"; else echo "FAIL $CASE"; fails=$((fails + 1)); fi; }
	tmp="$(mktemp -d)"
	trap 'rm -rf "$tmp"' EXIT
	printf 'XP_IMAGE_TAG=abc123
' >"$tmp/env"
	fake="$deploy/tests/fake-compose.sh"

	CASE=drill_refuses_live_project_name
	refused() {
		local p out status
		for p in xperienz xperienz-prod live xperienz-drillx; do
			: >"$tmp/calls.log"
			set +e
			out="$(FAKE_LOG="$tmp/calls.log" XP_DOCKER="$fake" XP_ENV_FILE="$tmp/env" bash "$0" --project "$p" 2>&1)"
			status=$?
			set -e
			[[ $status -eq 64 ]] || { echo "project '$p': exit $status, expected 64" >&2; return 1; }
			[[ "$out" == *"never the live project"* ]] || { echo "project '$p': no refusal message" >&2; return 1; }
			[[ ! -s "$tmp/calls.log" ]] || { echo "project '$p': docker was called" >&2; return 1; }
		done
	}
	check refused

	CASE=drill_tears_down_on_failure
	tears_down() {
		local status
		: >"$tmp/calls.log"
		set +e
		FAKE_LOG="$tmp/calls.log" FAKE_FAIL="run --rm" XP_DOCKER="$fake" XP_ENV_FILE="$tmp/env" bash "$0" --skip-dump >/dev/null 2>&1
		status=$?
		set -e
		[[ $status -ne 0 ]] || { echo "the drill succeeded although a step failed" >&2; return 1; }
		grep -q "down -v --remove-orphans" "$tmp/calls.log" || { echo "no teardown after the failure" >&2; return 1; }
		# Nothing was ever started in the live project.
		! grep -q "^up -d" "$tmp/calls.log" || { echo "something was started after the failing step" >&2; return 1; }
	}
	check tears_down

	CASE=drill_keep_leaves_the_stack
	keeps() {
		: >"$tmp/calls.log"
		set +e
		FAKE_LOG="$tmp/calls.log" FAKE_FAIL="run --rm" XP_DOCKER="$fake" XP_ENV_FILE="$tmp/env" bash "$0" --skip-dump --keep >/dev/null 2>&1
		set -e
		! grep -q "down -v" "$tmp/calls.log"
	}
	check keeps

	# Fix round C-11: a day without a time of day, or a time without a zone, is refused.
	CASE=drill_refuses_time_without_time_of_day_or_zone
	needs_time() {
		local t status
		for t in "2026-12-02+05:30" "2026-12-02 Z" "2026-12-02" "2026-12-02 10:15:00"; do
			: >"$tmp/calls.log"
			set +e
			FAKE_LOG="$tmp/calls.log" XP_DOCKER="$fake" XP_ENV_FILE="$tmp/env" bash "$0" --pitr "$t" >/dev/null 2>&1
			status=$?
			set -e
			[[ $status -eq 64 ]] || { echo "'$t': exit $status, expected 64" >&2; return 1; }
			[[ ! -s "$tmp/calls.log" ]] || { echo "'$t': docker was called" >&2; return 1; }
		done
	}
	check needs_time

	# Fix round C-10: the latest finish time at or before the target wins, whatever the listing's
	# order; an entry whose finish time cannot be read is skipped.
	CASE=pick_base_takes_the_latest_finished_before_target
	picks() {
		(
			env_file="$tmp/env"
			compose=(false)
			# shellcheck source=../lib/backup-common.sh
			. "$deploy/lib/backup-common.sh"
			walg() { echo '[{"backup_name":"base_B","finish_time":"2026-11-30T20:45:10Z"},{"backup_name":"base_C","finish_time":"garbage"},{"backup_name":"base_D","finish_time":"2026-12-01T20:45:10Z"},{"backup_name":"base_A","finish_time":"2026-11-29T20:45:10Z"}]'; }
			local got
			got="$(pick_base "2026-12-01 10:00:00+05:30")"
			[[ "$got" == base_B ]] || { echo "target 1 Dec 10:00 IST: got '$got', expected base_B" >&2; return 1; }
			got="$(pick_base latest)"
			[[ "$got" == base_D ]] || { echo "latest: got '$got', expected base_D" >&2; return 1; }
			got="$(pick_base "2026-11-01 00:00:00Z")"
			[[ -z "$got" ]] || { echo "before every backup: got '$got', expected nothing" >&2; return 1; }
		)
	}
	check picks

	# Fix round C-7: the restored server must have left recovery (pg_is_in_recovery() = f)
	# before the migrations run and the RTO clock stops; a server that never does fails the drill.
	CASE=drill_waits_for_promotion_before_migrate
	waits() {
		local rec mig status
		printf '%s\t%s\n' "backup-list --detail --json" '[{"backup_name":"base_B","finish_time":"2026-11-30T20:45:10Z"}]' \
			"pg_is_in_recovery()" "t" "pg_is_in_recovery()" "t" "pg_is_in_recovery()" "f" >"$tmp/answers"
		: >"$tmp/calls.log"
		set +e
		FAKE_LOG="$tmp/calls.log" FAKE_ANSWERS="$tmp/answers" XP_DOCKER="$fake" XP_ENV_FILE="$tmp/env" DRILL_WAIT_STEP=1 \
			bash "$0" --skip-dump >/dev/null 2>&1
		set -e
		rec="$(grep -c -F 'pg_is_in_recovery()' "$tmp/calls.log")"
		mig="$(grep -n -F -m1 'run --rm -T drill-migrate' "$tmp/calls.log" | cut -d: -f1)"
		((rec >= 3)) || { echo "asked pg_is_in_recovery() $rec times, expected 3" >&2; return 1; }
		[[ -n "$mig" ]] || { echo "no migration after promotion" >&2; return 1; }
		(($(grep -n -F 'pg_is_in_recovery()' "$tmp/calls.log" | tail -n 1 | cut -d: -f1) < mig)) || { echo "migrated before promotion" >&2; return 1; }
		grep -F 'run --rm -T drill-migrate' "$tmp/calls.log" | grep -q 'tag=abc123' || { echo "migrate not on the release tag" >&2; return 1; }
		# Never promoted: fails without migrating.
		printf '%s\t%s\n' "backup-list --detail --json" '[{"backup_name":"base_B","finish_time":"2026-11-30T20:45:10Z"}]' \
			"pg_is_in_recovery()" "t" >"$tmp/answers"
		: >"$tmp/calls.log"
		set +e
		FAKE_LOG="$tmp/calls.log" FAKE_ANSWERS="$tmp/answers" XP_DOCKER="$fake" XP_ENV_FILE="$tmp/env" DRILL_WAIT_STEP=1 DRILL_WAIT_SECS=2 \
			bash "$0" --skip-dump >/dev/null 2>&1
		status=$?
		set -e
		[[ $status -ne 0 ]] || { echo "the drill passed although recovery never ended" >&2; return 1; }
		! grep -q 'drill-migrate' "$tmp/calls.log" || { echo "migrated a database still in recovery" >&2; return 1; }
	}
	check waits

	# Fix round C-1: the drill migrates with the release this server runs, never :latest.
	CASE=drill_needs_the_release_tag
	needs_tag() {
		local status
		: >"$tmp/noenv"
		: >"$tmp/calls.log"
		set +e
		FAKE_LOG="$tmp/calls.log" XP_DOCKER="$fake" XP_ENV_FILE="$tmp/noenv" bash "$0" --skip-dump >/dev/null 2>&1
		status=$?
		set -e
		[[ $status -ne 0 ]] || { echo "ran without XP_IMAGE_TAG" >&2; return 1; }
		! grep -q 'drill-migrate\|^run ' "$tmp/calls.log" || { echo "started containers without XP_IMAGE_TAG" >&2; return 1; }
	}
	check needs_tag

	echo "drill --selftest: $fails failure(s)"
	((fails == 0))
	exit $?
fi

# --- Guards ------------------------------------------------------------------------------------
if [[ ! "$project" =~ ^xperienz-drill(-[a-z0-9]+)?$ ]]; then
	echo "drill: the compose project must be xperienz-drill (or xperienz-drill-<suffix>), never the live project (got '$project')" >&2
	exit 64
fi
# The live stack: only used to report the outcome (one ops_backup_runs row).
compose=("$dk" compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
# shellcheck source=../lib/backup-common.sh
. "$deploy/lib/backup-common.sh"

if [[ "$pitr" != "latest" ]]; then
	valid_pitr_time "$pitr" || { echo "drill: the --pitr time needs a day, a time and a time zone, e.g. \"2026-12-02 10:15:00+05:30\"" >&2; exit 64; }
fi
[[ -f "$env_file" ]] || { echo "drill: $env_file not found" >&2; exit 66; }
# Fix round C-1: the drill migrates with the release this server runs (XP_IMAGE_TAG in
# deploy/.env, written by release.sh), never :latest.
use_release_tags

dc() { "$dk" compose -p "$project" -f "$drill_file" --env-file "$env_file" "$@"; }
psql_drill() { dc exec -T drill-postgres psql -U postgres -v ON_ERROR_STOP=1 -qtA "$@"; }
# xp-walg inside a throwaway container of the drill's image (works while the live database is down).
walg() { dc run --rm --no-deps -T --user postgres --entrypoint xp-walg drill-postgres "$@" </dev/null; }

stamp() { date +%s; }
t_start="$(stamp)"
started=false
ok=false
on_exit() {
	local status=$?
	if $keep; then
		echo "drill: --keep: the stack is still running. Remove it with: docker compose -p $project -f $drill_file down -v" >&2
	else
		dc down -v --remove-orphans >/dev/null 2>&1 || echo "drill: could not remove the drill stack: run docker compose -p $project down -v" >&2
	fi
	if $started; then
		if $ok; then
			record_backup drill true "" "restore drill ok in $(($(stamp) - t_start))s"
		else
			record_backup drill false "" "restore drill FAILED (exit $status)"
		fi
	fi
	if ! $ok && [[ $status -ne 0 ]]; then
		echo "drill FAILED (exit $status)" >&2
	fi
}
trap on_exit EXIT

say() { printf '[%s] %s\n' "$(date -u +%FT%TZ)" "$*"; }

# --- 1. Fetch, replay, start -------------------------------------------------------------------
say "drill: project $project, target: $pitr"
started=true
base="$(pick_base "$pitr")"
[[ -n "$base" ]] || { echo "drill: no base backup finished before $pitr (run deploy/backup/basebackup.sh first)" >&2; exit 66; }
[[ "$pitr" == "latest" ]] || pitr="$(numeric_offset_time "$pitr")"
say "base backup: $base (target $pitr)"
t0="$(stamp)"
dc run --rm --no-deps -T --user root --entrypoint bash drill-postgres -c "$walg_restore_script" drill "$base" "$pitr" </dev/null
dc up -d --wait --wait-timeout "${DRILL_WAIT_SECS:-3600}" drill-postgres
# Fix round C-7: "healthy" only means it accepts connections, which a server still replaying WAL
# does (read-only). Wait until it has left recovery (promoted) before migrating and before
# stopping the clock.
waited=0
until [[ "$(psql_drill -d postgres -c 'select pg_is_in_recovery()' </dev/null 2>/dev/null | tr -d '[:space:]')" == "f" ]]; do
	if ((waited >= ${DRILL_WAIT_SECS:-3600})); then
		echo "drill: the restored database is still in recovery after ${DRILL_WAIT_SECS:-3600}s" >&2
		exit 1
	fi
	sleep "${DRILL_WAIT_STEP:-3}"
	waited=$((waited + ${DRILL_WAIT_STEP:-3}))
done
t_restore=$(($(stamp) - t0))
say "restored and recovered in ${t_restore}s"

# --- 2. Migrations -----------------------------------------------------------------------------
t0="$(stamp)"
dc run --rm -T drill-migrate </dev/null
t_migrate=$(($(stamp) - t0))

# --- 3. Checks ---------------------------------------------------------------------------------
say "checks on the restored database"
checks_main="$(dc exec -T drill-postgres psql -q -U postgres -d xperienz -f - <"$here/drill-checks.sql")"
echo "$checks_main" | sed 's/^/  /'
grep -q '^migration_version|[0-9]' <<<"$checks_main" || { echo "drill: no migration version in the restored database" >&2; exit 1; }
grep -q '^count|app.users|[0-9]' <<<"$checks_main" || { echo "drill: the restored database has no app.users" >&2; exit 1; }

# --- 4. The newest pg_dump into a second database ----------------------------------------------
dump_note="skipped"
if ! $skip_dump; then
	if [[ -z "$dump_file" ]]; then
		# shellcheck disable=SC2012
		dump_file="$(ls -1t "$here"/local/xperienz-*.dump 2>/dev/null | head -n 1 || true)"
	fi
	if [[ -n "$dump_file" && -s "$dump_file" ]]; then
		say "restoring $(basename "$dump_file") into a second drill database"
		psql_drill -d postgres -c "create database xperienz_dump owner xp_migrator" </dev/null
		dc exec -T drill-postgres pg_restore -U postgres -d xperienz_dump --exit-on-error --no-owner --role=xp_migrator <"$dump_file"
		checks_dump="$(dc exec -T drill-postgres psql -q -U postgres -d xperienz_dump -f - <"$here/drill-checks.sql")"
		if diff <(grep '^count|' <<<"$checks_main") <(grep '^count|' <<<"$checks_dump") >/dev/null; then
			dump_note="restored; row counts identical to the base backup restore"
		else
			dump_note="restored; row counts differ from the base backup restore (expected when they are from different moments):"
			diff <(grep '^count|' <<<"$checks_main") <(grep '^count|' <<<"$checks_dump")  | sed 's/^/    /' || true
		fi
	else
		dump_note="no pg_dump found in deploy/backup/local: run deploy/backup/backup.sh --local-only first"
		echo "drill: $dump_note" >&2
	fi
fi
say "pg_dump copy: $dump_note"

# --- 5. The un-hide drill ----------------------------------------------------------------------
s3_endpoint="$(setting DRILL_S3_ENDPOINT "$(setting STORAGE_ENDPOINT)")"
s3_bucket="$(setting DRILL_S3_BUCKET "$(setting STORAGE_BUCKET)")"
s3_region="$(setting DRILL_S3_REGION "$(setting STORAGE_REGION us-east-1)")"
s3_key_id="$(setting DRILL_S3_ACCESS_KEY_ID "$(setting STORAGE_ACCESS_KEY_ID)")"
s3_secret="$(setting DRILL_S3_SECRET_ACCESS_KEY "$(setting STORAGE_SECRET_ACCESS_KEY)")"
[[ -n "$s3_endpoint" && -n "$s3_bucket" && -n "$s3_key_id" && -n "$s3_secret" ]] || {
	echo "drill: the media bucket is not configured (STORAGE_* or DRILL_S3_* in deploy/.env)" >&2
	exit 1
}
# The AWS CLI in a container; credentials travel by environment, never on a command line.
s3() {
	(
# It reads stdin only when S3_I=1 is set for the call (else it would eat a loop or terminal input).
		export AWS_ACCESS_KEY_ID="$s3_key_id" AWS_SECRET_ACCESS_KEY="$s3_secret" AWS_DEFAULT_REGION="$s3_region"
		export AWS_EC2_METADATA_DISABLED=true AWS_REQUEST_CHECKSUM_CALCULATION=when_required AWS_RESPONSE_CHECKSUM_VALIDATION=when_required
		"$dk" run --rm ${S3_I:+-i} -e AWS_ACCESS_KEY_ID -e AWS_SECRET_ACCESS_KEY -e AWS_DEFAULT_REGION -e AWS_EC2_METADATA_DISABLED \
			-e AWS_REQUEST_CHECKSUM_CALCULATION -e AWS_RESPONSE_CHECKSUM_VALIDATION \
			"$aws_image" --endpoint-url "$s3_endpoint" "$@"
	)
}
# Whether the object can be read (head-object succeeds).
readable() { s3 s3api head-object --bucket "$s3_bucket" --key "$1" >/dev/null 2>&1; }
# The version id of the delete marker that currently hides $1, or nothing.
hiding_marker() {
	s3 s3api list-object-versions --bucket "$s3_bucket" --prefix "$1" \
		--query "DeleteMarkers[?Key==\`$1\` && IsLatest==\`true\`].VersionId | [0]" --output text 2>/dev/null | grep -v '^None$' || true
}
has_versions() {
	local n
	n="$(s3 s3api list-object-versions --bucket "$s3_bucket" --prefix "$1" --query "length(Versions[?Key==\`$1\`])" --output text 2>/dev/null || echo 0)"
	[[ "$n" =~ ^[0-9]+$ ]] && ((n > 0))
}
unhide() {
	local marker
	marker="$(hiding_marker "$1")"
	[[ -n "$marker" ]] || return 1
	s3 s3api delete-object --bucket "$s3_bucket" --key "$1" --version-id "$marker" >/dev/null
}

t0="$(stamp)"
sentinel="drill/sentinel-$(date -u +%Y%m%dT%H%M%SZ)"
say "un-hide drill: sentinel $sentinel in the media bucket"
printf 'xperienz restore drill\n' | S3_I=1 s3 s3 cp - "s3://$s3_bucket/$sentinel" >/dev/null
readable "$sentinel" || { echo "drill: the sentinel cannot be read after upload" >&2; exit 1; }
s3 s3api delete-object --bucket "$s3_bucket" --key "$sentinel" >/dev/null
if readable "$sentinel"; then echo "drill: the sentinel is still readable after the delete: the bucket does not keep hidden versions" >&2; exit 1; fi
echo "  hidden by an S3 delete: reading fails (as a deleted final does)"
unhide "$sentinel" || { echo "drill: found no delete marker to remove for the sentinel (is bucket versioning on?)" >&2; exit 1; }
readable "$sentinel" || { echo "drill: the sentinel is still unreadable after un-hiding" >&2; exit 1; }
echo "  un-hidden by removing the delete marker: reading works again"
# Remove every version of the sentinel (the drill leaves nothing behind).
s3 s3api list-object-versions --bucket "$s3_bucket" --prefix "$sentinel" \
	--query 'Versions[].VersionId' --output text 2>/dev/null | tr '\t' '\n' | { grep -v '^None$' || true; } |
	while IFS= read -r v; do
		[[ -n "$v" ]] && s3 s3api delete-object --bucket "$s3_bucket" --key "$sentinel" --version-id "$v" >/dev/null
	done
t_unhide=$(($(stamp) - t0))

if [[ -n "$unhide_final" ]]; then
	[[ "$unhide_final" =~ ^[0-9a-fA-F-]{36}$ ]] || { echo "drill: --unhide-final needs a file id (uuid)" >&2; exit 64; }
	key="$(psql_drill -d xperienz -v "fid=$unhide_final" <<<"select object_key from app.files where id = :'fid'::uuid" | head -n 1)"
	[[ -n "$key" ]] || { echo "drill: no file $unhide_final in the restored database (the backup is older than the file?)" >&2; exit 1; }
	say "final $unhide_final: its row is in the restored database; original object key $key"
	if readable "$key"; then
		echo "  the original is readable in the bucket: it is not deleted (nothing to un-hide)"
	else
		marker="$(hiding_marker "$key")"
		if [[ -z "$marker" ]]; then
			echo "drill: the original is neither readable nor hidden: it is gone for good (older than the bucket's 30 days?)" >&2
			exit 1
		fi
		has_versions "$key" || { echo "drill: the object is hidden but no earlier version is listed" >&2; exit 1; }
		echo "  hidden: a delete marker over earlier version(s): it can be un-hidden"
		if $apply; then
			unhide "$key"
			readable "$key" || { echo "drill: still unreadable after un-hiding" >&2; exit 1; }
			echo "  un-hidden (--apply): readable again. Clear the file's deletion in the database next (deploy/backup/README.md)."
		else
			echo "  (checked only: add --apply to un-hide it for real, or run scripts/b2-bucket.ps1 -Unhide -Key '$key')"
		fi
	fi
fi

# --- 6. Report ---------------------------------------------------------------------------------
total=$(($(stamp) - t_start))
echo
echo "drill: timings (RTO)"
echo "  fetch + WAL replay + start : ${t_restore}s"
echo "  migrations                 : ${t_migrate}s"
echo "  un-hide drill              : ${t_unhide}s"
echo "  total                      : ${total}s"
ok=true
