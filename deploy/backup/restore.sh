#!/usr/bin/env bash
# Restore the database from a pg_dump custom-format file (see README.md, "Restore").
#
#   deploy/backup/restore.sh deploy/backup/local/xperienz-20261201T021500Z.dump
#   deploy/backup/restore.sh --from-bucket xperienz-20261201T021500Z.dump
#   deploy/backup/restore.sh --list-bucket
#
# Stops api and web (nothing may write during the restore), replaces the whole `xperienz`
# database with the dump's contents, then starts them again. The roles (xp_app, xp_migrator)
# are not part of the dump: they exist from the first initialisation of the data directory.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="$deploy/.env"
compose=(docker compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
rclone_image="rclone/rclone:1.71"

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

# From here on api and web are stopped: whatever happens, start them again on the way out (on
# a failed restore they come back on whatever database there is, and say so in their logs).
stopped=false
restart() {
	local status=$?
	if $stopped; then
		"${compose[@]}" up -d api web || true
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

stopped=true
"${compose[@]}" stop web api
"${compose[@]}" exec -T postgres psql -U postgres -d postgres -v ON_ERROR_STOP=1 <<'SQL'
select pg_terminate_backend(pid) from pg_stat_activity where datname = 'xperienz' and pid <> pg_backend_pid();
drop database xperienz;
create database xperienz owner xp_migrator;
SQL
# --no-owner: every object ends up owned by xp_migrator (the connecting role), as migrations
# create them; grants and row-level security policies are part of the dump.
"${compose[@]}" exec -T postgres pg_restore -U postgres -d xperienz --exit-on-error \
	--no-owner --role=xp_migrator <"$dump"
stopped=false
"${compose[@]}" up -d api web
echo "restored $(basename "$dump"); api and web restarted"
