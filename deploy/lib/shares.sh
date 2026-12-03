#!/usr/bin/env bash
# Shared by deploy/rollback.sh and deploy/backup/restore.sh. Sourced, never run.
# Expects: the array $compose.
# shellcheck disable=SC2154

# End every share that still waits for its 5 minutes (app.pending_shares, 0050) and print the
# versions: an older release has no runner for them, and a restored one may be days old; a client
# must never get it by surprise. A notifier that knows `version.share_failed` (0050) tells whoever
# pressed "It was not sent in time"; after a rollback to a release from before it nobody is told, and
# the printed list is the only word of it. Nothing on a database from before 0050. Fails when the database does not answer.
end_waiting_shares() {
	local has ended
	has="$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA \
		-c "select to_regclass('app.pending_shares') is not null" </dev/null | tr -d '[:space:]')" || return 1
	[[ "$has" == f ]] && return 0
	ended="$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -c "
		with waiting as materialized (
			select s.version_id, p.code || ', ' || m.name || ', Draft ' || v.number as draft
			from app.pending_shares s join app.versions v on v.id = s.version_id
			join app.milestones m on m.id = v.milestone_id join app.projects p on p.id = s.project_id
			order by s.due_at)
		select draft || ' (version ' || version_id || ')' from waiting
		where app.fail_share(version_id, 'not_in_time', now())" </dev/null)" || return 1
	[[ -n "$ended" ]] || return 0
	echo "These shares were waiting and were ended; the client did not get them. Share them again:"
	printf '  %s\n' "$ended"
}
