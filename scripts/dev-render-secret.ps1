# Writes the dev render service's shared secret (Plan 4 gate S-1) to deploy/.env.render, once:
# a random 32-byte hex value as RENDER_SECRET. worker-dev, worker-test and render in
# deploy/docker-compose.dev.yml read that file; it is git-ignored (`.env.*`) and never committed.
# Safe to re-run: an existing file is kept (pass -Force for a new secret, then recreate the
# containers).
#
#   powershell -File scripts/dev-render-secret.ps1 [-Force]
param([switch]$Force)
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$file = Join-Path $root "deploy\.env.render"
if ((Test-Path $file) -and -not $Force) {
  Write-Host "deploy/.env.render exists (kept)"
  exit 0
}
$bytes = New-Object byte[] 32
[System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$hex = -join ($bytes | ForEach-Object { $_.ToString("x2") })
[System.IO.File]::WriteAllText($file, "RENDER_SECRET=$hex`n")
Write-Host "wrote deploy/.env.render"
