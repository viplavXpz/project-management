#!/usr/bin/env bash
# Roll back to an earlier release (Plan 8 H8, D18). Run on the VPS as the deploy user.
#
#   deploy/rollback.sh              back to the previous tag in deploy/releases.log
#   deploy/rollback.sh <tag>        back to that tag (its images must still be on this server or
#                                   in the registry)
#
# The same steps as release.sh without the migration: the old images run on the new schema
# (migrations are expand-contract). It REFUSES when any release after the target is marked
# `contract` in deploy/releases.log (a release-started line counts: the migration may have run
# before the release failed): that release changed the schema in a way the old code cannot use,
# and only a database restore (deploy/backup/restore.sh) can undo it. It also refuses a tag that
# was never released here. After a failed release, `rollback.sh` alone returns to the last good
# release. On success it records the rollback and sets XP_IMAGE_TAG in deploy/.env.
# compose, releases_log and the helpers come from the sourced file.
# shellcheck disable=SC2154,SC2034
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
deploy="${XP_DEPLOY_DIR:-$here}"
# shellcheck source=lib/release-common.sh
. "$here/lib/release-common.sh"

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
	echo "          Restore the database from before it instead: deploy/backup/restore.sh --pitr \"<time before that release>\"" >&2
	echo "          (deploy/backup/README.md, \"Restore\"), then start $target." >&2
	exit 1
fi

check_env
export XP_IMAGE_TAG="$target"
say "rolling back ${failed:-$current} -> $target"
"${compose[@]}" pull api web worker-video worker-general render notifier watchdog || say "pull failed: using the images already on this server"
roll_services
# previous= is what ran before the target was released, so a second rollback goes further back.
target_previous="$(field "$(release_line_of "$target")" previous)"
printf '%s tag=%s previous=%s migrations=%s action=rollback from=%s\n' "$(date -u +%FT%TZ)" "$target" "${target_previous:-none}" "expand" "${failed:-$current}" >>"$releases_log"
persist_tag "$target"
say "rollback to $target done"
