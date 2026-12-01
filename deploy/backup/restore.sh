#!/usr/bin/env bash
# Restore the database (see README.md, "Restore"). Two ways:
#
#   Point in time, from the WAL-G archive (the primary backup; Plan 8 H8):
#     deploy/backup/restore.sh --pitr "2026-12-02 10:15:00+05:30"   # the state at that moment
#     deploy/backup/restore.sh --pitr latest                        # everything archived
#     deploy/backup/restore.sh --list-backups
#   The time MUST carry a time zone (+05:30 for IST, Z for UTC). The newest base backup that
#   finished before it is fetched, the archived WAL is replayed up to the moment, and the
#   database is promoted. The old data directory is kept next to the new one (printed).
#
#   From a pg_dump file (the independent copy):
#     deploy/backup/restore.sh deploy/backup/local/xperienz-20261201T021500Z.dump
#     deploy/backup/restore.sh --from-bucket xperienz-20261201T021500Z.dump
#     deploy/backup/restore.sh --list-bucket
#
# Both stop api, web and the media workers (nothing may write during the restore), take a safety
# dump of what is about to be replaced, ask for the word RESTORE, replace the database, carry the
# privacy log across and re-apply every recorded erasure and note redaction (a restore brings old
# personal data back; app.privacy_reapply puts the erasures back), then start the writers again.
# The roles (xp_app, xp_migrator, xp_worker) are not part of a dump: they exist from the first
# initialisation of the data directory (or deploy/roles/add-worker-role.sql); a point-in-time
# restore brings them with it.
#
#   --skip-safety   (with --pitr only) do not dump the current database first: for when it can no
#                   longer be dumped. The privacy log of the live database is then NOT carried over:
#                   run the steps of docs/operations/personal-data.md afterwards.
# shellcheck disable=SC2154
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="$deploy/.env"
compose=(docker compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
rclone_image="rclone/rclone:1.71@sha256:3103526c506266a9ecdf064efe99bf3677d92ef6407af124d8c56b4f49cbaa51" # rclone/rclone:1.71
# Everything that writes to the database: stopped before the restore, started after it.
writers=(web api worker-video worker-general)
# shellcheck source=../lib/backup-common.sh
. "$deploy/lib/backup-common.sh"

rclone() {
	docker run --rm \
		-e RCLONE_CONFIG_DEST_TYPE=s3 \
		-e RCLONE_CONFIG_DEST_PROVIDER=Other \
		-e RCLONE_CONFIG_DEST_ENDPOINT="$(setting BACKUP_S3_ENDPOINT)" \
		-e RCLONE_CONFIG_DEST_ACCESS_KEY_ID="$(setting BACKUP_S3_ACCESS_KEY_ID)" \
		-e RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY="$(setting BACKUP_S3_SECRET_ACCESS_KEY)" \
		-v "$here/local:/data" \
		"$rclone_image" "$@"
}
remote="dest:$(setting BACKUP_S3_BUCKET)/$(setting BACKUP_S3_PREFIX xperienz)"
walg() { "${compose[@]}" exec -T -u postgres postgres xp-walg "$@" </dev/null; }

mode=dump
pitr_target=""
skip_safety=false
dump=""
while [[ $# -gt 0 ]]; do
	case "$1" in
	--list-bucket)
		rclone lsl "$remote/"
		exit 0
		;;
	--list-backups)
		walg backup-list --detail
		exit 0
		;;
	--from-bucket)
		name="${2:?name of the dump in the bucket}"
		mkdir -p "$here/local"
		rclone copyto "$remote/$name" "/data/$name"
		dump="$here/local/$name"
		shift 2
		;;
	--pitr)
		mode=pitr
		pitr_target="${2:?a time with a time zone (2026-12-02 10:15:00+05:30), or latest}"
		shift 2
		;;
	--skip-safety)
		skip_safety=true
		shift
		;;
	-*)
		echo "usage: $0 <dump file> | --from-bucket <name> | --list-bucket | --pitr <time|latest> [--skip-safety] | --list-backups" >&2
		exit 64
		;;
	*)
		dump="$1"
		shift
		;;
	esac
done

base=""
if [[ "$mode" == "pitr" ]]; then
	[[ -z "$dump" ]] || { echo "--pitr and a dump file are different restores: pick one" >&2; exit 64; }
	if [[ "$pitr_target" != "latest" ]]; then
		[[ "$pitr_target" =~ ([+-][0-9]{2}(:?[0-9]{2})?|Z)$ ]] || {
			echo "the --pitr time needs a time zone, for example \"2026-12-02 10:15:00+05:30\" (IST) or \"2026-12-02 04:45:00Z\"" >&2
			exit 64
		}
		date -d "$pitr_target" +%s >/dev/null || { echo "cannot read the time: $pitr_target" >&2; exit 64; }
	fi
	best="$(pick_base "$pitr_target")"
	[[ "$pitr_target" == "latest" ]] || pitr_target="$(numeric_offset_time "$pitr_target")"
	[[ -n "$best" ]] || { echo "no base backup finished before $pitr_target: see --list-backups" >&2; exit 66; }
	base="$best"
	echo "point in time: $pitr_target, from base backup $base"
else
	[[ -s "$dump" ]] || { echo "no such dump: $dump (usage: $0 <dump file> | --pitr <time>)" >&2; exit 66; }
	"${compose[@]}" exec -T postgres pg_restore --list >/dev/null <"$dump"
fi

if [[ "$mode" == "pitr" ]]; then
	echo "This replaces the live database with its state at ${pitr_target}."
else
	echo "This replaces the live database with $(basename "$dump")."
