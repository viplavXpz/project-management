#!/usr/bin/env bash
# The independent logical copy of the database: a nightly pg_dump (custom format) inside the
# running postgres container, uploaded to an S3-compatible bucket (Backblaze B2); uploads older
# than the retention are deleted. Plan 8 H8 (D20): it stays next to the continuous WAL-G archive,
# which is the primary backup (basebackup.sh, point-in-time restore).
#
#   deploy/backup/backup.sh                 # dump + upload + prune
#   deploy/backup/backup.sh --local-only    # dump to deploy/backup/local/ only (e.g. before an update)
#   deploy/backup/backup.sh --safety        # a local dump that deletes no other dump (restore.sh)
#
# Settings come from deploy/.env (BACKUP_S3_ENDPOINT, BACKUP_S3_BUCKET, BACKUP_S3_ACCESS_KEY_ID,
# BACKUP_S3_SECRET_ACCESS_KEY, optional BACKUP_S3_PREFIX and BACKUP_RETENTION_DAYS). The upload
# runs in a throwaway rclone container; the host needs only Docker, bash and curl.
# Optional BACKUP_ALERT_URL (a dead-man's-switch check such as healthchecks.io): pinged after a
# good backup and at `<url>/fail` after a failed one, so a backup that fails or stops running
# altogether gets noticed. Cron: see README.md ("Schedule it").
# Each run reports its outcome to app.ops_backup_runs (record_backup in lib/backup-common.sh).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="$deploy/.env"
compose=(docker compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
rclone_image="rclone/rclone:1.71@sha256:3103526c506266a9ecdf064efe99bf3677d92ef6407af124d8c56b4f49cbaa51" # rclone/rclone:1.71

local_only=false
prune=true
safety=false
case "${1:-}" in
"") ;;
--local-only) local_only=true ;;
--safety)
	local_only=true
	prune=false
	safety=true
	;;
*)
	echo "usage: $0 [--local-only | --safety]" >&2
	exit 64
	;;
esac

# shellcheck source=../lib/backup-common.sh
. "$deploy/lib/backup-common.sh"

alert_url="$(setting BACKUP_ALERT_URL)"
# Tell the monitor how the run ended; an unreachable monitor never fails the backup itself.
alert() {
	[[ -n "$alert_url" ]] || return 0
	curl -fsS -m 10 --retry 3 -o /dev/null "$alert_url$1" || echo "could not reach BACKUP_ALERT_URL" >&2
}
dump_bytes=""
on_exit() {
	local status=$?
	# Exit 2 (bucket not configured, the local dump was kept) is a failure worth an alert too.
	if [[ $status -ne 0 ]]; then
		echo "[$(date -u +%FT%TZ)] backup FAILED (exit $status)" >&2
		$local_only || alert /fail
		# Plan 8 H8: tell the watchdog (a --safety dump before a restore is not a nightly backup).
		$safety || record_backup dump false "$dump_bytes" "pg_dump failed or was not uploaded (exit $status)"
	fi
}
trap on_exit EXIT

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
out_dir="$here/local"
mkdir -p "$out_dir"
chmod 700 "$out_dir"
file="xperienz-$stamp.dump"

echo "[$(date -u +%FT%TZ)] dumping to $out_dir/$file"
# Custom format: compressed, restorable selectively with pg_restore. Runs as the postgres
# superuser over the container's local socket; no password leaves the container.
# A failed dump leaves no half-written .part file behind.
if ! "${compose[@]}" exec -T postgres pg_dump -U postgres -d xperienz -Fc </dev/null >"$out_dir/$file.part"; then
	rm -f "$out_dir/$file.part"
	exit 1
fi
mv "$out_dir/$file.part" "$out_dir/$file"
# A dump that pg_restore cannot list is no backup.
"${compose[@]}" exec -T postgres pg_restore --list >/dev/null <"$out_dir/$file"
echo "dump ok ($(du -h "$out_dir/$file" | cut -f1))"
dump_bytes="$(wc -c <"$out_dir/$file" | tr -d ' ')"

# Keep the three newest local dumps only; a safety dump deletes nothing (the dump about to be
# restored may well be an older one).
if $prune; then
	ls -1t "$out_dir"/xperienz-*.dump 2>/dev/null | tail -n +4 | xargs -r rm -f
fi

if $local_only; then
	$safety || record_backup dump true "$dump_bytes" "local dump $file"
	exit 0
fi

endpoint="$(setting BACKUP_S3_ENDPOINT)"
bucket="$(setting BACKUP_S3_BUCKET)"
key_id="$(setting BACKUP_S3_ACCESS_KEY_ID)"
secret="$(setting BACKUP_S3_SECRET_ACCESS_KEY)"
prefix="$(setting BACKUP_S3_PREFIX xperienz)"
retention="$(setting BACKUP_RETENTION_DAYS 30)"
for v in endpoint bucket key_id secret; do
	if [[ -z "${!v}" ]]; then
		echo "backup target not configured (BACKUP_S3_* in deploy/.env): kept the local dump only" >&2
		exit 2
	fi
done

rclone() {
	docker run --rm \
		-e RCLONE_CONFIG_DEST_TYPE=s3 \
		-e RCLONE_CONFIG_DEST_PROVIDER=Other \
		-e RCLONE_CONFIG_DEST_ENDPOINT="$endpoint" \
		-e RCLONE_CONFIG_DEST_ACCESS_KEY_ID="$key_id" \
		-e RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY="$secret" \
		-e RCLONE_CONFIG_DEST_NO_CHECK_BUCKET=true \
		-v "$out_dir:/data:ro" \
		"$rclone_image" "$@"
}

echo "uploading to $bucket/$prefix/"
rclone copyto "/data/$file" "dest:$bucket/$prefix/$file" --s3-upload-cutoff 64M
echo "pruning uploads older than ${retention} days"
rclone delete "dest:$bucket/$prefix/" --min-age "${retention}d" --include 'xperienz-*.dump'
echo "[$(date -u +%FT%TZ)] backup done: $prefix/$file"
record_backup dump true "$dump_bytes" "uploaded $prefix/$file"
alert ""
