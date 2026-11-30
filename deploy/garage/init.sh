#!/bin/sh
# Starts and initialises the local S3-compatible storage (Garage, container xp-test-garage) on
# localhost:3900 for Linux/macOS and CI; scripts/dev-storage.ps1 is the Windows equivalent.
# Idempotent: single-node layout, the dev key from .env.example, the bucket xperienz-dev, then
# the bucket's CORS (storage::dev_app_origins: web ports 5173-5176 and 4173 at the browser-test
# E2E_PORT_OFFSETs 0, 200 and 400) and lifecycle. Dev and tests only.
# Run from anywhere: sh deploy/garage/init.sh
set -eu
root="$(cd "$(dirname "$0")/../.." && pwd)"
compose="docker compose -f $root/deploy/docker-compose.dev.yml"
bucket=xperienz-dev
key_id=GK0000000000000000000000de
secret=dededededededededededededededededededededededededededededededede

# The image has no shell, so every step is one `garage` call through `docker compose exec`.
garage() { $compose exec -T garage /garage "$@"; }

$compose up -d garage
i=0
until garage status >/dev/null 2>&1; do
  i=$((i + 1))
  if [ "$i" -ge 30 ]; then echo "Garage did not become ready; see: docker logs xp-test-garage" >&2; exit 1; fi
  sleep 1
done

if ! garage layout show | grep -q "Current cluster layout version: [1-9]"; then
  node_id="$(garage node id -q | cut -d@ -f1)"
  garage layout assign -z dc1 -c 1G "$node_id"
  garage layout apply --version 1
fi

garage key info "$key_id" >/dev/null 2>&1 || garage key import --yes -n xperienz-dev "$key_id" "$secret"
garage bucket info "$bucket" >/dev/null 2>&1 || garage bucket create "$bucket"
garage bucket allow --read --write --owner "$bucket" --key "$key_id"

# CORS and lifecycle go through the S3 API (Garage's CLI has no command for them).
# STORAGE_CORS_ORIGINS (comma-separated, from the environment or .env) adds origins, e.g. the
# https origin of a local stack on this Garage (deploy/docker-compose.local.yml).
cd "$root"
cargo run -q -p storage --example dev_bucket
echo "Garage is up on http://localhost:3900 (bucket $bucket, region garage)"
