# Checks the production compose file's safety rules for the media workers (Plan 3, Task 8;
# review O-15): resource limits, the scratch volume, no access to the database volume, and a
# `${VAR:?}` guard on every required storage and worker value. Reads only placeholder values
# (never deploy/.env) and starts nothing. Exit 0 = pass, 1 = fail.
#
#   powershell -File scripts/check-compose.ps1        (or: pwsh -File scripts/check-compose.ps1)
#   pwsh -File scripts/check-compose.ps1 -EmitEnv <path>   writes the placeholder env file and stops
#                                                          (CI validates the compose file with it)
param([string]$EmitEnv = "")
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$composeFile = Join-Path $root "deploy\docker-compose.yml"
$workers = @("worker-video", "worker-general")
# Must stop `docker compose` when missing or empty.
$required = @(
  "WORKER_DB_PASSWORD", "NOTIFIER_DB_PASSWORD", "WATCHDOG_DB_PASSWORD", "NOTIFY_UNSUBSCRIBE_SECRET",
  "STORAGE_ENDPOINT", "STORAGE_PUBLIC_ENDPOINT", "STORAGE_REGION", "STORAGE_BUCKET",
  "STORAGE_ACCESS_KEY_ID", "STORAGE_SECRET_ACCESS_KEY", "RENDER_SECRET",
  # Plan 8 H8: the WAL-G backup target and key. (ACME_EMAIL is checked below instead: it may be
  # empty for localhost only, and Caddy's start command refuses an empty one for any other host.)
  "BACKUP_S3_ENDPOINT", "BACKUP_S3_BUCKET", "BACKUP_S3_ACCESS_KEY_ID",
  "BACKUP_S3_SECRET_ACCESS_KEY", "WALG_LIBSODIUM_KEY"
)
# Every variable the stack needs, with a harmless placeholder.
$placeholders = [ordered]@{
  APP_HOST = "ci.example.com"; POSTGRES_PASSWORD = "x"; APP_DB_PASSWORD = "x"; MIGRATOR_DB_PASSWORD = "x"
  WORKER_DB_PASSWORD = "x"; NOTIFIER_DB_PASSWORD = "x"; WATCHDOG_DB_PASSWORD = "x"; OTP_HMAC_SECRET = "x"; NOTIFY_UNSUBSCRIBE_SECRET = "x"; GOOGLE_CLIENT_ID = "x"; GOOGLE_CLIENT_SECRET = "x"
  GOOGLE_WORKSPACE_DOMAIN = "example.com"; STORAGE_ENDPOINT = "https://s3.example.com"
  STORAGE_PUBLIC_ENDPOINT = "https://s3.example.com"; STORAGE_REGION = "r"; STORAGE_BUCKET = "b"
  STORAGE_ACCESS_KEY_ID = "k"; STORAGE_SECRET_ACCESS_KEY = "s"; RENDER_SECRET = "r"
  ACME_EMAIL = "ops@example.com"; BACKUP_S3_ENDPOINT = "https://s3.backup.example.com"; BACKUP_S3_BUCKET = "bk"
  BACKUP_S3_ACCESS_KEY_ID = "bk"; BACKUP_S3_SECRET_ACCESS_KEY = "bs"; WALG_LIBSODIUM_KEY = ("a" * 64)
}

if ($EmitEnv) {
  [System.IO.File]::WriteAllLines($EmitEnv, [string[]]@(foreach ($k in $placeholders.Keys) { "$k=$($placeholders[$k])" }))
  Write-Host "check-compose: wrote $($placeholders.Count) placeholder variables to $EmitEnv"
  exit 0
}

