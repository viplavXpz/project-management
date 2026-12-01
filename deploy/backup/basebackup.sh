#!/usr/bin/env bash
# The nightly WAL-G base backup (Plan 8 H8, D20). Together with the WAL that Postgres archives
# continuously (archive_command, deploy/postgres/conf.d/archive.conf) it allows a restore to any
# moment of the last 30 days (restore.sh --pitr). Run at 02:15 IST from cron (README.md).
#
#   deploy/backup/basebackup.sh            # backup-push, keep the last 30 full backups, report
#   deploy/backup/basebackup.sh --list     # the backups WAL-G holds
#
# Reports its outcome to app.ops_backup_runs (kind `base`); the watchdog alerts when there is no
# good base backup for 26 hours or WAL archiving fails. BACKUP_ALERT_URL (optional) is pinged too.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="$deploy/.env"
compose=(docker compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
# shellcheck source=../lib/backup-common.sh
. "$deploy/lib/backup-common.sh"

retain="${BASEBACKUP_RETAIN:-30}"
walg() { "${compose[@]}" exec -T -u postgres postgres xp-walg "$@" </dev/null; }

case "${1:-}" in
"") ;;
--list)
	walg backup-list --detail
	exit 0
	;;
*)
	echo "usage: $0 [--list]" >&2
	exit 64
	;;
esac

alert_url="$(setting BACKUP_ALERT_URL)"
alert() {
	[[ -n "$alert_url" ]] || return 0
	curl -fsS -m 10 --retry 3 -o /dev/null "$alert_url$1" || echo "could not reach BACKUP_ALERT_URL" >&2
}
on_exit() {
	local status=$?
	if [[ $status -ne 0 ]]; then
		echo "[$(date -u +%FT%TZ)] base backup FAILED (exit $status)" >&2
		record_backup base false "" "wal-g backup-push or delete failed (exit $status)"
		alert /fail
	fi
}
trap on_exit EXIT

started="$(date +%s)"
echo "[$(date -u +%FT%TZ)] base backup"
# PGDATA is set in the image; backup-push streams the cluster, compressed and encrypted, to the
# bucket. WAL already archived since the previous backup is what makes it point-in-time.
"${compose[@]}" exec -T -u postgres postgres sh -c 'exec xp-walg backup-push "$PGDATA"' </dev/null

# Keep the newest $retain full backups and the WAL they need; older ones and their WAL go.
walg delete retain FULL "$retain" --confirm

# The size of the newest backup, for the record (best effort: empty if the list cannot be read).
bytes="$(walg backup-list --detail --json 2>/dev/null | tr '{' '\n' | grep -o '"compressed_size":[0-9]*' | tail -n 1 | cut -d: -f2 || true)"
elapsed=$(($(date +%s) - started))

# WAL archiving must be healthy too: a base backup without the WAL after it cannot be restored
# to a later moment.
"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -qtA -c \
	"select 'archiver: archived ' || archived_count || ', failed ' || failed_count || ', last archived ' || coalesce(last_archived_time::text, 'never') from pg_stat_archiver" </dev/null

record_backup base true "$bytes" "wal-g base backup in ${elapsed}s"
echo "[$(date -u +%FT%TZ)] base backup done in ${elapsed}s"
alert ""
