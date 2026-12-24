#!/usr/bin/env bash
# Restore the database (see README.md, "Restore"). Two ways:
#
#   Point in time, from the WAL-G archive (the primary backup; Plan 8 H8):
#     deploy/backup/restore.sh --pitr "2026-12-02 10:15:00+05:30"   # the state at that moment
#     deploy/backup/restore.sh --pitr latest                        # everything archived
#     deploy/backup/restore.sh --list-backups
#   The time MUST carry a time of day and a time zone (+05:30 for IST, Z for UTC). The live
#   database's last WAL is archived first (pg_switch_wal, then the archiver is waited for); a time
#   after the newest archived moment is refused. The newest base backup that finished before it
#   is fetched, the archived WAL is replayed up to the moment, and the database is promoted. The
#   old data directory is kept next to the new one (printed): delete it once verified.
#
#   From a pg_dump file (the independent copy):
#     deploy/backup/restore.sh deploy/backup/local/xperienz-20261201T021500Z.dump
#     deploy/backup/restore.sh --from-bucket xperienz-20261201T021500Z.dump
#     deploy/backup/restore.sh --list-bucket
#
# Both ask for the word RESTORE, stop api, web and the media workers (nothing may write during
# the restore), THEN take a safety dump of what is about to be replaced and copy the privacy log,
# replace the database, carry the
# privacy log across and re-apply every recorded erasure and note redaction (a restore brings old
# personal data back; app.privacy_reapply puts the erasures back), end the shares
# that waited for their 5 minutes (listed: share them again), then start the writers again
# on the release recorded in deploy/.env (XP_IMAGE_TAG, written by release.sh; never :latest).
# The restored database may hold migrations newer than that release (a dump or a moment from
# before a rollback): XP_MIGRATE_DB_AHEAD=1 is written to deploy/.env and used for the start, so
# that release's `migrate` accepts it and still applies any migration the database lacks (round 2,
# 6.4; a release from before 24 Dec 2026 does not know the switch: the message on failure says
# what to type).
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
# XP_DOCKER (default docker): the self-test (deploy/tests/release-selftest.sh) uses a fake.
dk="${XP_DOCKER:-docker}"
compose=("$dk" compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
# The same files as release.sh (lib/release-common.sh), so the workers keep their disk priority.
if [[ "$(grep -E '^XP_IO_WEIGHT=' "$env_file" 2>/dev/null | tail -n 1 | cut -d= -f2- | tr -d ' "')" == 1 ]]; then
	compose=("$dk" compose -f "$deploy/docker-compose.yml" -f "$deploy/docker-compose.ioweight.yml" --env-file "$env_file")
fi
rclone_image="rclone/rclone:1.71@sha256:3103526c506266a9ecdf064efe99bf3677d92ef6407af124d8c56b4f49cbaa51" # rclone/rclone:1.71
# Everything that writes to the database: stopped before the restore, started after it.
writers=(web api worker-video worker-general)
# shellcheck source=../lib/backup-common.sh
. "$deploy/lib/backup-common.sh"
# shellcheck source=../lib/shares.sh
. "$deploy/lib/shares.sh"

# The bucket's key travels in the environment, never on a command line (fix round S-8): `-e NAME`
# copies the value from this subshell's environment.
rclone() {
	(
		export RCLONE_CONFIG_DEST_TYPE=s3 RCLONE_CONFIG_DEST_PROVIDER=Other
		RCLONE_CONFIG_DEST_ENDPOINT="$(setting BACKUP_S3_ENDPOINT)"
		RCLONE_CONFIG_DEST_ACCESS_KEY_ID="$(setting BACKUP_S3_ACCESS_KEY_ID)"
		RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY="$(setting BACKUP_S3_SECRET_ACCESS_KEY)"
		export RCLONE_CONFIG_DEST_ENDPOINT RCLONE_CONFIG_DEST_ACCESS_KEY_ID RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY
		"$dk" run --rm \
			-e RCLONE_CONFIG_DEST_TYPE -e RCLONE_CONFIG_DEST_PROVIDER -e RCLONE_CONFIG_DEST_ENDPOINT \
			-e RCLONE_CONFIG_DEST_ACCESS_KEY_ID -e RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY \
			-v "$here/local:/data" \
			"$rclone_image" "$@"
	)
}
remote="dest:$(setting BACKUP_S3_BUCKET)/$(setting BACKUP_S3_PREFIX xperienz)"
walg() { "${compose[@]}" exec -T -u postgres postgres xp-walg "$@" </dev/null; }

# Reset every one-off recovery setting, one statement each, and check that none is left in
# postgresql.auto.conf. Exits non-zero (with a message) on any failure.
reset_recovery_settings() {
	local s left
	for s in recovery_target_time recovery_target_action restore_command; do
		if ! "${compose[@]}" exec -T postgres psql -U postgres -d postgres -v ON_ERROR_STOP=1 -qc \
			"alter system reset $s" </dev/null >/dev/null; then
			echo "restore: could not reset $s: the recovery settings would stay behind and corrupt the NEXT restore. Fix it by hand (alter system reset $s) before taking a base backup." >&2
			exit 1
		fi
	done
	"${compose[@]}" exec -T postgres psql -U postgres -d postgres -v ON_ERROR_STOP=1 -qc 'select pg_reload_conf()' </dev/null >/dev/null ||
		{ echo "restore: pg_reload_conf failed" >&2; exit 1; }
	left="$("${compose[@]}" exec -T postgres psql -U postgres -d postgres -v ON_ERROR_STOP=1 -tAc \
		"select count(*) from pg_file_settings where sourcefile like '%postgresql.auto.conf' and (name like 'recovery\_%' or name = 'restore_command')" </dev/null | tr -d '[:space:]')" || left=error
	if [[ "$left" != 0 ]]; then
		echo "restore: recovery settings are still in postgresql.auto.conf (found: $left). Remove them before the next base backup." >&2
		exit 1
	fi
}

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
		valid_pitr_time "$pitr_target" || {
			echo "the --pitr time needs a day, a time and a time zone, for example \"2026-12-02 10:15:00+05:30\" (IST) or \"2026-12-02 04:45:00Z\"" >&2
			exit 64
		}
	fi
fi
# Fix round C-1: the writers come back on the release this server runs.
use_release_tags
# Round 2, 6.4: on a database that may be ahead of it (above). The shell's value wins over the
# file's for this run; the file keeps it for a later `xp up -d`, until the next release.
export XP_MIGRATE_DB_AHEAD=1
# OPS-5: the notifier replays the outbox: a rewound database would make it resend notices that
# were already delivered, so it is stopped and restarted with the writers.
if "${compose[@]}" config --services 2>/dev/null | grep -qx notifier; then writers+=(notifier); fi

if [[ "$mode" == "pitr" ]]; then
	best="$(pick_base "$pitr_target")"
	[[ "$pitr_target" == "latest" ]] || pitr_target="$(numeric_offset_time "$pitr_target")"
	[[ -n "$best" ]] || { echo "no base backup finished before $pitr_target: see --list-backups" >&2; exit 66; }
	# OPS-12: a time in the future can never be restored: say so now, before anything is stopped.
	if [[ "$pitr_target" != "latest" ]] && (($(date -d "$pitr_target" +%s) > $(date +%s))); then
		echo "refused: $pitr_target is in the future; nothing was stopped. Use a past time, or --pitr latest." >&2
		exit 65
	fi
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

# From here on the writers are stopped: whatever happens, start them again on the way out (on
# a failed restore they come back on whatever database there is, and say so in their logs).
stopped=false
restart() {
	local status=$?
	if $stopped; then
		"${compose[@]}" up -d "${writers[@]}" || true
	fi
	if [[ $status -ne 0 ]]; then
		echo "restore FAILED (exit $status). The safety dump taken just now (if any) is the newest file in $here/local/." >&2
		echo "If the writers did not start because migrate says a migration \"was previously applied but is missing\", the" >&2
		echo "release in deploy/.env predates the switch for a database that is ahead: xp up -d --no-deps ${writers[*]}" >&2
		if [[ "$mode" == "pitr" ]]; then
			echo "A point-in-time restore moves the old data directory aside (xp-restore message above) instead of deleting it." >&2
		fi
	fi
}
trap restart EXIT

# Fix round C-9: stop the writers FIRST, so the safety dump and the privacy-log copy hold every
# last change. The workers finish nothing mid-restore: a stop releases their leases (the jobs
# are queued again in the restored database only if the restore has them).
stopped=true
"${compose[@]}" stop "${writers[@]}"

# A safety copy of what is about to be replaced. `--safety` deletes no other local dump: the
# usual "keep the three newest" pruning could otherwise delete the very dump being restored.
if $skip_safety && [[ "$mode" == "pitr" ]]; then
	echo "WARNING: --skip-safety: no safety dump, and the privacy log is not carried over" >&2
else
	"$here/backup.sh" --safety
fi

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

wait_step="${RESTORE_WAIT_STEP:-5}"
if [[ "$mode" == "pitr" ]]; then
	# Fix round C-4: what the live database wrote last is still in its current WAL segment, not
	# in the archive. With the writers stopped, close that segment and wait until the archiver
	# has shipped it; the moment of the switch is then the newest moment that can be restored.
	newest_epoch=""
	if ! $skip_safety; then
		sw="$("${compose[@]}" exec -T postgres psql -U postgres -d postgres -v ON_ERROR_STOP=1 -tAc \
			"select extract(epoch from now())::bigint || '|' || pg_walfile_name(pg_switch_wal())" </dev/null | tr -d '[:space:]')"
		newest_epoch="${sw%%|*}"
		segment="${sw#*|}"
		[[ "$newest_epoch" =~ ^[0-9]+$ && "$segment" =~ ^[0-9A-F]{24}$ ]] || { echo "could not switch the WAL segment (got '$sw')" >&2; exit 1; }
		echo "archiving the live database's last WAL ($segment)..."
		waited=0
		while :; do
			last="$("${compose[@]}" exec -T postgres psql -U postgres -d postgres -tAc \
				"select coalesce(last_archived_wal, '') from pg_stat_archiver" </dev/null | tr -d '[:space:]')"
			if [[ "${last:0:24}" =~ ^[0-9A-F]{24}$ && ! "${last:0:24}" < "$segment" ]]; then break; fi
			if ((waited >= ${RESTORE_ARCHIVE_WAIT_SECS:-300})); then
				echo "WAL $segment was not archived within ${RESTORE_ARCHIVE_WAIT_SECS:-300}s (last archived: ${last:-none})." >&2
				echo "Restoring now would lose the newest changes. Fix archiving first (README.md, \"Watching the archive\")." >&2
				exit 1
			fi
			sleep "$wait_step"
			waited=$((waited + wait_step))
		done
	else
		# No live database to ask: the newest WAL object in the bucket is the best bound (its upload
		# time is at or after the last change it holds).
		newest_epoch="$(newest_wal_epoch || true)"
		[[ -n "$newest_epoch" ]] || echo "WARNING: could not read the newest archived WAL time; a target after it fails during recovery" >&2
	fi
	if [[ "$pitr_target" != "latest" && -n "$newest_epoch" ]]; then
		if (($(date -d "$pitr_target" +%s) > newest_epoch)); then
			echo "refused: $pitr_target is after the newest archived moment ($(date -u -d "@$newest_epoch" +%FT%TZ)); nothing later can be restored." >&2
			echo "Use --pitr latest for everything archived." >&2
			exit 65
		fi
	fi
fi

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
	recover_start="$(date -u +%FT%TZ)"
	waited=0
	until [[ "$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -tAc 'select pg_is_in_recovery()' 2>/dev/null </dev/null | tr -d '[:space:]')" == "f" ]]; do
		# A target the archive cannot reach stops the server ("recovery ended before configured
		# recovery target was reached"): say so at once instead of waiting out the hour.
		if "${compose[@]}" logs --no-log-prefix --since "$recover_start" postgres 2>/dev/null </dev/null |
			grep -q "recovery ended before configured recovery target was reached"; then
			echo "recovery stopped: the archive ends before $pitr_target. Pick an earlier time, or --pitr latest." >&2
			exit 1
		fi
		sleep "$wait_step"
		waited=$((waited + wait_step))
		if ((waited > ${RESTORE_WAIT_SECS:-3600})); then
			echo "recovery did not finish within ${RESTORE_WAIT_SECS:-3600}s: docker compose logs postgres" >&2
			exit 1
		fi
	done
	# The one-off recovery settings must not stay behind (OPS-2): a base backup taken later would
	# carry them, and a later restore would stop at the OLD target and miss newer rows. Every
	# setting is reset in its OWN statement (ALTER SYSTEM cannot run in a transaction block, which
	# is what a multi-statement -c is), and a failure stops the restore loudly: it is never ignored.
	reset_recovery_settings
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
# Before a writer starts: a share that waited at the restored moment must not reach the client now.
end_waiting_shares || { echo "restore: the shares that wait could not be ended (app.pending_shares)" >&2; exit 1; }
if grep -q '^XP_MIGRATE_DB_AHEAD=' "$env_file"; then
	sed -i 's/^XP_MIGRATE_DB_AHEAD=.*/XP_MIGRATE_DB_AHEAD=1/' "$env_file"
else
	printf '\n# Written by release.sh, rollback.sh and restore.sh: 1 when the database may be ahead of XP_IMAGE_TAG.\nXP_MIGRATE_DB_AHEAD=1\n' >>"$env_file"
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
