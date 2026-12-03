#!/usr/bin/env bash
# Builds the five production images from this checkout, ONE AT A TIME (the machine is shared),
# under their own names (xperienz-load/xperienz-*:load): nothing of the real stack or the demo
# is touched. The build cache is reused.  Usage: deploy/load/build-images.sh [postgres web render worker api]
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -n "${DOCKER_HOST:-}${DOCKER_CONTEXT:-}" ]; then echo "DOCKER_HOST or DOCKER_CONTEXT is set: unset it first" >&2; exit 1; fi
want=("$@"); [ ${#want[@]} -eq 0 ] && want=(postgres web render worker api)
for n in "${want[@]}"; do
  case "$n" in
    postgres) ctx=deploy; file=deploy/postgres.Dockerfile ;;
    web) ctx=.; file=deploy/web.Dockerfile ;;
    render) ctx=.; file=deploy/render.Dockerfile ;;
    worker) ctx=.; file=deploy/worker.Dockerfile ;;
    api) ctx=.; file=deploy/api.Dockerfile ;;
    *) echo "unknown image $n" >&2; exit 2 ;;
  esac
  s=$(date +%s)
  docker build -f "$file" -t "xperienz-load/xperienz-$n:load" "$ctx"
  echo "xperienz-$n built in $(( $(date +%s) - s )) s"
done
