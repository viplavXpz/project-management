#!/usr/bin/env bash
# Roll back to an earlier release (Plan 8 H8, D18). Run on the VPS as the deploy user.
#
#   deploy/rollback.sh              back to the previous tag in deploy/releases.log
#   deploy/rollback.sh <tag>        back to that tag (its images must still be on this server or
#                                   in the registry)
#
# The same steps as release.sh without the migration: the old images run on the new schema
# (migrations are expand-contract). It REFUSES when the release being rolled back is marked
# `contract` in deploy/releases.log: that release changed the schema in a way the old code cannot
# use, and only a database restore (deploy/backup/restore.sh) can undo it.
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
[[ -n "$last" ]] || { echo "rollback: deploy/releases.log is empty: nothing to roll back" >&2; exit 1; }
current="$(field "$last" tag)"
previous="$(field "$last" previous)"
mig="$(field "$last" migrations)"
target="${want:-$previous}"
if [[ -z "$target" || "$target" == "none" ]]; then
	echo "rollback: there is no previous release to go back to" >&2
	exit 1
fi
[[ "$target" =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$ ]] || { echo "rollback: bad tag" >&2; exit 64; }
if [[ "$mig" == "contract" ]]; then
	echo "rollback: release $current contains a contract migration; the previous code cannot run on the new schema." >&2
	echo "          Restore the database from before it instead: deploy/backup/restore.sh --pitr \"<time before the release>\"" >&2
	echo "          (deploy/backup/README.md, \"Restore\"), then start $target." >&2
	exit 1
fi

check_env
export XP_IMAGE_TAG="$target"
say "rolling back $current -> $target"
"${compose[@]}" pull api web worker-video worker-general render || say "pull failed: using the images already on this server"
roll_services
printf '%s tag=%s previous=%s migrations=%s action=rollback\n' "$(date -u +%FT%TZ)" "$target" "$current" "expand" >>"$releases_log"
say "rollback to $target done"
