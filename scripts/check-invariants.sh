#!/usr/bin/env bash
# Run scripts/invariants.sql (as the Postgres superuser) on every database whose name starts with
# "xperienz" (the dev/e2e databases the browser tests leave behind) and fail when a code outside
# scripts/invariants.allow is violated. CI runs it after the Playwright suites (FX8, DATA-9).
#
#   PGHOST=127.0.0.1 PGPORT=5544 PGUSER=postgres PGPASSWORD=postgres_dev scripts/check-invariants.sh [database...]
#
# It fails loudly (exit 2) when it cannot check: no connection, a named database that does not
# exist, or any SQL error in invariants.sql (a renamed column, a missing table, an unmigrated
# database). Exit 1 means a violated invariant; exit 0 means every check ran and held.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
allow="$here/invariants.allow"
status=0
fail() { echo "check-invariants: $*" >&2; exit 2; }
errs="$(mktemp)"
trap 'rm -f "$errs"' EXIT
if [ "$#" -gt 0 ]; then
  dbs=""
  for want in "$@"; do
    found="$(echo "select datname from pg_database where datname = :'want' and not datistemplate"       | psql -X -At -v ON_ERROR_STOP=1 -v want="$want" -d postgres 2>"$errs")"       || fail "cannot list databases: $(cat "$errs")"
    [ -n "$found" ] || fail "database \"$want\" does not exist, nothing was checked"
    dbs="$dbs$found"$'
'
  done
else
  dbs="$(psql -X -At -v ON_ERROR_STOP=1 -d postgres -c "select datname from pg_database where datname like 'xperienz%' and not datistemplate order by 1" 2>"$errs")"     || fail "cannot list databases: $(cat "$errs")"
  [ -n "$dbs" ] || fail "no xperienz database found, nothing was checked"
fi
for db in $dbs; do
  # Any SQL error (and psql failing to connect) stops the script: a check that did not run must
  # never read as "invariants hold".
  out="$(psql -X -q -At -F'|' -v ON_ERROR_STOP=1 -d "$db" -f "$here/invariants.sql" 2>"$errs")"     || fail "[$db] invariants.sql could not run, the database was NOT checked: $(cat "$errs")"
  [ ! -s "$errs" ] || fail "[$db] invariants.sql printed errors, the database was NOT checked: $(cat "$errs")"
  bad=""
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    code="${line%%|*}"
    known=0
    while IFS='|' read -r prefix _reason; do
      case "$prefix" in ''|'#'*) continue ;; esac
      case "$code" in "$prefix"*) known=1; break ;; esac
    done < "$allow"
    if [ "$known" = 0 ]; then bad="$bad$line"$'\n'; else echo "[$db] known: $code"; fi
  done <<< "$out"
  if [ -n "$bad" ]; then
    echo "[$db] INVARIANTS VIOLATED (code|count|sample):" >&2
    printf '%s' "$bad" >&2
    status=1
  else
    echo "[$db] invariants hold"
  fi
done
exit $status
