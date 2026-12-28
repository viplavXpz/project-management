#!/usr/bin/env bash
# Release a tagged build to this server (Plan 8 H8, D18). Run on the VPS as the deploy user.
#
#   deploy/release.sh <tag>              pull xperienz-{api,web,worker,render}:<tag> from XP_REGISTRY
#                                        (images are built elsewhere, in CI; never on this server)
#   deploy/release.sh <tag> --build      refused: a Rust and Node build would starve the site on a
#                                        2 vCPU / 8 GB server. XP_ALLOW_SERVER_BUILD=1 overrides it
#                                        for a rehearsal on a bigger machine.
#   deploy/release.sh <tag> --contract   the release contains a "contract" migration (drops or
#                                        renames something the previous release still uses): it is
#                                        recorded, and rollback.sh then refuses to roll it back
#
# <tag> is the image tag CI published: the commit SHA (or `main`). The steps, in order:
#   1. refuse unless deploy/.env is accepted by compose and holds real secrets, and unless the
#      pinned Caddy accepts deploy/Caddyfile (`caddy validate`; nothing running is touched);
#   2. start postgres if it is not running (the first deploy on an empty server) and wait for it;
#   3. a local database dump (deploy/backup/backup.sh --local-only); when the last line of
#      deploy/releases.log is `action=release-started` (a release that stopped part way, being run
#      again) with --no-prune, so the dump taken before any data moved is never pruned by re-runs;
#   4. pull (or build) the images;
#   5. stop the notifier (an old one would drop the messages of events it does not know; they wait
#      for the new one), then record `action=release-started` (with the migration mode) in deploy/releases.log, then run
#      the migrations; on failure NOTHING running is touched and the old
#      notifier starts again. A migration waits at most 3 s for a lock (lock_timeout); one that
#      did not get it, or that Postgres cancelled to break a deadlock (exit 75), is run again, up to 3 times, 10 s apart;
#   6. replace api, wait until healthy; put back the history rows a rollback over migration 0128 set
#      aside (lib/delay-history.sh), if there are any; then, still right after the new api, run the
#      data fixes again for what the old api wrote during the deploy (sql/retag-bulk-entries.sql:
#      tag its bulk status changes; sql/confirm-meetings.sql: confirm its bookings;
#      sql/b20-call-backs.sql: move its never-reached Call backs back to No response;
#      sql/meeting-scheduled.sql: 0149's Meeting scheduled clean-up for its leads;
#      sql/ms-overdue-next-actions.sql: the overdue next actions 0149 skipped). A failure
#      there warns and the release goes on. Then the notifier, web, the workers, render and watchdog;
#   7. recreate Caddy when the Caddyfile it runs is not deploy/Caddyfile (a single-file mount
#      keeps the old file after `git pull`), then check https://$APP_HOST/api/health/ready through it;
#   8. record `action=release` in deploy/releases.log, and XP_IMAGE_TAG=<tag> and
#      XP_MIGRATE_DB_AHEAD=0 in deploy/.env (the release this server runs: restore.sh, drill.sh and
#      `xp up -d` use it). After a failure once the migration has started (also a migration that
#      failed part way) it writes XP_MIGRATE_DB_AHEAD=1: the database may then be ahead of the
#      release in deploy/.env;
#   9. remove the images of every older release: only this one and the previous one stay (disk).
# Migrations follow the expand-contract rule, so the previous release keeps working on the new
# schema and a rollback never needs a database restore (docs/operations/deploy.md).
# compose, releases_log and the helpers come from the sourced file.
# shellcheck disable=SC2154
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="${XP_DEPLOY_DIR:-$here}"
# shellcheck source=lib/release-common.sh
. "$here/lib/release-common.sh"
# shellcheck source=lib/delay-history.sh
. "$here/lib/delay-history.sh"

tag=""
build=false
contract=false
for a in "$@"; do
	case "$a" in
	--build) build=true ;;
	--contract) contract=true ;;
	-h | --help)
		sed -n '2,/^set -euo/p' "$0" | sed -e '/^set -euo/d' -e 's/^# \{0,1\}//'
		exit 0
		;;
	-*)
		echo "unknown flag: $a" >&2
		exit 64
		;;
	*)
		[[ -z "$tag" ]] || { echo "one tag only" >&2; exit 64; }
		tag="$a"
		;;
	esac
