#!/usr/bin/env bash
# The nightly WAL-G base backup (Plan 8 H8, D20). Together with the WAL that Postgres archives
# continuously (archive_command, deploy/postgres/conf.d/archive.conf) it allows a restore to any
# moment of the last 30 days (restore.sh --pitr). Run at 02:15 IST from cron (README.md).
#
#   deploy/backup/basebackup.sh            # backup-push, report
#   deploy/backup/basebackup.sh --list     # the backups WAL-G holds
#
# Reports its outcome to app.ops_backup_runs (kind `base`); the watchdog alerts when there is no
# good base backup for 26 hours or WAL archiving fails. BASEBACKUP_ALERT_URL (optional, its own check; not the dump's BACKUP_ALERT_URL) is pinged too.
# Nothing here deletes from the bucket (fix round S-2): the server's key has no delete
# permission, so a stolen server cannot destroy the backups. Old base backups and WAL are pruned
# by the bucket's lifecycle rule (hidden 35 days after upload, removed 30 days after hiding;
# scripts/b2-bucket.ps1 -Kind backup), which keeps every moment of roughly the last 34 days
# restorable.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="$deploy/.env"
# XP_DOCKER (default docker): the self-test (deploy/tests/release-selftest.sh) uses a fake.
compose=("${XP_DOCKER:-docker}" compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
# shellcheck source=../lib/backup-common.sh
. "$deploy/lib/backup-common.sh"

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

# OPS-15: its own check URL. One shared URL for the dump and the base backup would let a good job
# hide the other one failing (each ping resets the same dead-man timer).
alert_url="$(setting BASEBACKUP_ALERT_URL)"
alert() {
	[[ -n "$alert_url" ]] || return 0
	curl -fsS -m 10 --retry 3 -o /dev/null "$alert_url$1" || echo "could not reach BASEBACKUP_ALERT_URL" >&2
}
on_exit() {
	local status=$?
	if [[ $status -ne 0 ]]; then
		echo "[$(date -u +%FT%TZ)] base backup FAILED (exit $status)" >&2
		record_backup base false "" "wal-g backup-push failed (exit $status)"
		alert /fail
	fi
}
trap on_exit EXIT

started="$(date +%s)"
echo "[$(date -u +%FT%TZ)] base backup"
# PGDATA is set in the image; backup-push streams the cluster, compressed and encrypted, to the
# bucket. WAL already archived since the previous backup is what makes it point-in-time.
"${compose[@]}" exec -T -u postgres postgres sh -c 'exec xp-walg backup-push "$PGDATA"' </dev/null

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