$failures = New-Object System.Collections.Generic.List[string]
function Add-Failure([string]$m) { $failures.Add($m) }

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("xp-check-compose-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmp | Out-Null

function Invoke-Config([System.Collections.IDictionary]$vars, [string[]]$extra, [string[]]$files = @($composeFile)) {
  $fileArgs = @(foreach ($f in $files) { "-f"; $f })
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
    if ($PSVersionTable.PSEdition -eq "Core" -and -not $IsWindows) {
      # .NET on Linux/macOS passes a variable set to $null on as an EMPTY value, which compose
      # prefers over the env file; `env -u` really removes them.
      $unset = foreach ($k in $placeholders.Keys) { "-u"; $k }
      $out = & env @unset docker compose @fileArgs --env-file $envFile config @extra 2>&1 | Out-String
    } else {
      $out = & docker compose @fileArgs --env-file $envFile config @extra 2>&1 | Out-String
    }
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
    if ($names -contains "postgres" -and -not $cfg.services.postgres.environment.NOTIFIER_DB_PASSWORD) {
      Add-Failure "postgres lacks NOTIFIER_DB_PASSWORD for initdb-prod/01-roles.sh"
    }

    # Plan 8 H7: the watchdog -------------------------------------------------------------------
    if ($names -contains "postgres" -and -not $cfg.services.postgres.environment.WATCHDOG_DB_PASSWORD) {
      Add-Failure "postgres lacks WATCHDOG_DB_PASSWORD for initdb-prod/01-roles.sh"
    }
    if ($names -notcontains "watchdog") { Add-Failure "service watchdog is missing" }
    else {
      $wd = $cfg.services.watchdog
      if ($wd.ports) { Add-Failure "watchdog publishes ports" }
      if ($wd.read_only -ne $true) { Add-Failure "watchdog is not read_only" }
      if (@($wd.cap_drop) -notcontains "ALL") { Add-Failure "watchdog does not drop all capabilities" }
      if (@($wd.security_opt) -notcontains "no-new-privileges:true" -and @($wd.security_opt) -notcontains "no-new-privileges") {
        Add-Failure "watchdog lacks no-new-privileges"
      }
      if (-not $wd.mem_limit) { Add-Failure "watchdog has no mem_limit" }
      if (-not $wd.logging -or $wd.logging.options.'max-size' -ne "10m") { Add-Failure "watchdog has no log rotation" }
      if ("$($wd.environment.WATCHDOG_DATABASE_URL)" -notmatch "^postgres://xp_ops:") { Add-Failure "watchdog must connect as xp_ops" }
      foreach ($k in @("WATCHDOG_DATABASE_URL", "APP_ORIGIN", "WATCHDOG_API_URL", "WATCHDOG_WEB_URL", "WATCHDOG_TLS_ADDR", "ALERT_FALLBACK_EMAIL")) {
        if (-not ($wd.environment.PSObject.Properties.Name -contains $k)) { Add-Failure "watchdog environment lacks $k" }
      }
      # Its own network is the default one: never the render network, no volumes at all (it must
      # not see the database files or the scratch disks).
      if (@($wd.networks.PSObject.Properties.Name) -contains "render") { Add-Failure "watchdog is on the render network" }
      if ($wd.volumes) { Add-Failure "watchdog mounts volumes" }
      # It must start without the API (it is what notices the API is down): Postgres only.
      $deps = @($wd.depends_on.PSObject.Properties.Name)
      if (($deps -join ",") -ne "postgres") { Add-Failure "watchdog must depend on postgres only (has: $($deps -join ', '))" }
      if (-not $wd.healthcheck) { Add-Failure "watchdog has no health check" }
    }
    # One name per alert setting, everywhere (cross-plan ruling 4): the stale spellings of the
    # plan's first draft must not come back into the stack's files or the operator's documents.
    $stale = @("ALERT_EMAIL_TO", "ALERT_WHATSAPP_TO", "WHATSAPP_ALERT_TEMPLATE", "xp_ops_alert")
    $scanFiles = @((Join-Path $root "deploy\.env.example"), $composeFile) + @(Get-ChildItem -LiteralPath (Join-Path $root "docs\operations") -Filter *.md | ForEach-Object { $_.FullName })
    foreach ($f in $scanFiles) {
      $text = Get-Content -Raw -LiteralPath $f
      foreach ($s in $stale) {
        if ($text -match [regex]::Escape($s)) { Add-Failure "$([System.IO.Path]::GetFileName($f)) mentions $s (the alert settings are ALERT_FALLBACK_EMAIL and the notifier's; template xp_admin_alert)" }
      }
    }
    $envExample = Get-Content -Raw -LiteralPath (Join-Path $root "deploy\.env.example")
    foreach ($k in @("ALERT_FALLBACK_EMAIL", "WATCHDOG_DB_PASSWORD", "WATCHDOG_HEARTBEAT_URL")) {
      if ($envExample -notmatch ('(?m)^#?\s*' + $k + '=')) { Add-Failure ".env.example does not list $k" }
    }

    # Plan 8 H8 ------------------------------------------------------------------------------
    # Images: every application image comes from the registry variable with a tag variable, so a
    # release can pull a tagged build (release.sh); the database image has its own tag.
    $composeText = Get-Content -Raw -LiteralPath $composeFile
    foreach ($img in @("api", "web", "worker", "render")) {
      if ($composeText -notmatch ('image:\s*\$\{XP_REGISTRY:-\}xperienz-' + $img + ':\$\{XP_IMAGE_TAG:-latest\}')) {
        Add-Failure "image xperienz-${img} must be image: `${XP_REGISTRY:-}xperienz-${img}:`${XP_IMAGE_TAG:-latest}"
      }
    }
    if ($composeText -notmatch 'image:\s*\$\{XP_REGISTRY:-\}xperienz-postgres:\$\{XP_POSTGRES_TAG:-latest\}') {
      Add-Failure "postgres must be image: `${XP_REGISTRY:-}xperienz-postgres:`${XP_POSTGRES_TAG:-latest}"
    }
    if ($composeText -match '(?m)^\s*image:\s*(postgres|caddy):[^@\s]*\s*$') {
      Add-Failure "an upstream image is not pinned by digest (image: name:tag@sha256:...)"
    }
    # Postgres: built from the WAL-G image, continuous archiving on, the WAL-G key and target guarded.
    if ($names -contains "postgres") {
      $pg = $cfg.services.postgres
      if (-not $pg.build -or "$($pg.build.dockerfile)" -ne "postgres.Dockerfile") { Add-Failure "postgres is not built from deploy/postgres.Dockerfile" }
      foreach ($k in @("WALG_S3_PREFIX", "WALG_LIBSODIUM_KEY", "AWS_ENDPOINT", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY")) {
        if (-not $pg.environment.$k) { Add-Failure "postgres environment lacks $k (WAL-G)" }
      }
      if ($pg.command -and ("$($pg.command)" -match "archive_mode|archive_command")) {
        Add-Failure "postgres overrides the archive settings on its command line (they live in deploy/postgres/conf.d/archive.conf)"
      }
      $archive = Get-Content -Raw -LiteralPath (Join-Path $root "deploy\postgres\conf.d\archive.conf")
      if ($archive -notmatch '(?m)^\s*archive_mode\s*=\s*on' -or $archive -notmatch '(?m)^\s*archive_command\s*=.*wal-push' -or
          $archive -notmatch '(?m)^\s*archive_timeout\s*=\s*300') {
        Add-Failure "deploy/postgres/conf.d/archive.conf must set archive_mode = on, a wal-push archive_command and archive_timeout = 300"
      }
      $hard = Get-Content -Raw -LiteralPath (Join-Path $root "deploy\postgres\conf.d\hardening.conf")
      foreach ($setting in @("log_error_verbosity = terse", "log_min_error_statement = panic", "log_statement = 'none'")) {
        if ($hard -notmatch [regex]::Escape($setting)) { Add-Failure "deploy/postgres/conf.d/hardening.conf lacks $setting" }
      }
    }
    # Only Caddy publishes ports (Docker publishes around ufw): 80/tcp, 443/tcp and 443/udp, nothing else.
    foreach ($n in $names) {
      if ($n -eq "caddy") { continue }
      if ($cfg.services.$n.ports) { Add-Failure "only_caddy_publishes_ports: $n publishes ports" }
    }
    if ($names -contains "caddy") {
      $published = @($cfg.services.caddy.ports | ForEach-Object { "$($_.published)/$($_.protocol)" } | Sort-Object)
      if (($published -join ",") -ne "443/tcp,443/udp,80/tcp") { Add-Failure "caddy must publish exactly 80/tcp, 443/tcp and 443/udp (has: $($published -join ', '))" }
      foreach ($k in @("APP_HOST", "ACME_EMAIL", "ACME_CA")) {
        if (-not $cfg.services.caddy.environment.$k) { Add-Failure "caddy environment lacks $k" }
      }
      $caddyCommand = ($cfg.services.caddy.command -join " ")
      if ($caddyCommand -notmatch 'ACME_EMAIL is required') { Add-Failure "caddy's start command must refuse an empty ACME_EMAIL for a host that is not localhost" }
      $caddyfile = Get-Content -Raw -LiteralPath (Join-Path $root "deploy\Caddyfile")
      if ($caddyfile -notmatch 'email\s+\{\$ACME_EMAIL\}') { Add-Failure "Caddyfile lacks the global 'email {`$ACME_EMAIL}'" }
      if (([regex]::Matches($caddyfile, 'lb_try_duration\s+30s')).Count -lt 2 -or ([regex]::Matches($caddyfile, 'lb_try_interval\s+250ms')).Count -lt 2) {
        Add-Failure "both reverse_proxy blocks need lb_try_duration 30s and lb_try_interval 250ms"
      }
    }

    # The render service (Plan 4 gate S-1): headless Chromium on a network of its own that is
    # internal (no internet, no Postgres), shared with worker-general only; it mounts only the
    # render scratch volume (never the workers' scratch with the video originals), read-only;
    # and requests carry a shared secret both sides read from the environment.
    if ($names -notcontains "render") { Add-Failure "service render is missing" }
    else {
      $r = $cfg.services.render
      $renderNets = @($r.networks.PSObject.Properties.Name)
      if ($renderNets.Count -ne 1) { Add-Failure "render must be on exactly one network (has: $($renderNets -join ', '))" }
      foreach ($net in $renderNets) {
        if ($cfg.networks.$net.internal -ne $true) { Add-Failure "render network $net is not internal: true" }
        foreach ($n in $names) {
          if ($n -eq "render" -or $n -eq "worker-general") { continue }
          if (@($cfg.services.$n.networks.PSObject.Properties.Name) -contains $net) {
            Add-Failure "$n shares the render network $net (only worker-general may)"
          }
        }
        if (@($cfg.services.'worker-general'.networks.PSObject.Properties.Name) -notcontains $net) {
          Add-Failure "worker-general is not on the render network $net"
        }
      }
      if ($r.ports) { Add-Failure "render publishes ports" }
      $rv = @($r.volumes)
      if ($rv.Count -ne 1) { Add-Failure "render must mount exactly one volume (the render scratch)" }
      foreach ($v in $rv) {
        if ($v.target -ne "/render-scratch") { Add-Failure "render mounts $($v.target) (only /render-scratch)" }
        if ($v.read_only -ne $true) { Add-Failure "render mounts $($v.target) writable" }
        if ("$($v.source)" -match "worker_scratch" -or "$($v.source)" -match "scratch$" -and "$($v.source)" -notmatch "render") {
          Add-Failure "render mounts the workers' scratch ($($v.source))"
        }
      }
      if ("$($r.environment.SCRATCH_ROOT)" -ne "/render-scratch") { Add-Failure "render SCRATCH_ROOT must be /render-scratch" }
      if (-not $r.environment.RENDER_SECRET) { Add-Failure "render environment lacks RENDER_SECRET" }
      $g = $cfg.services.'worker-general'
      if (-not $g.environment.RENDER_SECRET) { Add-Failure "worker-general environment lacks RENDER_SECRET" }
      if ("$($g.environment.RENDER_SCRATCH_DIR)" -ne "/render-scratch") { Add-Failure "worker-general RENDER_SCRATCH_DIR must be /render-scratch" }
      $gRender = @($g.volumes) | Where-Object { $_.target -eq "/render-scratch" }
      if (-not $gRender) { Add-Failure "worker-general does not mount the render scratch at /render-scratch" }
      $video = $cfg.services.'worker-video'
      if (@($video.volumes) | Where-Object { $_.target -eq "/render-scratch" }) { Add-Failure "worker-video mounts the render scratch" }
    }

    # Small server (one machine with 2 vCPU, 8 GB RAM and an 80 GB SSD; small-server plan S3).
    # Memory: every long-running container has a ceiling and no swap, and the ceilings together are
    # at most 7.2 GiB (the plan's own values add up to 6976 MiB), so nobody raises one unnoticed.
    $ceiling = [long](7.2 * 1GB)
    $sum = [long]0
    foreach ($n in $names) {
      $sv = $cfg.services.$n
      if ("$($sv.restart)" -eq "no") { continue }   # one-shot (migrate): runs before the rest
      if (-not $sv.mem_limit) { Add-Failure "$n has no mem_limit (small server: every container has a ceiling)"; continue }
      $sum += [long]$sv.mem_limit
      if ("$($sv.memswap_limit)" -ne "$($sv.mem_limit)") { Add-Failure "$n memswap_limit must equal mem_limit (containers keep no swap)" }
    }
    if ($sum -gt $ceiling) {
      Add-Failure ("memory ceilings add up to {0:N0} MiB; at most 7.2 GiB ({1:N0} MiB) is allowed on the 8 GB server" -f ($sum / 1MB), ($ceiling / 1MB))
    }
    $expectedMem = @{ postgres = 1280; api = 512; web = 512; "worker-video" = 1536; "worker-general" = 1536; render = 1024; notifier = 192; watchdog = 128; caddy = 256 }
    foreach ($n in $expectedMem.Keys) {
      if ($names -contains $n -and [long]$cfg.services.$n.mem_limit -ne ([long]$expectedMem[$n] * 1MB)) {
        Add-Failure "$n default memory is not $($expectedMem[$n]) MiB (small-server plan)"
      }
    }
    # CPU priority: the site first, media last.
    $expectedShares = @{ postgres = 1024; api = 1024; caddy = 1024; web = 1024; notifier = 512; watchdog = 512; "worker-video" = 64; "worker-general" = 64; render = 64 }
    foreach ($n in $expectedShares.Keys) {
      if ($names -contains $n -and [int]$cfg.services.$n.cpu_shares -ne $expectedShares[$n]) {
        Add-Failure "$n cpu_shares must be $($expectedShares[$n])"
      }
    }
    foreach ($n in @("worker-video", "worker-general", "render")) {
      $sv = $cfg.services.$n
      if ([double]$sv.cpus -gt 1) { Add-Failure "$n may use at most 1 CPU (has $($sv.cpus))" }
      if ($sv.blkio_config) { Add-Failure "$n must not set blkio_config in docker-compose.yml (a kernel without io.weight would refuse to start it): the disk weight belongs in docker-compose.ioweight.yml" }
    }
    foreach ($n in $workers) {
      $e = $cfg.services.$n.environment
      if ("$($e.WORKER_CONCURRENCY)" -ne "1") { Add-Failure "$n must run one job at a time (WORKER_CONCURRENCY=1)" }
      if ("$($e.TOOL_THREADS)" -ne "1") { Add-Failure "$n must run its tools on one thread (TOOL_THREADS=1)" }
      if ("$($e.SCRATCH_MAX_BYTES)" -ne "12884901888") { Add-Failure "$n SCRATCH_MAX_BYTES must default to 12 GiB (12884901888)" }
      if ("$($e.SCRATCH_MIN_FREE_BYTES)" -ne "10737418240") { Add-Failure "$n SCRATCH_MIN_FREE_BYTES must default to 10 GiB (10737418240)" }
    }
    # Node: a heap limit that fits the 512m container (at most 75 % of it).
    $webOpts = "$($cfg.services.web.environment.NODE_OPTIONS)"
    if ($webOpts -notmatch 'max-old-space-size=(\d+)') { Add-Failure "web has no --max-old-space-size in NODE_OPTIONS" }
    elseif ([long]$Matches[1] * 1MB -gt [long]$cfg.services.web.mem_limit * 0.75) { Add-Failure "web's Node heap limit ($($Matches[1]) MB) is more than 75 % of its memory" }
    # Postgres: the connection pools of the API, the workers, the notifier and the watchdog must
    # fit below max_connections, with room for a superuser (3 reserved) and for backups and
    # health checks (4).
    $tuning = Get-Content -Raw -LiteralPath (Join-Path $root "deploy/postgres/conf.d/tuning.conf")
    if ($tuning -notmatch '(?m)^\s*max_connections\s*=\s*(\d+)') { Add-Failure "deploy/postgres/conf.d/tuning.conf sets no max_connections" }
    else {
      $maxConn = [int]$Matches[1]
      $pools = [int]$cfg.services.api.environment.DB_POOL_SIZE + 1
      foreach ($n in $workers) { $pools += [int]$cfg.services.$n.environment.WORKER_CONCURRENCY + 3 }
      $pools += [int]$cfg.services.notifier.environment.NOTIFY_SEND_CONCURRENCY + 4
      $pools += 2
      if ($pools + 3 + 4 -gt $maxConn) {
        Add-Failure "the connection pools add up to $pools; with 3 reserved and 4 for backups they do not fit max_connections = $maxConn"
      }
    }
    foreach ($setting in @("shared_buffers = 320MB", "effective_cache_size = 2GB", "work_mem = 8MB", "maintenance_work_mem = 96MB", "max_wal_size = 2GB")) {
      if ($tuning -notmatch [regex]::Escape($setting)) { Add-Failure "deploy/postgres/conf.d/tuning.conf lacks $setting" }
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
