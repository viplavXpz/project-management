# Starts the local S3-compatible storage (Garage, container xp-test-garage) on localhost:3900
# and initialises it idempotently: single-node layout, the dev key from .env.example, the
# bucket xperienz-dev, and the bucket's CORS (http://localhost:5173-5176, one per parallel browser-test
# worker, and :4173) and lifecycle.
# Dev and tests only; production uses Backblaze B2. Safe to re-run.
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$compose = @("compose", "-f", (Join-Path $root "deploy\docker-compose.dev.yml"))
$bucket = "xperienz-dev"
$keyId = "GK0000000000000000000000de"
$secret = "dededededededededededededededededededededededededededededededede"

function Invoke-Garage {
  # The image has no shell, so every step is one `garage` call through `docker compose exec`.
  # A failing call is an answer here (for example "no such key"), not a script error.
  $ErrorActionPreference = "Continue"
  $out = & docker @compose exec -T garage /garage @args 2>&1
  $script:garageExit = $LASTEXITCODE
  return ($out | Out-String)
}

& docker @compose up -d garage
if ($LASTEXITCODE -ne 0) { Write-Error "docker compose up garage failed"; exit 1 }

$ready = $false
for ($i = 0; $i -lt 30; $i++) {
  $null = Invoke-Garage status
  if ($garageExit -eq 0) { $ready = $true; break }
  Start-Sleep -Seconds 1
}
if (-not $ready) { Write-Error "Garage did not become ready; see: docker logs xp-test-garage"; exit 1 }

# Layout: assign this single node once (a fresh cluster has no roles).
$layout = Invoke-Garage layout show
if ($layout -notmatch "Current cluster layout version: [1-9]") {
  $nodeId = ((Invoke-Garage node id -q).Trim() -split "@")[0]
  $null = Invoke-Garage layout assign -z dc1 -c 1G $nodeId
  if ($garageExit -ne 0) { Write-Error "garage layout assign failed"; exit 1 }
  $null = Invoke-Garage layout apply --version 1
  if ($garageExit -ne 0) { Write-Error "garage layout apply failed"; exit 1 }
}

$null = Invoke-Garage key info $keyId
if ($garageExit -ne 0) {
  $null = Invoke-Garage key import --yes -n xperienz-dev $keyId $secret
  if ($garageExit -ne 0) { Write-Error "garage key import failed"; exit 1 }
}

$null = Invoke-Garage bucket info $bucket
if ($garageExit -ne 0) {
  $null = Invoke-Garage bucket create $bucket
  if ($garageExit -ne 0) { Write-Error "garage bucket create failed"; exit 1 }
}
$null = Invoke-Garage bucket allow --read --write --owner $bucket --key $keyId
if ($garageExit -ne 0) { Write-Error "garage bucket allow failed"; exit 1 }

# CORS and lifecycle go through the S3 API (Garage's CLI has no command for them).
# STORAGE_CORS_ORIGINS (comma-separated, from the environment or .env) adds origins, e.g. the
# https origin of a local stack on this Garage (deploy/docker-compose.local.yml).
Push-Location $root
try {
  & cargo run -q -p storage --example dev_bucket -- http://localhost:5173 http://localhost:5174 http://localhost:5175 http://localhost:5176 http://localhost:4173
  if ($LASTEXITCODE -ne 0) { Write-Error "setting the bucket CORS and lifecycle failed"; exit 1 }
} finally { Pop-Location }

Write-Output "Garage is up on http://localhost:3900 (bucket $bucket, region garage)"
