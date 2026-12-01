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
	local kind="$1" ok="$2" bytes="${3:-}" detail="${4:-}"
	"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA \
		-v "k=$kind" -v "ok=$ok" -v "b=$bytes" -v "d=$detail" \
		<<<"select app.ops_record_backup(:'k', :'ok'::boolean, nullif(:'b', '')::bigint, :'d')" >/dev/null ||
		echo "could not record the $kind outcome in app.ops_backup_runs" >&2
}

# A recovery target time in the form Postgres accepts in recovery_target_time: a numeric UTC
# offset, never a zone abbreviation such as Z ("Z" makes the server refuse to start).
numeric_offset_time() { date -d "$1" '+%Y-%m-%d %H:%M:%S.%6N%:z'; }

# The name of the newest WAL-G base backup that finished before $1 (a time WITH a time zone), or
# of the newest of all for `latest`. Uses the caller's function `walg`, which runs xp-walg in
# some container. Prints nothing when there is none.
pick_base() {
	local target="$1" target_epoch=0 listing best="" chunk n f fe
	[[ "$target" == "latest" ]] || target_epoch="$(date -d "$target" +%s)"
	listing="$(walg backup-list --detail --json | tr '{' '\n')"
	while IFS= read -r chunk; do
		n="$(sed -n 's/.*"backup_name": *"\([^"]*\)".*/\1/p' <<<"$chunk")"
		[[ -n "$n" ]] || continue
		f="$(sed -n 's/.*"finish_time": *"\([^"]*\)".*/\1/p' <<<"$chunk")"
		fe="$(date -d "$f" +%s 2>/dev/null || echo 0)"
		if [[ "$target" == "latest" ]] || ((fe <= target_epoch)); then
			best="$n"
		fi
	done <<<"$listing"
	printf '%s' "$best"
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
touch "$PGDATA/recovery.signal"
{
  echo "restore_command = '/usr/local/bin/xp-walg wal-fetch %f %p'"
  if [ "$target" != latest ]; then echo "recovery_target_time = '$target'"; fi
  echo "recovery_target_action = 'promote'"
} >>"$PGDATA/postgresql.auto.conf"
chown postgres:postgres "$PGDATA/postgresql.auto.conf" "$PGDATA/recovery.signal"
if [ -d "$old" ]; then echo "xp-restore: the previous data directory is kept at $old (delete it once the restore is verified)"; fi
EOS