done
[[ "$tag" =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$ ]] || { echo "usage: $0 <tag> [--contract]" >&2; exit 64; }
if $build && [[ "${XP_ALLOW_SERVER_BUILD:-0}" != 1 ]]; then
	echo "release: --build is off. Images are built in CI and pulled here; building on this server would starve the site (2 vCPU, 8 GB)." >&2
	echo "         Publish the images (the publish job on main) and run: deploy/release.sh <tag>" >&2
	exit 64
fi

check_env
validate_caddyfile

previous="$(field "$(last_release)" tag)"
# The same tag released again is not its own previous release: the rollback target and the
# images kept for it are the last DIFFERENT release.
if [[ "$previous" == "$tag" ]]; then previous="$(last_other_release "$tag")"; fi
previous="${previous:-none}"
export XP_IMAGE_TAG="$tag"
# Round 2, 6.4: this release's own migrate runs strict (it must know every applied migration),
# whatever a rollback left in deploy/.env; the shell's value wins over the file's.
export XP_MIGRATE_DB_AHEAD=0
app_services=(api web worker-video worker-general render notifier watchdog)

stage="before the migration"
notifier_id=""
on_exit() {
	local status=$?
	if [[ $status -ne 0 ]]; then
		echo "release $tag FAILED (exit $status) $stage." >&2
		if [[ "$stage" != "before the migration" && "$stage" != "(finished)" ]]; then
			# deploy/.env still names the previous release, and the database is (or, after a migration
			# that failed part way, may be) ahead of it.
			persist_db_ahead 1 || true
		fi
		if [[ "$stage" == "after the migration" && "$previous" != "none" ]]; then
			echo "The database is already migrated; the previous release works on it (expand-contract)." >&2
			echo "Roll back with:  deploy/rollback.sh $previous" >&2
			echo "Messages wait until the notifier runs again (the rollback or the next release starts it)." >&2
		elif [[ "$stage" == "before the migration" || "$stage" == "during the migration" ]]; then
			# The container that was stopped, with the release it had. Not `compose start`: that wants a
			# migrate container too, which no release leaves behind.
			if [[ -n "$notifier_id" ]]; then
				"$docker_bin" start "$notifier_id" >/dev/null ||
					echo "The notifier did not start again, so no messages go out. Type:  docker start $notifier_id" >&2
			fi
			echo "Nothing running was touched." >&2
			if [[ "$stage" == "during the migration" ]]; then
				echo "Some of this release's migrations may have been applied." >&2
				echo "Start single services with \`--no-deps\`; fix the cause and run the release again." >&2
			fi
		fi
	fi
}
trap on_exit EXIT

say "release $tag (previous: $previous)"

# First start of an empty server: the database must be up before the dump and the migration.
# (Its first start creates the roles and the empty xperienz database.)
if [[ -z "$("${compose[@]}" ps -q postgres 2>/dev/null)" ]]; then
	say "postgres is not running: starting it (first deploy)"
	"${compose[@]}" up -d postgres
	wait_healthy postgres
fi
# A database that was never migrated (the first release) holds nothing worth a dump: skip it
# instead of dumping an empty database and counting that as a backup (OPS-11).
has_app="$("${compose[@]}" exec -T postgres psql -U postgres -d xperienz -qtA 	-c "select to_regnamespace('app') is not null" </dev/null 2>/dev/null | tr -d '[:space:]')" || has_app=""
if [[ "$has_app" == f ]]; then
	say "the database is empty (first release): no pre-release dump"
else
	# Round 7, 7.3: backup.sh keeps the three newest local dumps. A release that stopped after its
	# migration started and is run again (the log still ends `release-started`) would prune, by
	# its third re-run, the only dump from before the data moved: keep them all until one succeeds.
	dump_flags=(--local-only)
	if [[ "$(field "$(last_line)" action)" == release-started ]]; then
		say "the last release did not finish: this dump keeps every older one"
		dump_flags+=(--no-prune)
	fi
	"$deploy/backup/backup.sh" "${dump_flags[@]}"
fi

if $build; then
	"${compose[@]}" build "${app_services[@]}"
else
	"${compose[@]}" pull "${app_services[@]}"
fi