fi
read -r -p "Type RESTORE to continue: " answer
[[ "$answer" == "RESTORE" ]] || { echo "aborted"; exit 1; }

# A safety copy of what is about to be replaced. `--safety` deletes no other local dump: the
# usual "keep the three newest" pruning could otherwise delete the very dump being restored.
if $skip_safety && [[ "$mode" == "pitr" ]]; then
	echo "WARNING: --skip-safety: no safety dump, and the privacy log is not carried over" >&2
else
	"$here/backup.sh" --safety
fi

# From here on the writers are stopped: whatever happens, start them again on the way out (on
# a failed restore they come back on whatever database there is, and say so in their logs).
stopped=false
restart() {
	local status=$?
	if $stopped; then
		"${compose[@]}" up -d "${writers[@]}" || true
	fi
	if [[ $status -ne 0 ]]; then
		echo "restore FAILED (exit $status). The safety dump taken just now is the newest file in $here/local/." >&2
		if [[ "$mode" == "pitr" ]]; then
			echo "A point-in-time restore moves the old data directory aside (xp-restore message above) instead of deleting it." >&2
		fi
	fi
}
trap restart EXIT

if [[ "$mode" == "dump" ]]; then
	# Check the dump once more right before the database is dropped: it must still be there and
	# readable.
	[[ -s "$dump" ]] || { echo "the dump disappeared: $dump" >&2; exit 66; }
	"${compose[@]}" exec -T postgres pg_restore --list >/dev/null <"$dump"
fi

# Plan 8 H5: the privacy ledger (erasures and note redactions: ids only, no personal data) of
# the live database. A restore older than an erasure brings the person's old details back; the
# ledger is replayed after the restore (app.privacy_reapply), so they are erased again.
ledger="$here/local/privacy-ledger-$(date -u +%Y%m%dT%H%M%SZ).copy"
mkdir -p "$here/local"
has_ledger() {
	"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -tAc \
		"select to_regclass('app.privacy_requests') is not null" </dev/null | grep -q t
}
if ! $skip_safety && has_ledger; then
	"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 \
		-c '\copy app.privacy_requests to pstdout' </dev/null >"$ledger"
else
	: >"$ledger"
fi

stopped=true
# The workers finish nothing mid-restore: a stop releases their leases (the jobs are queued
# again in the restored database only if the restore has them).
"${compose[@]}" stop "${writers[@]}"

if [[ "$mode" == "dump" ]]; then
	# `with (force)` ends any session still connected (a psql left open, a reconnecting client)
	# instead of failing with "database is being accessed by other users".
	"${compose[@]}" exec -T postgres psql -U postgres -d postgres -v ON_ERROR_STOP=1 <<'SQL'
drop database xperienz with (force);
create database xperienz owner xp_migrator;
SQL
	# --no-owner: every object ends up owned by xp_migrator (the connecting role), as migrations
	# create them; grants and row-level security policies are part of the dump.
	"${compose[@]}" exec -T postgres pg_restore -U postgres -d xperienz --exit-on-error \
		--no-owner --role=xp_migrator <"$dump"
else
	# Point in time. A failure from here on leaves the old data directory aside and Postgres
	# stopped: do not start the writers against nothing.
	stopped=false
	"${compose[@]}" stop postgres
	"${compose[@]}" run --rm --no-deps -T --user root --entrypoint bash postgres -c "$walg_restore_script" restore "$base" "$pitr_target" </dev/null
	"${compose[@]}" up -d postgres
	echo "replaying WAL (this can take a while)..."
	waited=0
	until [[ "$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -tAc 'select pg_is_in_recovery()' 2>/dev/null </dev/null | tr -d '[:space:]')" == "f" ]]; do
		sleep 5
		waited=$((waited + 5))
		if ((waited > ${RESTORE_WAIT_SECS:-3600})); then
			echo "recovery did not finish within ${RESTORE_WAIT_SECS:-3600}s: docker compose logs postgres" >&2
			exit 1
		fi
	done
	# The one-off recovery settings must not stay behind.
	"${compose[@]}" exec -T postgres psql -U postgres -d postgres -qc \
		"alter system reset recovery_target_time; alter system reset recovery_target_action; alter system reset restore_command" </dev/null >/dev/null || true
	stopped=true
fi

# Plan 8 H5: put the ledger back (rows the restore already has are kept) and re-apply every
# erasure and redaction, before anything can read the restored data.
if has_ledger; then
	if [[ -s "$ledger" ]]; then
		"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 \
			-c 'create temp table ledger (like app.privacy_requests)' \
			-c '\copy ledger from pstdin' \
			-c 'insert into app.privacy_requests select * from ledger on conflict (id) do nothing' <"$ledger"
	fi
	reapplied="$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -tAc \
		'select app.privacy_reapply()' </dev/null)"
	echo "re-applied ${reapplied//[[:space:]]/} recorded erasures and note redactions"
else
	echo "WARNING: this restore predates the privacy ledger (migration 0030). Once the API has migrated it," >&2
	echo "load $ledger into app.privacy_requests and run 'select app.privacy_reapply()' (see docs/operations/personal-data.md)." >&2
fi
stopped=false
"${compose[@]}" up -d "${writers[@]}"
if [[ "$mode" == "pitr" ]]; then
	echo "restored the state at ${pitr_target}; api, web and the workers restarted"
	echo "A new base backup is advisable now: deploy/backup/basebackup.sh"
else
	echo "restored $(basename "$dump"); api, web and the workers restarted"
fi
echo "Media objects are not part of the database backup: see README.md, \"Restore and media\"."
