# Checks the production compose file's safety rules for the media workers (Plan 3, Task 8;
# review O-15): resource limits, the scratch volume, no access to the database volume, and a
# `${VAR:?}` guard on every required storage and worker value. Reads only placeholder values
# (never deploy/.env) and starts nothing. Exit 0 = pass, 1 = fail.
#
#   powershell -File scripts/check-compose.ps1        (or: pwsh -File scripts/check-compose.ps1)
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$composeFile = Join-Path $root "deploy\docker-compose.yml"
$workers = @("worker-video", "worker-general")
# Must stop `docker compose` when missing or empty.
$required = @(
  "WORKER_DB_PASSWORD",
  "STORAGE_ENDPOINT", "STORAGE_PUBLIC_ENDPOINT", "STORAGE_REGION", "STORAGE_BUCKET",
  "STORAGE_ACCESS_KEY_ID", "STORAGE_SECRET_ACCESS_KEY"
)
# Every variable the stack needs, with a harmless placeholder.
$placeholders = [ordered]@{
  APP_HOST = "ci.example.com"; POSTGRES_PASSWORD = "x"; APP_DB_PASSWORD = "x"; MIGRATOR_DB_PASSWORD = "x"
  WORKER_DB_PASSWORD = "x"; OTP_HMAC_SECRET = "x"; GOOGLE_CLIENT_ID = "x"; GOOGLE_CLIENT_SECRET = "x"
  GOOGLE_WORKSPACE_DOMAIN = "example.com"; STORAGE_ENDPOINT = "https://s3.example.com"
  STORAGE_PUBLIC_ENDPOINT = "https://s3.example.com"; STORAGE_REGION = "r"; STORAGE_BUCKET = "b"
  STORAGE_ACCESS_KEY_ID = "k"; STORAGE_SECRET_ACCESS_KEY = "s"
}

$failures = New-Object System.Collections.Generic.List[string]
function Add-Failure([string]$m) { $failures.Add($m) }

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("xp-check-compose-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmp | Out-Null

function Invoke-Config([System.Collections.IDictionary]$vars, [string[]]$extra) {
  $envFile = Join-Path $tmp "check.env"
  $lines = foreach ($k in $vars.Keys) { "$k=$($vars[$k])" }
  [System.IO.File]::WriteAllLines($envFile, [string[]]$lines)
  # The variables must come only from the env file: a value exported in this shell would hide a
  # missing guard, so the required ones are cleared for the child process.
  $saved = @{}
  foreach ($k in $placeholders.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k)
    [Environment]::SetEnvironmentVariable($k, $null)
  }
  try {
    $ErrorActionPreference = "Continue"
    $out = & docker compose -f $composeFile --env-file $envFile config @extra 2>&1 | Out-String
    return @{ Exit = $LASTEXITCODE; Out = $out }
  } finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
  }
}

