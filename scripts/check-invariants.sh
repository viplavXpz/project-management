#!/usr/bin/env bash
# Run scripts/invariants.sql (as the Postgres superuser) on every database whose name starts with
# "xperienz" (the dev/e2e databases the browser tests leave behind) and fail when a code outside
# scripts/invariants.allow is violated. CI runs it after the Playwright suites (FX8, DATA-9).
#
#   PGHOST=127.0.0.1 PGPORT=5544 PGUSER=postgres PGPASSWORD=postgres_dev scripts/check-invariants.sh
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
allow="$here/invariants.allow"
status=0
dbs="$(psql -X -At -d postgres -c "select datname from pg_database where datname like 'xperienz%' and not datistemplate order by 1")"
[ -n "$dbs" ] || { echo "check-invariants: no xperienz database found" >&2; exit 1; }
for db in $dbs; do
  out="$(psql -X -q -At -F'|' -d "$db" -f "$here/invariants.sql")"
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
