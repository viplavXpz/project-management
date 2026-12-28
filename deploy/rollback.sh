#!/usr/bin/env bash
# Roll back to an earlier release (Plan 8 H8, D18). Run on the VPS as the deploy user.
#
#   deploy/rollback.sh              back to the previous tag in deploy/releases.log
#   deploy/rollback.sh <tag>        back to that tag (its images must still be on this server or
#                                   in the registry)
#
# Shares that still wait for their 5 minutes are ended and listed (lib/shares.sh).
# At the end it runs the data fixes of deploy/sql again (the bulk-status retag, the meeting
# confirmations, B20's never-reached Call backs and 0149's Meeting scheduled clean-up), as
# release.sh does: the older api writes
# again without them. A failure warns.
# Over migration 0128 (pauses and moved dates) the history rows the older release cannot read are set
# aside first, or every client on those projects would get an error; the next release forward puts
# them back (lib/delay-history.sh; deploy/backup/README.md, section 3).
# The same steps as release.sh without the migration: the old images run on the new schema
# (migrations are expand-contract). It REFUSES when any release after the target is marked
# `contract` in deploy/releases.log (a release-started line counts: the migration may have run
# before the release failed): that release changed the schema in a way the old code cannot use,
# and only a database restore (deploy/backup/restore.sh) can undo it. The restore starts the release
# named by XP_IMAGE_TAG in deploy/.env, so the refusal also says when that must be set to the target
# FIRST (otherwise the restored database is migrated again by the release being undone). It also refuses a tag that
# was never released here. After a failed release, `rollback.sh` alone returns to the last good
# release. On success it records the rollback and sets XP_IMAGE_TAG in deploy/.env, and
# XP_MIGRATE_DB_AHEAD=1: the database now holds migrations the target does not know, which its
# `migrate` then accepts (a release from before 24 Dec 2026 does not know the switch: start its
# services with `xp up -d --no-deps <service>`; docs/operations/deploy.md, section 5).
# compose, releases_log and the helpers come from the sourced file.
# shellcheck disable=SC2154,SC2034
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="${XP_DEPLOY_DIR:-$here}"
# shellcheck source=lib/release-common.sh
. "$here/lib/release-common.sh"
# shellcheck source=lib/shares.sh
. "$here/lib/shares.sh"
# shellcheck source=lib/delay-history.sh
. "$here/lib/delay-history.sh"

want="${1:-}"
case "$want" in
-h | --help)
	sed -n '2,/^set -euo/p' "$0" | sed -e '/^set -euo/d' -e 's/^# \{0,1\}//'
	exit 0
	;;
-*)
	echo "usage: $0 [<tag>]" >&2
	exit 64
	;;
esac

last="$(last_release)"
[[ -n "$last" ]] || { echo "rollback: deploy/releases.log has no finished release: nothing to roll back" >&2; exit 1; }
current="$(field "$last" tag)"
# A release that failed after its release-started line: the default target is the last good
# release (what ran before it), not the one before that.
failed=""
if [[ "$(field "$(last_line)" action)" == "release-started" ]]; then
	failed="$(field "$(last_line)" tag)"
fi
if [[ -n "$want" ]]; then
	target="$want"
elif [[ -n "$failed" ]]; then
	target="$current"
else
	target="$(field "$last" previous)"
	# An older log line may name the release itself as its previous (the same tag released twice).
	if [[ "$target" == "$current" ]]; then target="$(last_other_release "$current")"; fi
fi
if [[ -z "$target" || "$target" == "none" ]]; then
	echo "rollback: there is no previous release to go back to" >&2
	exit 1
fi
[[ "$target" =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$ ]] || { echo "rollback: bad tag" >&2; exit 64; }

# Fix round C-2: refuse when ANY contract migration was recorded after the target's release
# (including one whose release then failed), not only when the newest release is one.
contracts="$(contract_after "$target")"
if [[ "$contracts" == "unknown" ]]; then
	echo "rollback: $target was never released on this server (not in deploy/releases.log), so it is" >&2
	echo "          unknown whether a contract migration followed it. Release it instead: deploy/release.sh $target" >&2
	exit 1
fi
if [[ -n "$contracts" ]]; then
	echo "rollback: release(s) $contracts after $target contain a contract migration; the code of $target cannot run on the new schema." >&2
	# OPS-16: restore.sh starts the writers on the tag in deploy/.env. While that is not the target,
	# the restored database would be migrated all over again by that release's migrate step.
	env_tag="$(sed -n 's/^XP_IMAGE_TAG=//p' "$env_file" 2>/dev/null | tail -n 1)"
	if [[ "$env_tag" != "$target" ]]; then
		echo "rollback: do not run restore.sh yet: deploy/.env starts ${env_tag:-no release} (XP_IMAGE_TAG), so a restore now would start it on the restored" >&2
		echo "          database and its migration would apply the contract change all over again. Set XP_IMAGE_TAG=$target in deploy/.env FIRST." >&2
	else
		echo "          deploy/.env already starts $target (XP_IMAGE_TAG), so the restore below is safe." >&2
	fi
	echo "          Restore the database from before it: deploy/backup/restore.sh --pitr \"<time before that release>\"" >&2
	echo "          (deploy/backup/README.md, \"Restore\"); it starts $target when it is done." >&2
	exit 1
fi

check_env
export XP_IMAGE_TAG="$target"
say "rolling back ${failed:-$current} -> $target"
"${compose[@]}" pull api web worker-video worker-general render notifier watchdog || say "pull failed: using the images already on this server"

