#!/usr/bin/env bash
# Shared by the backup scripts (backup.sh, basebackup.sh, restore.sh, drill.sh). Sourced.
# Expects: $env_file (deploy/.env) and the array $compose (docker compose ... --env-file ...).
# shellcheck disable=SC2154,SC2034

# The value of KEY in deploy/.env (last assignment; quotes removed). Never print a secret with it.
setting() {
	local v
	v="$(grep -E "^$1=" "$env_file" | tail -n 1 | cut -d= -f2- | sed -e 's/^ *//' -e 's/ *$//' -e 's/^"\(.*\)"$/\1/')" || true
	printf '%s' "${v:-${2:-}}"
}

# Report a backup outcome to the database (app.ops_record_backup, migration 0030), which the
# watchdog alerts from. Called as the superuser inside the postgres container; a failure to
# record never fails the backup itself (the database may be exactly what is broken).
#   record_backup <dump|base|drill> <true|false> [bytes] [detail (no secrets)]
record_backup() {
	local kind="$1" ok="$2" bytes="${3:-}" detail="${4:-}" has
	# Before the first migration the function does not exist (first deploy): nothing to record,
	# and no error noise either.
	has="$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -qtA 		-c "select to_regprocedure('app.ops_record_backup(text,boolean,bigint,text)') is not null" </dev/null 2>/dev/null | tr -d '[:space:]')" || has=""
	[[ "$has" == f ]] && return 0
	"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA \
		-v "k=$kind" -v "ok=$ok" -v "b=$bytes" -v "d=$detail" \
		<<<"select app.ops_record_backup(:'k', :'ok'::boolean, nullif(:'b', '')::bigint, :'d')" >/dev/null ||
		echo "could not record the $kind outcome in app.ops_backup_runs" >&2
}

# A recovery target time in the form Postgres accepts in recovery_target_time: a numeric UTC
# offset, never a zone abbreviation such as Z ("Z" makes the server refuse to start).
numeric_offset_time() { date -d "$1" '+%Y-%m-%d %H:%M:%S.%6N%:z'; }

# Fix round C-11: a recovery target must name a day, a time of day and a time zone, e.g.
# "2026-12-02 10:15:00+05:30" or "2026-12-02T04:45Z". A day alone, or a time without a zone,
# would be read as midnight or in the server's zone.
valid_pitr_time() {
	local re='^[0-9]{4}-[0-9]{2}-[0-9]{2}[T ][0-9]{2}:[0-9]{2}(:[0-9]{2}(\.[0-9]{1,6})?)? ?([+-][0-9]{2}(:?[0-9]{2})?|Z)$'
	[[ "$1" =~ $re ]] && date -d "$1" +%s >/dev/null 2>&1
}

