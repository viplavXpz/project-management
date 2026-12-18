#!/usr/bin/env bash
# Shared by deploy/rollback.sh and deploy/release.sh. Sourced, never run.
# Expects: the array $compose, $releases_log, field() and $here (the folder of rollback/).
# shellcheck disable=SC2154
#
# Migration 0128 (18 Dec 2026) lets the clients' project history hold three kinds that the release
# before it does not know, and that release answers an error instead of a page when it meets one.
# So a rollback over 0128 sets those rows aside, and the next release forward puts them back
# (deploy/rollback/*.sql; deploy/backup/README.md, section 3).

# Run deploy/rollback/<$1>-delay-history.sql in the database and print what it did.
delay_history() {
	"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -v step="$1" -qtA \
		-f - <"$here/rollback/$1-delay-history.sql"
}

# Whether release $1 is from before 0128: "yes", "no", or a failure when the database does not
# answer. A tag first released here before 0128 ran cannot hold it.
release_lacks_delay_history() {
	local applied first
	applied="$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA \
		-c "select coalesce(max(extract(epoch from installed_on)::bigint), 0) from public._sqlx_migrations where version = 128" </dev/null |
		tr -d '[:space:]')" || return 1
	if [[ ! "$applied" =~ ^[1-9][0-9]*$ ]]; then
		echo no
		return 0
	fi
	first="$(grep -F " tag=$1 " "$releases_log" | grep -E ' action=release( |$)' | head -n 1 | cut -d' ' -f1)"
	first="$(date -u -d "$first" +%s)" || return 1
	if ((first < applied)); then echo yes; else echo no; fi
}

# Whether rows are set aside (the holding table is there).
delay_history_is_held() {
	local held
	held="$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA \
		-c "select to_regclass('app.rollback_history_held') is not null" </dev/null | tr -d '[:space:]')" || return 1
	[[ "$held" == t ]]
}
