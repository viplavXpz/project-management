# Starts a throwaway Postgres for the Rust and browser tests in Docker, one per agent or worktree,
# so parallel test runs never share a server (sqlx names test databases after the test path, so
# two runs on one server clash). Durability is off: these databases are disposable.
#
#   powershell -File scripts/test-db.ps1 -Port 5550          # start (idempotent) and print the URLs
#   powershell -File scripts/test-db.ps1 -Port 5550 -Stop    # remove it
#
# Then, in the same shell, export the printed variables (they override the repo .env):
#   $env:DATABASE_URL=...; $env:APP_DATABASE_URL=...; $env:MIGRATOR_DATABASE_URL=...
# The dev app keeps using the native Postgres on 5544.
param(
  [Parameter(Mandatory = $true)][int]$Port,
  [switch]$Stop,
  [switch]$Rebuilt  # internal: set on the one automatic rebuild after a failed template migration
)
$name = "xp-test-pg-$Port"
$root = Split-Path $PSScriptRoot -Parent

if ($Stop) {
  docker rm -f $name 2>$null | Out-Null
  Write-Output "removed $name"
  exit 0
}

$running = docker ps --filter "name=^/$name$" --format "{{.Names}}"
if (-not $running) {
  docker rm -f $name 2>$null | Out-Null
  docker run -d --rm --name $name -p "127.0.0.1:${Port}:5432" `
    -e POSTGRES_HOST_AUTH_METHOD=trust `
    postgres:18.7 -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c max_connections=300 | Out-Null
  if ($LASTEXITCODE -ne 0) { Write-Error "docker run failed"; exit 1 }
  $ready = $false
  for ($i = 0; $i -lt 60; $i++) {
    docker exec $name pg_isready -h 127.0.0.1 -U postgres 2>$null | Out-Null
    if ($LASTEXITCODE -eq 0) { $ready = $true; break }
    Start-Sleep -Milliseconds 500
  }
  if (-not $ready) { Write-Error "$name did not become ready"; exit 1 }
  Get-Content (Join-Path $root "deploy/initdb/01-roles.sql") -Raw |
    docker exec -i $name psql -q -v ON_ERROR_STOP=1 -U postgres | Out-Null
  if ($LASTEXITCODE -ne 0) { Write-Error "loading roles failed"; exit 1 }
}
# Roles added after a container was created (idempotent; Plan 7's xp_notifier).
Get-Content (Join-Path $root "deploy/roles/add-notifier-role.sql") -Raw |
  docker exec -i $name psql -q -v ON_ERROR_STOP=1 -v dev=1 -U postgres | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Error "adding role xp_notifier failed"; exit 1 }
# Plan 8 H7's watchdog role.
Get-Content (Join-Path $root "deploy/roles/add-ops-role.sql") -Raw |
  docker exec -i $name psql -q -v ON_ERROR_STOP=1 -v dev=1 -U postgres | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Error "adding role xp_ops failed"; exit 1 }

# Migrate template1: Postgres copies it for every CREATE DATABASE, so each #[sqlx::test] database
# starts with the schema and the `_sqlx_migrations` record already in place, and sqlx applies only
# migrations newer than the template (~0.1 s per test instead of ~0.4 s for all of them).
# Re-running this script brings the template up to date; it is safe while no test run is creating
# databases. A changed (not added) migration fails the checksum check: the container is rebuilt.
$env:MIGRATOR_DATABASE_URL = "postgres://xp_migrator:xp_migrator_dev@127.0.0.1:$Port/template1"
docker exec $name psql -q -U postgres -c "alter database template1 owner to xp_migrator" | Out-Null
Push-Location $root
cargo run -q -p api --bin migrate | Out-Null
$migrated = $LASTEXITCODE -eq 0
Pop-Location
if (-not $migrated) {
  if ($Rebuilt) { Write-Error "migrating template1 failed"; exit 1 }
  Write-Output "template1 is out of date with the migrations; rebuilding $name"
  docker rm -f $name 2>$null | Out-Null
  & $PSCommandPath -Port $Port -Rebuilt
  exit $LASTEXITCODE
}

Write-Output "DATABASE_URL=postgres://xp_migrator:xp_migrator_dev@127.0.0.1:$Port/xperienz"
Write-Output "MIGRATOR_DATABASE_URL=postgres://xp_migrator:xp_migrator_dev@127.0.0.1:$Port/xperienz"
Write-Output "APP_DATABASE_URL=postgres://xp_app:xp_app_dev@127.0.0.1:$Port/xperienz"