# The name of the WAL-G base backup with the LATEST finish time at or before $1 (a time WITH a
# time zone), or the latest of all for `latest`. Entries whose finish time cannot be read are
# skipped (fix round C-10: the listing's order is not relied on). Uses the caller's function
# `walg`, which runs xp-walg in some container. Prints nothing when there is none.
pick_base() {
	local target="$1" target_epoch=0 listing best="" best_epoch=-1 chunk n f fe
	[[ "$target" == "latest" ]] || target_epoch="$(date -d "$target" +%s)"
	listing="$(walg backup-list --detail --json | tr '{' '\n')"
	while IFS= read -r chunk; do
		n="$(sed -n 's/.*"backup_name": *"\([^"]*\)".*/\1/p' <<<"$chunk")"
		[[ -n "$n" ]] || continue
		f="$(sed -n 's/.*"finish_time": *"\([^"]*\)".*/\1/p' <<<"$chunk")"
		[[ -n "$f" ]] || continue
		fe="$(date -d "$f" +%s 2>/dev/null)" || continue
		[[ "$fe" =~ ^[0-9]+$ ]] || continue
		if [[ "$target" != "latest" ]] && ((fe > target_epoch)); then continue; fi
		if ((fe > best_epoch)); then
			best="$n"
			best_epoch="$fe"
		fi
	done <<<"$listing"
	printf '%s' "$best"
}

# Fix round C-4: the upload time (epoch seconds) of the newest archived WAL segment, from
# `wal-g st ls wal_005/` (lines "obj <size> <YYYY-MM-DD HH:MM:SS.mmm +0000 UTC> <name>"). A
# segment holds only changes made before its upload, so a recovery target after this time can
# never be reached. Uses the caller's `walg`. Prints nothing (status 1) when unknown.
newest_wal_epoch() {
	local listing best=0 e
	listing="$(walg st ls wal_005/ 2>/dev/null)" || return 1
	while read -r kind _size d t z _rest; do
		[[ "$kind" == obj ]] || continue
		e="$(date -d "$d $t $z" +%s 2>/dev/null)" || continue
		((e > best)) && best="$e"
	done <<<"$listing"
	((best > 0)) || return 1
	printf '%s' "$best"
}

# Fix round C-1: the release this server runs, from deploy/.env (release.sh and rollback.sh
# write XP_IMAGE_TAG there). Exports XP_IMAGE_TAG (and XP_POSTGRES_TAG when set) so that every
# compose call starts that release, never :latest. Refuses (exit 78) without it; with a registry
# the database image needs an explicit tag too (CI publishes no :latest).
use_release_tags() {
	local t p
	t="$(setting XP_IMAGE_TAG)"
	if [[ -z "$t" || "$t" == latest ]]; then
		echo "XP_IMAGE_TAG is not set in deploy/.env: refusing to start the stack on :latest." >&2
		echo "release.sh writes it; on an older server add XP_IMAGE_TAG=<tag of the last line of deploy/releases.log>." >&2
		exit 78
	fi
	p="$(setting XP_POSTGRES_TAG)"
	if [[ -n "$(setting XP_REGISTRY)" ]] && [[ -z "$p" || "$p" == latest ]]; then
		echo "XP_POSTGRES_TAG is not set in deploy/.env (needed with XP_REGISTRY: main or a sha)." >&2
		exit 78
	fi
	export XP_IMAGE_TAG="$t"
	if [[ -n "$p" ]]; then export XP_POSTGRES_TAG="$p"; else unset XP_POSTGRES_TAG; fi
}

# Runs as root in a one-off postgres container (PGDATA set, the data volume mounted, Postgres
# NOT running): moves any old data directory aside, fetches a base backup and prepares recovery.
# Arguments: <backup name> <latest | recovery target time>. Used by restore.sh --pitr and drill.sh.
read -r -d '' walg_restore_script <<'EOS' || true
set -euo pipefail
base="$1"; target="$2"
old="${PGDATA}.pre-pitr-$(date -u +%Y%m%dT%H%M%SZ)"
if [ -d "$PGDATA" ]; then mv "$PGDATA" "$old"; fi
install -d -o postgres -g postgres -m 0700 "$PGDATA"
gosu postgres /usr/local/bin/xp-walg backup-fetch "$PGDATA" "$base"
# OPS-2: a base backup taken after an earlier point-in-time restore may carry that restore's
# recovery settings in its postgresql.auto.conf (restore_command, recovery_target_*): they would
# make this recovery stop at the OLD target. Strip every recovery_* / restore_command line first.
if [ -f "$PGDATA/postgresql.auto.conf" ]; then
  sed -i -E '/^[[:space:]]*(recovery_[a-z_]+|restore_command|archive_cleanup_command)[[:space:]]*=/d' "$PGDATA/postgresql.auto.conf"
fi
rm -f "$PGDATA/standby.signal"
touch "$PGDATA/recovery.signal"
{
  echo "restore_command = '/usr/local/bin/xp-walg wal-fetch %f %p'"
  if [ "$target" != latest ]; then echo "recovery_target_time = '$target'"; fi
  echo "recovery_target_action = 'promote'"
} >>"$PGDATA/postgresql.auto.conf"
chown postgres:postgres "$PGDATA/postgresql.auto.conf" "$PGDATA/recovery.signal"
if [ -d "$old" ]; then echo "xp-restore: the previous data directory is kept at $old (delete it once the restore is verified)"; fi
EOS