over_delays="$(release_lacks_delay_history "$target")" || {
	echo "rollback: the database did not say whether $target knows pauses and moved dates (migration 0128). Nothing was changed. Run this again." >&2
	exit 1
}
if [[ "$over_delays" == yes ]]; then
	say "$target is from before pauses and moved dates (migration 0128): setting their history rows aside"
	if ! delay_history set-aside; then
		echo "rollback: they could not be set aside, and with them in the history every client on those projects would get an error on $target." >&2
		echo "          Nothing was changed. Run this again (deploy/backup/README.md, section 3)." >&2
		exit 1
	fi
	held=yes
	# Again once the older api serves: somebody may have paused a project in between.
	after_api_roll() {
		delay_history set-aside || {
			echo "WARNING: history rows written in the last seconds may still be there, and a client on such a project gets an error page." >&2
			echo "         Set them aside by hand now: deploy/backup/README.md, section 3." >&2
		}
	}
fi
# Round 5, 9.2: a rollback that stops in roll_services (a service that does not come up, the check
# through Caddy) has replaced some services and recorded nothing. Say so, and what to do.
# Round 6, 9.1: deploy/.env and the last finished line of releases.log name $current, also after a
# failed release (release.sh writes them only on success); the failed release is named apart.
rolled=false
on_exit() {
	local status=$?
	if ((status != 0)) && ! $rolled; then
		if [[ "${held:-}" == yes ]]; then
			if [[ "$target" != "$current" ]]; then
				echo "The history rows about pauses and moved dates are set aside. If you stay on $current, put them back by hand:" >&2
				echo "deploy/backup/README.md, section 3. Running the rollback again is fine as it is." >&2
			else
				echo "The history rows about pauses and moved dates are set aside, as $current needs them. The next deploy/release.sh" >&2
				echo "forward puts them back (deploy/backup/README.md, section 3). Running the rollback again is fine as it is." >&2
			fi
		fi
		echo "rollback: NOT done. Some services may already run $target, but deploy/.env and deploy/releases.log still name $current." >&2
		if [[ -n "$failed" ]]; then
			echo "          The failed release was $failed; it never finished, so neither file names it." >&2
		fi
		echo "          Fix the cause, then run deploy/rollback.sh $target again until it prints \"rollback to $target done\"; run no other xp up in between." >&2
		echo "          If the new Caddyfile is the fault, put the previous one back FIRST (docs/operations/deploy.md, section 5, \"Backing out a Caddyfile change\")." >&2
	fi
}
trap on_exit EXIT
roll_services
rolled=true
# The older release may not know the shares that wait. The rollback itself is done: say it loudly.
end_waiting_shares ||
	echo "WARNING: the shares that still wait could not be ended: look at app.pending_shares before anybody shares again" >&2
# Round 4, 9.2: what the api wrote during the rollback (and the failed release before it) misses
# what the newer migrations backfilled. The same files as release.sh; a failure only warns.
run_backfill() {
	local task="$1" file="$2" what="$3"
	if [[ -f "$here/sql/$file" ]] &&
		"${compose[@]}" exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -v task="$task" -qtA \
			-f - <"$here/sql/$file"; then
		return 0
	fi
	echo "WARNING: $what Run by hand:" >&2
	echo "         xp exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -f - <deploy/sql/$file" >&2
}
run_backfill retag-bulk retag-bulk-entries.sql "the bulk status changes made during the rollback are not tagged yet and count as calls."
run_backfill confirm-meetings confirm-meetings.sql "the meetings booked during the rollback are not confirmed yet: their reminders stop and Move refuses them."
# Round 7, 7.2: the older api's "Call back on…" still makes a never-reached lead a Call back (B20).
# This catches the ones made during the deploy; the ones it makes while it serves wait for the next
# release, which runs the same file.
run_backfill b20-call-backs b20-call-backs.sql "the never-reached leads the old api made Call backs are not back at No response yet: they never park."
# B22 (owner: yes): 0149's Meeting scheduled clean-up again, as in release.sh.
run_backfill meeting-scheduled meeting-scheduled.sql "the Meeting scheduled leads the old api changed are not cleaned up yet: an old next action can keep them at the top of Priority."
# 28 Dec: the overdue next actions 0149 skipped, as in release.sh.
run_backfill ms-overdue ms-overdue-next-actions.sql "the Meeting scheduled leads with a booked meeting ahead still carry an overdue next action from before the move: they stay at the top of Priority."
# previous= is what ran before the target was released, so a second rollback goes further back.
target_previous="$(field "$(release_line_of "$target")" previous)"
printf '%s tag=%s previous=%s migrations=%s action=rollback from=%s\n' "$(date -u +%FT%TZ)" "$target" "${target_previous:-none}" "expand" "${failed:-$current}" >>"$releases_log"
persist_tag "$target"
persist_db_ahead 1
say "rollback to $target done"
say "if $target is from before 24 Dec 2026, start single services with: xp up -d --no-deps <service> (its migrate refuses a database that is ahead)"
if [[ "$over_delays" == yes ]]; then
	cat <<-NOTE

		While $target runs (from before pauses, moved dates and rounds per step):
		  - Pauses and moved dates are missing from the clients' history. The rows are safe in
		    app.rollback_history_held; the next deploy/release.sh forward puts them back.
		  - Clients get reminders again on projects that are on hold. Roll forward soon, or tell them.
		  - Projects with rounds per step count their rounds across the whole project.
		  - Emails about pauses, moved dates and late steps that were waiting keep waiting until the
		    next release forward.
		  - A new-project draft of the AI helper does not open if it was made on the newer release.
		  - Import rows held for one of the newer reasons cannot be decided.
		More: deploy/backup/README.md, section 3.
	NOTE
fi
