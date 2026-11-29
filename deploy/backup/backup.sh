#!/usr/bin/env bash
# Nightly database backup: pg_dump (custom format) inside the running postgres container, then
# upload to an S3-compatible bucket (Backblaze B2) and delete uploads older than the retention.
#
#   deploy/backup/backup.sh                 # dump + upload + prune
#   deploy/backup/backup.sh --local-only    # dump to deploy/backup/local/ only (e.g. before an update)
#
# Settings come from deploy/.env (BACKUP_S3_ENDPOINT, BACKUP_S3_BUCKET, BACKUP_S3_ACCESS_KEY_ID,
# BACKUP_S3_SECRET_ACCESS_KEY, optional BACKUP_S3_PREFIX and BACKUP_RETENTION_DAYS). The upload
# runs in a throwaway rclone container; the host needs only Docker and bash.
# Cron (host):  15 2 * * *  /opt/xperienz/deploy/backup/backup.sh >> /var/log/xperienz-backup.log 2>&1
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="$deploy/.env"
compose=(docker compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
rclone_image="rclone/rclone:1.71"

local_only=false
[[ "${1:-}" == "--local-only" ]] && local_only=true

# Read only the BACKUP_* settings from deploy/.env (never source the whole file).
setting() {
	local v
	v="$(grep -E "^$1=" "$env_file" | tail -n 1 | cut -d= -f2- | sed -e 's/^ *//' -e 's/ *$//' -e 's/^"\(.*\)"$/\1/')" || true
	printf '%s' "${v:-${2:-}}"
}

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
out_dir="$here/local"
mkdir -p "$out_dir"
chmod 700 "$out_dir"
file="xperienz-$stamp.dump"

echo "[$(date -u +%FT%TZ)] dumping to $out_dir/$file"
# Custom format: compressed, restorable selectively with pg_restore. Runs as the postgres
# superuser over the container's local socket; no password leaves the container.
"${compose[@]}" exec -T postgres pg_dump -U postgres -d xperienz -Fc >"$out_dir/$file.part"
mv "$out_dir/$file.part" "$out_dir/$file"
# A dump that pg_restore cannot list is no backup.
"${compose[@]}" exec -T postgres pg_restore --list >/dev/null <"$out_dir/$file"
echo "dump ok ($(du -h "$out_dir/$file" | cut -f1))"

# Keep the three newest local dumps only.
ls -1t "$out_dir"/xperienz-*.dump 2>/dev/null | tail -n +4 | xargs -r rm -f

if $local_only; then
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