mig="expand"
$contract && mig="contract"
# On record before the schema changes: a contract migration that runs and then fails still
# stops rollback.sh (fix round C-2).
printf '%s tag=%s previous=%s migrations=%s action=release-started\n' "$(date -u +%FT%TZ)" "$tag" "$previous" "$mig" >>"$releases_log"
if has_service notifier; then notifier_id="$("${compose[@]}" ps -q notifier 2>/dev/null | head -n 1)" || notifier_id=""; fi
if [[ -n "$notifier_id" ]]; then "${compose[@]}" stop notifier; fi
# The migrate service uses the new api image; --no-deps leaves the database container alone.
# Round 2, 6.5: exit 75 is a lock the migration did not get within its 3 s (or, round 4, 9.4, a
# deadlock Postgres broke by cancelling it); that migration was
# rolled back whole, so running it again is safe.
migrate_try=1
stage="during the migration"
until "${compose[@]}" run --rm --no-deps migrate; do
	migrate_status=$?
	if ((migrate_status != 75 || migrate_try >= 3)); then exit "$migrate_status"; fi
	say "a migration waited too long for a lock, or hit a deadlock (a long query held it); trying again ($migrate_try of 3 failed)"
	sleep "${XP_MIGRATE_RETRY_SECS:-10}"
	migrate_try=$((migrate_try + 1))
done
stage="after the migration"

# A rollback over 0128 set history rows aside. This release knows them: a release without 0128
# would have failed at the migrate step (sqlx refuses a database that is ahead of it). After the api,
# which then can show them, and before the notifier, which then sends the emails that waited.
# Round 4, 9.2: the old api served between the migration and its replacement. What it wrote then
# misses what this release's migrations backfilled: its bulk status changes carry no `bulk` mark
# (0144, part 1), its bookings no `confirmed_at` (0146), and its "Call back on…" still makes a
# never-reached lead a Call back (0144, part 2b, B20). Run here, right after the new api is
# healthy, so a later failure (a service that does not come up, the Caddy check) cannot skip them.
# rollback.sh runs the same files. A failure warns: it does not fail a release that is serving.
# run_backfill <task> <file in deploy/sql> <what is left undone>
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
run_backfills() {
	run_backfill retag-bulk retag-bulk-entries.sql "the bulk status changes made during the release are not tagged yet and count as calls."
	run_backfill confirm-meetings confirm-meetings.sql "the meetings booked during the release are not confirmed yet: their reminders stop and Move refuses them."
	run_backfill b20-call-backs b20-call-backs.sql "the never-reached leads the old api made Call backs during the release are not back at No response yet: they never park."
	# B22 (owner: yes): 0149's clean-up again, for the Meeting scheduled leads the old api wrote.
	run_backfill meeting-scheduled meeting-scheduled.sql "the Meeting scheduled leads the old api changed during the release are not cleaned up yet: an old next action can keep them at the top of Priority."
	# 28 Dec: the overdue next actions 0149 skipped (dated after the move into MS), after 0149's own.
	run_backfill ms-overdue ms-overdue-next-actions.sql "the Meeting scheduled leads with a booked meeting ahead still carry an overdue next action from before the move: they stay at the top of Priority."
}

after_api_roll() {
	if delay_history_is_held; then
		say "putting back the history rows that the rollback set aside"
		delay_history put-back || {
			echo "WARNING: the history rows that the rollback set aside are not back yet. Clients do not see their pauses and moved dates." >&2
			echo "         Nothing is lost (app.rollback_history_held). Run it by hand: deploy/backup/README.md, section 3." >&2
		}
	fi
	run_backfills
}

roll_services

printf '%s tag=%s previous=%s migrations=%s action=release\n' "$(date -u +%FT%TZ)" "$tag" "$previous" "$mig" >>"$releases_log"
persist_tag "$tag"
persist_db_ahead 0
stage="(finished)"
prune_old_images "$tag" "$(last_other_release "$tag")"
say "release $tag done"
# Round 2, 6.6: what a lost server needs to come back on this release (deploy/backup/README.md,
# "Server lost").
cat <<NOTE
Two owner steps for this release (deploy/backup/README.md, "Server lost"):
  - save deploy/.env again in the team password manager (XP_IMAGE_TAG=$tag is in it now);
  - GitHub > Actions > ghcr-cleanup > Run workflow with live_tag=$tag (keeps these images in the
    registry as :live, whatever the clean-up removes).
NOTE