try {
  $full = Invoke-Config $placeholders @("--format", "json")
  if ($full.Exit -ne 0) {
    Add-Failure "docker compose config failed with every variable set:`n$($full.Out)"
  } else {
    $cfg = $full.Out | ConvertFrom-Json
    $names = @($cfg.services.PSObject.Properties.Name)
    foreach ($w in $workers) {
      if ($names -notcontains $w) { Add-Failure "service $w is missing"; continue }
      $s = $cfg.services.$w
      if (-not $s.mem_limit) { Add-Failure "$w has no mem_limit" }
      if (-not $s.memswap_limit -or "$($s.memswap_limit)" -ne "$($s.mem_limit)") {
        Add-Failure "$w memswap_limit must equal mem_limit (no swap)"
      }
      if (-not $s.pids_limit) { Add-Failure "$w has no pids_limit" }
      if ($s.read_only -ne $true) { Add-Failure "$w is not read_only" }
      if (-not $s.cpus) { Add-Failure "$w has no cpus limit" }
      if ($null -eq $s.oom_score_adj -or [int]$s.oom_score_adj -le 0) {
        Add-Failure "$w must have a positive oom_score_adj (killed before the database and the API)"
      }
      if (@($s.cap_drop) -notcontains "ALL") { Add-Failure "$w does not drop all capabilities" }
      if (@($s.security_opt) -notcontains "no-new-privileges:true" -and @($s.security_opt) -notcontains "no-new-privileges") {
        Add-Failure "$w lacks no-new-privileges"
      }
      if (-not $s.logging -or $s.logging.options.'max-size' -ne "10m") { Add-Failure "$w has no log rotation" }
      $vols = @($s.volumes)
      $scratch = $vols | Where-Object { $_.target -eq "/scratch" }
      if (-not $scratch) { Add-Failure "$w has no /scratch volume" }
      foreach ($v in $vols) {
        if ($v.source -eq "pgdata" -or "$($v.source)" -match "pgdata") { Add-Failure "$w mounts the database volume" }
      }
      $envMap = $s.environment
      foreach ($k in @("WORKER_DATABASE_URL", "WORKER_POOL", "SCRATCH_DIR", "STORAGE_ENDPOINT", "STORAGE_PUBLIC_ENDPOINT",
          "STORAGE_REGION", "STORAGE_BUCKET", "STORAGE_ACCESS_KEY_ID", "STORAGE_SECRET_ACCESS_KEY")) {
        if (-not $envMap.$k) { Add-Failure "$w environment lacks $k" }
      }
      if ("$($envMap.WORKER_DATABASE_URL)" -notmatch "^postgres://xp_worker:") {
        Add-Failure "$w must connect as xp_worker"
      }
      if ($s.depends_on.migrate.condition -ne "service_completed_successfully") {
        Add-Failure "$w must wait for migrate to complete"
      }
    }
    # The database volume is the database's alone.
    foreach ($n in $names) {
      if ($n -eq "postgres") { continue }
      foreach ($v in @($cfg.services.$n.volumes)) {
        if ($v.source -eq "pgdata") { Add-Failure "$n mounts pgdata" }
      }
    }
    if ($names -contains "worker-video" -and $cfg.services.'worker-video'.environment.WORKER_POOL -ne "video") {
      Add-Failure "worker-video must run WORKER_POOL=video"
    }
    if ($names -contains "worker-general" -and $cfg.services.'worker-general'.environment.WORKER_POOL -ne "general") {
      Add-Failure "worker-general must run WORKER_POOL=general"
    }
    foreach ($n in @("api")) {
      foreach ($k in @("STORAGE_ENDPOINT", "STORAGE_PUBLIC_ENDPOINT", "STORAGE_BUCKET", "STORAGE_SECRET_ACCESS_KEY")) {
        if ($names -contains $n -and -not $cfg.services.$n.environment.$k) { Add-Failure "$n environment lacks $k" }
      }
    }
    if ($names -contains "web" -and -not $cfg.services.web.environment.STORAGE_ORIGINS) {
      Add-Failure "web environment lacks STORAGE_ORIGINS"
    }
    if ($names -contains "postgres" -and -not $cfg.services.postgres.environment.WORKER_DB_PASSWORD) {
      Add-Failure "postgres lacks WORKER_DB_PASSWORD for initdb-prod/01-roles.sh"
    }
  }

  # Guards: with one required variable missing (and once empty) compose must refuse, naming it.
  foreach ($k in $required) {
    foreach ($mode in @("missing", "empty")) {
      $vars = [ordered]@{}
      foreach ($p in $placeholders.Keys) { if ($p -ne $k) { $vars[$p] = $placeholders[$p] } }
      if ($mode -eq "empty") { $vars[$k] = "" }
      $r = Invoke-Config $vars @("-q")
      if ($r.Exit -eq 0) { Add-Failure "$k ${mode}: docker compose config accepted it (no :? guard)" }
      elseif ($r.Out -notmatch [regex]::Escape($k)) { Add-Failure "$k ${mode}: refused, but the message does not name it" }
    }
  }
} finally {
  Remove-Item -Recurse -Force $tmp
}

if ($failures.Count -gt 0) {
  Write-Host "check-compose: FAIL ($($failures.Count))"
  foreach ($f in $failures) { Write-Host "  - $f" }
  exit 1
}
Write-Host "check-compose: PASS (workers: $($workers -join ', '); guards: $($required.Count) variables)"
exit 0
