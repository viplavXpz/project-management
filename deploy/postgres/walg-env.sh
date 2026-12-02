#!/bin/sh
# WAL-G with this stack's settings (Plan 8 H8): the one entry point for the archive command, the
# base backups and the restores, inside the postgres container.
#
#   xp-walg wal-push <path>            (archive_command)
#   xp-walg backup-push "$PGDATA"
#   xp-walg backup-list
#
# The container environment supplies WALG_S3_PREFIX, AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY,
# AWS_ENDPOINT, AWS_REGION and WALG_LIBSODIUM_KEY (64 hex characters, the owner keeps a copy:
# losing it makes every backup unreadable). This wrapper only adds fixed defaults.
set -eu
: "${WALG_S3_PREFIX:?WALG_S3_PREFIX is not set}"
: "${WALG_LIBSODIUM_KEY:?WALG_LIBSODIUM_KEY is not set}"
export WALG_LIBSODIUM_KEY_TRANSFORM="${WALG_LIBSODIUM_KEY_TRANSFORM:-hex}"
export WALG_COMPRESSION_METHOD="${WALG_COMPRESSION_METHOD:-zstd}"
# OPS-3: never overwrite an archived WAL object with different content. A brand-new cluster
# (disaster recovery on an empty volume, `xp up postgres` before the restore) starts at timeline 1
# segment 1 again, which the old archive already holds: without this its archive_command would
# replace the old history. With it wal-push fails for the clashing segment (the archiver alert
# fires, the old archive stays intact); re-pushing identical content (a retry) still succeeds.
export WALG_PREVENT_WAL_OVERWRITE="${WALG_PREVENT_WAL_OVERWRITE:-true}"
export AWS_S3_FORCE_PATH_STYLE="${AWS_S3_FORCE_PATH_STYLE:-true}"
export PGHOST="${PGHOST:-/var/run/postgresql}"
export PGUSER="${PGUSER:-postgres}"
export PGDATABASE="${PGDATABASE:-postgres}"
exec /usr/local/bin/wal-g "$@"
