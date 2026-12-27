#!/usr/bin/env bash
# The independent logical copy of the database: a nightly pg_dump (custom format) inside the
# running postgres container, uploaded to an S3-compatible bucket (Backblaze B2). Nothing here
# deletes from the bucket: the server's key has no delete permission, and the bucket's lifecycle
# rule hides uploads after 35 days and removes hidden versions 30 days later (fix round S-2;
# scripts/b2-bucket.ps1 -Kind backup). Plan 8 H8 (D20): it stays next to the continuous WAL-G
# archive, which is the primary backup (basebackup.sh, point-in-time restore).
#
#   deploy/backup/backup.sh                 # dump + upload
#   deploy/backup/backup.sh --local-only    # dump to deploy/backup/local/ only (e.g. before an update)
#                                           # (not reported as a backup: round 2, 6.3, below)
#   deploy/backup/backup.sh --safety        # a local dump that deletes no other dump (restore.sh)
#   deploy/backup/backup.sh --local-only --no-prune
#                                           # a local dump that deletes no other dump (release.sh, when
#                                           # it runs again after a release that stopped part way: the
#                                           # dump taken before any data moved must survive the re-runs)
#
# Settings come from deploy/.env (BACKUP_S3_ENDPOINT, BACKUP_S3_BUCKET, BACKUP_S3_ACCESS_KEY_ID,
# BACKUP_S3_SECRET_ACCESS_KEY, optional BACKUP_S3_PREFIX). The upload runs in a throwaway rclone
# container, the key passed by environment, never on its command line; the host needs only
# Docker, bash and curl. Local dumps: the three newest are kept in deploy/backup/local/.
# Optional BACKUP_ALERT_URL (a dead-man's-switch check such as healthchecks.io): pinged after a
# good backup and at `<url>/fail` after a failed one, so a backup that fails or stops running
# altogether gets noticed. Cron: see README.md ("Schedule it").
# Each nightly run reports its outcome to app.ops_backup_runs (record_backup in
# lib/backup-common.sh). A --local-only or --safety dump reports nothing (round 2, 6.3): it never
# leaves the server, so it is no off-site backup, and counting it as `dump` reset the watchdog's
# "no good backup in 26 hours" at every release while the bucket upload was broken.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="$(dirname "$here")"
env_file="$deploy/.env"
# XP_DOCKER (default docker): the self-test (deploy/tests/release-selftest.sh) uses a fake.
dk="${XP_DOCKER:-docker}"
compose=("$dk" compose -f "$deploy/docker-compose.yml" --env-file "$env_file")
rclone_image="rclone/rclone:1.71@sha256:3103526c506266a9ecdf064efe99bf3677d92ef6407af124d8c56b4f49cbaa51" # rclone/rclone:1.71

local_only=false
prune=true
for a in "$@"; do
	case "$a" in
	--local-only) local_only=true ;;
	--safety)
		local_only=true
		prune=false
		;;
	--no-prune) prune=false ;;
	*)
		echo "usage: $0 [--local-only [--no-prune] | --safety]" >&2
		exit 64
		;;
	esac
done
# Round 7, 7.3: --no-prune is for release.sh's local dump only; the nightly run always keeps the
# three newest, so the server's disk cannot fill with dumps unseen.
if ! $prune && ! $local_only; then
	echo "usage: $0 [--local-only [--no-prune] | --safety]: --no-prune needs --local-only" >&2
	exit 64
fi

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
		# Plan 8 H8: tell the monitor and the watchdog (a --local-only or --safety dump is not the
		# nightly backup; its caller fails loudly by itself).
		if ! $local_only; then
			alert /fail
			record_backup dump false "$dump_bytes" "pg_dump failed or was not uploaded (exit $status)"
		fi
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
# restored may well be an older one), nor does a --no-prune one (release.sh run again after a
# release that stopped: the oldest of them may be the only dump from before the data moved).
if $prune; then
	ls -1t "$out_dir"/xperienz-*.dump 2>/dev/null | tail -n +4 | xargs -r rm -f
fi

if $local_only; then
	exit 0
fi

endpoint="$(setting BACKUP_S3_ENDPOINT)"
bucket="$(setting BACKUP_S3_BUCKET)"
key_id="$(setting BACKUP_S3_ACCESS_KEY_ID)"
secret="$(setting BACKUP_S3_SECRET_ACCESS_KEY)"
prefix="$(setting BACKUP_S3_PREFIX xperienz)"
for v in endpoint bucket key_id secret; do
	if [[ -z "${!v}" ]]; then
		echo "backup target not configured (BACKUP_S3_* in deploy/.env): kept the local dump only" >&2
		exit 2
	fi
done

# Fix round S-8: the key travels by environment (`-e NAME` copies it from this subshell), never
# on the docker command line, where `ps` and the process table would show it.
rclone() {
	(
		export RCLONE_CONFIG_DEST_TYPE=s3 RCLONE_CONFIG_DEST_PROVIDER=Other RCLONE_CONFIG_DEST_NO_CHECK_BUCKET=true
		export RCLONE_CONFIG_DEST_ENDPOINT="$endpoint" RCLONE_CONFIG_DEST_ACCESS_KEY_ID="$key_id" RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY="$secret"
		"$dk" run --rm 			-e RCLONE_CONFIG_DEST_TYPE -e RCLONE_CONFIG_DEST_PROVIDER -e RCLONE_CONFIG_DEST_NO_CHECK_BUCKET 			-e RCLONE_CONFIG_DEST_ENDPOINT -e RCLONE_CONFIG_DEST_ACCESS_KEY_ID -e RCLONE_CONFIG_DEST_SECRET_ACCESS_KEY 			-v "$out_dir:/data:ro" 			"$rclone_image" "$@"
	)
}

echo "uploading to $bucket/$prefix/"
rclone copyto "/data/$file" "dest:$bucket/$prefix/$file" --s3-upload-cutoff 64M
# No pruning here (fix round S-2): the bucket's lifecycle rule does it.
echo "[$(date -u +%FT%TZ)] backup done: $prefix/$file"
record_backup dump true "$dump_bytes" "uploaded $prefix/$file"
alert ""
