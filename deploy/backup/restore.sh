#!/usr/bin/env bash
# Restore the database from a pg_dump custom-format file (see README.md, "Restore").
#
#   deploy/backup/restore.sh deploy/backup/local/xperienz-20261201T021500Z.dump
#   deploy/backup/restore.sh --from-bucket xperienz-20261201T021500Z.dump
#   deploy/backup/restore.sh --list-bucket
#
# Stops api, web and the media workers (nothing may write during the restore), replaces the
# whole `xperienz` database with the dump's contents, then starts them again. The roles
# (xp_app, xp_migrator, xp_worker) are not part of the dump: they exist from the first
# initialisation of the data directory (or deploy/roles/add-worker-role.sql).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="$deploy/.env"
compose=(docker compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
rclone_image="rclone/rclone:1.71"
# Everything that writes to the database: stopped before the restore, started after it.
writers=(web api worker-video worker-general)

setting() {
	local v
	v="$(grep -E "^$1=" "$env_file" | tail -n 1 | cut -d= -f2- | sed -e 's/^ *//' -e 's/ *$//' -e 's/^"\(.*\)"$/\1/')" || true
	printf '%s' "${v:-${2:-}}"
}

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

case "${1:-}" in
--list-bucket)
	rclone lsl "$remote/"
	exit 0
	;;
--from-bucket)
	name="${2:?name of the dump in the bucket}"
	mkdir -p "$here/local"
	rclone copyto "$remote/$name" "/data/$name"
	dump="$here/local/$name"
	;;
"" | -*)
	echo "usage: $0 <dump file> | --from-bucket <name> | --list-bucket" >&2
	exit 64
	;;
*)
	dump="$1"
	;;
esac
[[ -s "$dump" ]] || { echo "no such dump: $dump" >&2; exit 66; }

"${compose[@]}" exec -T postgres pg_restore --list >/dev/null <"$dump"
echo "This replaces the live database with $(basename "$dump")."
read -r -p "Type RESTORE to continue: " answer
[[ "$answer" == "RESTORE" ]] || { echo "aborted"; exit 1; }

# A safety copy of what is about to be replaced. `--safety` deletes no other local dump: the
# usual "keep the three newest" pruning could otherwise delete the very dump being restored.
"$here/backup.sh" --safety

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
	fi
}
trap restart EXIT

# Check the dump once more right before the database is dropped: it must still be there and
# readable.
[[ -s "$dump" ]] || { echo "the dump disappeared: $dump" >&2; exit 66; }
"${compose[@]}" exec -T postgres pg_restore --list >/dev/null <"$dump"

# Plan 8 H5: the privacy ledger (erasures and note redactions: ids only, no personal data) of
# the live database. A dump older than an erasure brings the person's old details back; the
# ledger is replayed after the restore (app.privacy_reapply), so they are erased again.
ledger="$here/local/privacy-ledger-$(date -u +%Y%m%dT%H%M%SZ).copy"
mkdir -p "$here/local"
has_ledger() {
	"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -tAc \
		"select to_regclass('app.privacy_requests') is not null" | grep -q t
}
if has_ledger; then
	"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 \
		-c '\copy app.privacy_requests to pstdout' >"$ledger"
else
	: >"$ledger"
fi

stopped=true
# The workers finish nothing mid-restore: a stop releases their leases (the jobs are queued
# again in the restored database only if the dump has them).
"${compose[@]}" stop "${writers[@]}"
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
# Plan 8 H5: put the ledger back (rows the dump already has are kept) and re-apply every
# erasure and redaction, before anything can read the restored data.
if has_ledger; then
	"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 \
		-c 'create temp table ledger (like app.privacy_requests)' \
		-c '\copy ledger from pstdin' \
		-c 'insert into app.privacy_requests select * from ledger on conflict (id) do nothing' <"$ledger"
	reapplied="$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -tAc \
		'select app.privacy_reapply()')"
	echo "re-applied ${reapplied//[[:space:]]/} recorded erasures and note redactions"
else
	echo "WARNING: this dump predates the privacy ledger (migration 0030). Once the API has migrated it," >&2
	echo "load $ledger into app.privacy_requests and run 'select app.privacy_reapply()' (see docs/operations/personal-data.md)." >&2
fi
stopped=false
"${compose[@]}" up -d "${writers[@]}"
echo "restored $(basename "$dump"); api, web and the workers restarted"
echo "Media objects are not part of the dump: see README.md, \"Restore and media\"."

