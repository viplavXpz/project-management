#!/usr/bin/env bash
# Integration test of the point-in-time restore chain with REAL WAL-G, Postgres and an S3 bucket
# (RustFS), nothing mocked (OPS-2, OPS-3). Needs Docker and network access (image pulls). Run it
# from anywhere; it touches only its own containers, network, volume and temp directory, all named
# xp-fx6* (compose project xp-fx6), and removes them at the end. It never reads deploy/.env: every
# secret is generated for the run.
#
#   deploy/tests/pitr-integration.sh              # the fixed scripts
#   XP_TEST_OLD_SCRIPTS=<git rev> deploy/tests/pitr-integration.sh   # the scripts of that commit
#                                                 # (restore.sh, lib/backup-common.sh): proves the bug
#
# The stack is reduced to the database plus idle stand-ins for
# the writers (api, web, workers, notifier), because the restore script only stops and starts them.
#
# Scenario:
#   1. rows a, b; base backup 1; a moment T; row x written after T
#   2. restore.sh --pitr T                  -> a, b only (x is after T)        (the restore works)
#   3. row c; base backup 2; row d
#   4. restore.sh --pitr latest             -> a, b, c, d                      (OPS-2: base backup 2
#      must not carry the first restore's target T, or this stops at T and loses c and d)
#   5. disaster: the volume is destroyed; an EMPTY cluster starts and archives against the old
#      archive (OPS-3: it must not overwrite old WAL); restore.sh --pitr latest --skip-safety
#      -> a, b, c, d again
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
src="$(cd "$here/.." && pwd)"
dk="${XP_DOCKER:-docker}"
src_w="$src"
if command -v cygpath >/dev/null 2>&1; then src_w="$(cygpath -m "$src")"; fi
project=xp-fx6
net=xp-fx6-net
work="$(mktemp -d)"; if command -v cygpath >/dev/null 2>&1; then work="$(cygpath -m "$work")"; fi
rand() { head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n'; }
fails=0
pass() { echo "ok   $1"; }
fail() { echo "FAIL $1: $2"; fails=$((fails + 1)); }

cleanup() {
	set +e
	if [[ -f "$work/deploy/docker-compose.yml" ]]; then
		"$dk" compose -p "$project" -f "$work/deploy/docker-compose.yml" --env-file "$work/deploy/.env" down -v --remove-orphans >/dev/null 2>&1
	fi
	"$dk" rm -f xp-fx6-rustfs >/dev/null 2>&1
	"$dk" network rm "$net" >/dev/null 2>&1
	"$dk" rmi -f "xperienz-postgres:fx6" >/dev/null 2>&1
	rm -rf "$work"
}
trap cleanup EXIT

# --- infrastructure: network, registry, bucket -------------------------------------------------
"$dk" network create "$net" >/dev/null
s3_key="K$(rand | cut -c1-16)"
s3_secret="$(rand)"
"$dk" run -d --name xp-fx6-rustfs --network "$net" \
	-e RUSTFS_ACCESS_KEY="$s3_key" -e RUSTFS_SECRET_KEY="$s3_secret" \
	rustfs/rustfs:latest >/dev/null
for _ in $(seq 1 60); do
	if "$dk" run --rm --network "$net" -e AWS_ACCESS_KEY_ID="$s3_key" -e AWS_SECRET_ACCESS_KEY="$s3_secret" \
		amazon/aws-cli --endpoint-url http://xp-fx6-rustfs:9000 --region us-east-1 s3 mb s3://backups >/dev/null 2>&1; then
		break
	fi
	sleep 2
done
"$dk" run --rm --network "$net" -e AWS_ACCESS_KEY_ID="$s3_key" -e AWS_SECRET_ACCESS_KEY="$s3_secret" \
	amazon/aws-cli --endpoint-url http://xp-fx6-rustfs:9000 --region us-east-1 s3 ls s3://backups >/dev/null ||
	{ echo "the test bucket did not come up" >&2; exit 1; }

# The database image, built from this checkout (a registry on localhost is not reachable from the
# Docker daemon on Docker Desktop, so the images are not pulled through one here).
"$dk" build -q -f "$src_w/postgres.Dockerfile" -t "xperienz-postgres:fx6" "$src_w" >/dev/null

# --- a private deploy directory ------------------------------------------------------------------
d="$work/deploy"
mkdir -p "$d"
cp -r "$src/backup" "$src/lib" "$src/postgres" "$src/initdb-prod" "$d/"
if [[ -n "${XP_TEST_OLD_SCRIPTS:-}" ]]; then
	repo="$(git -C "$src" rev-parse --show-toplevel)"
	git -C "$repo" show "$XP_TEST_OLD_SCRIPTS:deploy/backup/restore.sh" >"$d/backup/restore.sh"
	git -C "$repo" show "$XP_TEST_OLD_SCRIPTS:deploy/lib/backup-common.sh" >"$d/lib/backup-common.sh"
	echo "(using restore.sh and backup-common.sh of $XP_TEST_OLD_SCRIPTS)"
fi
chmod +x "$d/backup/"*.sh
cat >"$d/.env" <<EOF
XP_POSTGRES_TAG=fx6
XP_IMAGE_TAG=t1
POSTGRES_PASSWORD=$(rand)
APP_DB_PASSWORD=$(rand)
MIGRATOR_DB_PASSWORD=$(rand)
WORKER_DB_PASSWORD=$(rand)
NOTIFIER_DB_PASSWORD=$(rand)
WATCHDOG_DB_PASSWORD=$(rand)
BACKUP_S3_ENDPOINT=http://xp-fx6-rustfs:9000
BACKUP_S3_BUCKET=backups
BACKUP_S3_ACCESS_KEY_ID=$s3_key
BACKUP_S3_SECRET_ACCESS_KEY=$s3_secret
WALG_LIBSODIUM_KEY=$(rand)
EOF
# The database service as in deploy/docker-compose.yml; the writers are idle stand-ins.
cat >"$d/docker-compose.yml" <<'EOF'
name: xp-fx6
x-idle: &idle
  image: alpine:latest
  command: ["sleep", "100000"]
  init: true
services:
  postgres:
    image: ${XP_REGISTRY:-}xperienz-postgres:${XP_POSTGRES_TAG:-latest}
    init: true
    stop_grace_period: 60s
    shm_size: 256m
    environment:
      POSTGRES_USER: postgres
      POSTGRES_PASSWORD: ${POSTGRES_PASSWORD}
      APP_DB_PASSWORD: ${APP_DB_PASSWORD}
      MIGRATOR_DB_PASSWORD: ${MIGRATOR_DB_PASSWORD}
      WORKER_DB_PASSWORD: ${WORKER_DB_PASSWORD}
      NOTIFIER_DB_PASSWORD: ${NOTIFIER_DB_PASSWORD}
      WATCHDOG_DB_PASSWORD: ${WATCHDOG_DB_PASSWORD}
      WALG_S3_PREFIX: s3://${BACKUP_S3_BUCKET}/wal-g
      AWS_ENDPOINT: ${BACKUP_S3_ENDPOINT}
      AWS_REGION: us-east-1
      AWS_ACCESS_KEY_ID: ${BACKUP_S3_ACCESS_KEY_ID}
      AWS_SECRET_ACCESS_KEY: ${BACKUP_S3_SECRET_ACCESS_KEY}
      WALG_LIBSODIUM_KEY: ${WALG_LIBSODIUM_KEY}
    volumes:
      - pgdata:/var/lib/postgresql
      - ./initdb-prod:/docker-entrypoint-initdb.d:ro
    networks: [t]
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -h 127.0.0.1 -U postgres -d xperienz"]
      interval: 3s
      timeout: 3s
      retries: 40
      start_period: 20s
  api: {<<: *idle, networks: [t]}
  web: {<<: *idle, networks: [t]}
  worker-video: {<<: *idle, networks: [t]}
  worker-general: {<<: *idle, networks: [t]}
  notifier: {<<: *idle, networks: [t]}
volumes:
  pgdata:
networks:
  t:
    name: xp-fx6-net
    external: true
EOF

compose=("$dk" compose -p "$project" -f "$d/docker-compose.yml" --env-file "$d/.env")
sql() { "${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -tAq -c "$1" </dev/null; }
rows() { sql "select string_agg(v, ',' order by id) from t" | tr -d '[:space:]'; }
wait_pg() {
	local i
	for i in $(seq 1 90); do
		[[ "$("${compose[@]}" ps --format '{{.Health}}' postgres 2>/dev/null | head -n1)" == healthy ]] && return 0
		sleep 2
	done
	echo "postgres did not become healthy" >&2
	return 1
}
restore() { printf 'RESTORE\n' | RESTORE_WAIT_STEP=2 RESTORE_ARCHIVE_WAIT_SECS=120 RESTORE_WAIT_SECS=300 "$d/backup/restore.sh" "$@"; }
leftovers() {
	sql "select count(*) from pg_file_settings where sourcefile like '%postgresql.auto.conf' and (name like 'recovery\_%' or name = 'restore_command')" | tr -d '[:space:]'
}
archiver_wait() { # until the archiver has shipped everything switched so far
	local want last i
	want="$(sql 'select pg_walfile_name(pg_switch_wal())' | tr -d '[:space:]')"
	for i in $(seq 1 60); do
		last="$(sql "select coalesce(last_archived_wal,'') from pg_stat_archiver" | tr -d '[:space:]')"
		[[ "${last:0:24}" > "$want" || "${last:0:24}" == "$want" ]] && return 0
		sleep 2
	done
	return 1
}

# --- 1. first life -------------------------------------------------------------------------------
"${compose[@]}" up -d postgres >/dev/null
wait_pg
sql "create table t(id serial primary key, v text); insert into t(v) values ('a'),('b')" >/dev/null
"$d/backup/basebackup.sh" >/dev/null
sql "insert into t(v) values ('b2')" >/dev/null
sleep 2
moment="$(sql "select to_char(now() at time zone 'utc','YYYY-MM-DD HH24:MI:SS') || 'Z'" | tr -d '\n')"
sleep 2
sql "insert into t(v) values ('x')" >/dev/null
archiver_wait || { echo "archiver never caught up" >&2; exit 1; }
[[ "$(rows)" == "a,b,b2,x" ]] || fail setup "rows are $(rows)"

# --- 2. restore to the moment ----------------------------------------------------------------------
if restore --pitr "$moment" >"$work/r1.log" 2>&1; then :; else fail first_restore "failed: $(tail -n 8 "$work/r1.log")"; fi
wait_pg
[[ "$(rows)" == "a,b,b2" ]] && pass pitr_to_a_moment || fail pitr_to_a_moment "rows are $(rows) (want a,b,b2)"
[[ "$(leftovers)" == 0 ]] && pass recovery_settings_removed_after_restore || fail recovery_settings_removed_after_restore "$(leftovers) left in postgresql.auto.conf"

# --- 3. life after the restore, new base backup ---------------------------------------------------
sql "insert into t(v) values ('c')" >/dev/null
"$d/backup/basebackup.sh" >/dev/null
sql "insert into t(v) values ('d')" >/dev/null
archiver_wait || { echo "archiver never caught up" >&2; exit 1; }

# --- 4. restore to the latest: must include c and d ----------------------------------------------
if restore --pitr latest >"$work/r2.log" 2>&1; then :; else fail second_restore "failed: $(tail -n 8 "$work/r2.log")"; fi
wait_pg
[[ "$(rows)" == "a,b,b2,c,d" ]] && pass later_pitr_latest_includes_rows_after_the_new_base_backup ||
	fail later_pitr_latest_includes_rows_after_the_new_base_backup "rows are $(rows) (want a,b,b2,c,d)"

# --- 5. disaster: the volume is lost, an empty cluster starts against the old archive --------------
sql "insert into t(v) values ('e')" >/dev/null
archiver_wait || true
"${compose[@]}" stop postgres >/dev/null
"${compose[@]}" rm -f postgres >/dev/null
"$dk" volume rm -f "${project}_pgdata" >/dev/null
"${compose[@]}" up -d --no-deps postgres >/dev/null
wait_pg
# The empty cluster writes WAL segment 1 on timeline 1, which the old archive already holds.
"${compose[@]}" exec -T postgres psql -U postgres -d postgres -qtA -c "select pg_switch_wal()" </dev/null >/dev/null
sleep 12
failed="$("${compose[@]}" exec -T postgres psql -U postgres -d postgres -tAq -c "select failed_count from pg_stat_archiver" </dev/null | tr -d '[:space:]')"
[[ "${failed:-0}" -ge 1 ]] && pass empty_cluster_cannot_overwrite_the_old_archive ||
	fail empty_cluster_cannot_overwrite_the_old_archive "the archiver did not refuse the clashing segment (failed_count=${failed:-?})"
if restore --pitr latest --skip-safety >"$work/r3.log" 2>&1; then :; else fail dr_restore "failed: $(tail -n 8 "$work/r3.log")"; fi
wait_pg
# 'e' was written last and archived by archiver_wait (best effort): the old history must be there.
case "$(rows)" in
a,b,b2,c,d | a,b,b2,c,d,e) pass disaster_recovery_restores_the_old_archive ;;
*) fail disaster_recovery_restores_the_old_archive "rows are $(rows)" ;;
esac

echo "pitr-integration: $fails failed"
((fails == 0))
