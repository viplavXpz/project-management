# Runs the production Caddy (the pinned image, the real Caddyfile and the start command from
# deploy/docker-compose.yml) in throwaway containers and checks, for real:
#   1. APP_HOST=localhost with an EMPTY ACME_EMAIL starts and serves (FIN-B, item 6);
#   2. a host that is not localhost with an empty ACME_EMAIL does NOT start, and says why;
#   3. the access log never holds a cookie, an Authorization header, an OAuth code or state, or an
#      unsubscribe token or person (SEC-9), while other query values and the path are logged.
# Containers are named xp-check-caddy-* and removed at the end. Needs Docker; touches no stack.
#
#   powershell -File scripts/check-caddy.ps1 [-Port 15443]
param([int]$Port = 15443)
$ErrorActionPreference = "Continue"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$failures = New-Object System.Collections.Generic.List[string]
function Fail([string]$m) { $failures.Add($m); Write-Host "FAIL: $m" }

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("xp-check-caddy-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmp | Out-Null
$envFile = Join-Path $tmp "check.env"
& powershell -File (Join-Path $PSScriptRoot "check-compose.ps1") -EmitEnv $envFile | Out-Null
$json = docker compose -f (Join-Path $root "deploy\docker-compose.yml") --env-file $envFile config --format json | ConvertFrom-Json
$image = $json.services.caddy.image
$command = @($json.services.caddy.command)
if (-not $command -or $command.Count -lt 3) { throw "the caddy service has no start command" }
$caddyfile = Join-Path $root "deploy\Caddyfile"
# The script text of `sh -c <script>`, mounted as a file: PowerShell 5.1 mangles quotes and line
# breaks in a native command's arguments.
$startFile = Join-Path $tmp "start.sh"
[System.IO.File]::WriteAllText($startFile, (($command[2] -replace "`r`n", "`n") -replace [regex]::Escape('$$'), '$'))
$env:MSYS_NO_PATHCONV = "1"

# Stand-ins for the web and api upstreams (Caddy's own `respond`), so a request is answered at once.
$net = "xp-check-caddy-net"
docker network rm $net 2>$null | Out-Null
docker network create $net | Out-Null
docker run -d --name xp-check-caddy-web --network $net --network-alias web $image caddy respond --listen :3000 "web" | Out-Null
docker run -d --name xp-check-caddy-api --network $net --network-alias api $image caddy respond --listen :8080 "api" | Out-Null

function Start-Caddy([string]$name, [string]$appHost, [string]$email, [int]$publish) {
  docker rm -f $name 2>$null | Out-Null
  $args = @("run", "-d", "--name", $name, "-e", "APP_HOST=$appHost", "-e", "ACME_EMAIL=$email", "--network", $net,
    "-e", "ACME_CA=https://acme-v02.api.letsencrypt.org/directory",
    "-v", "${caddyfile}:/etc/caddy/Caddyfile:ro", "-v", "${startFile}:/start.sh:ro")
  if ($publish) { $args += @("-p", "127.0.0.1:${publish}:443") }
  $args += @($image, "sh", "/start.sh")
  docker @args | Out-Null
}
try {
  # 1. localhost, empty email.
  $a = "xp-check-caddy-local"
  Start-Caddy $a "localhost" "" $Port
  $served = $false
  for ($i = 0; $i -lt 30 -and -not $served; $i++) {
    Start-Sleep -Seconds 1
    $state = docker inspect $a --format "{{.State.Running}}"
    if ($state -ne "true") { break }
    # The proxies behind it do not exist here: any answer from Caddy over TLS proves it is up.
    $code = curl.exe -sk -o NUL -w "%{http_code}" --max-time 3 "https://localhost:$Port/probe"
    if ($code -eq "200") { $served = $true }
  }
  if (-not $served) { Fail "localhost with an empty ACME_EMAIL did not start and serve: $(docker logs $a 2>&1 | Select-Object -Last 3)" }
  else { Write-Host "ok: localhost with an empty ACME_EMAIL serves (HTTP $code)" }

  # 3. The log filter, on the same running Caddy.
  if ($served) {
    $secrets = @("SECRETCOOKIE", "SECRETBEARER", "SECRETCODE", "SECRETSTATE", "SECRETTOKEN", "SECRETPERSON", "SECRETSETCOOKIE")
    curl.exe -sk -o NUL --max-time 5 -H "Cookie: xp_session=SECRETCOOKIE" -H "Authorization: Bearer SECRETBEARER" `
      "https://localhost:$Port/api/auth/google/callback?code=SECRETCODE&state=SECRETSTATE&t=SECRETTOKEN&u=SECRETPERSON&keep=VISIBLEVALUE" | Out-Null
    Start-Sleep -Seconds 1
    $log = (docker logs $a 2>&1) -join "`n"
    $line = ($log -split "`n" | Where-Object { $_ -match "http\.log\.access" -and $_ -match "google/callback" } | Select-Object -Last 1)
    if (-not $line) { Fail "no access-log line for the probe request" }
    else {
      foreach ($s in $secrets) { if ($line -match $s) { Fail "the access log holds $s" } }
      if ($log -match "SECRET") { Fail "a secret appears somewhere in the container log" }
      if ($line -notmatch "VISIBLEVALUE") { Fail "the filter removed too much: an ordinary query value is gone" }
      if ($line -match "xp_session") { Fail "the session cookie name or value is in the log" }
      if (-not $failures.Count) { Write-Host "ok: the access log holds no cookie, authorization, code, state, token or person" }
    }
  }

  # 2. A real host, empty email: refused before Caddy starts.
  $b = "xp-check-caddy-prod"
  Start-Caddy $b "portal.example.com" "" 0
  Start-Sleep -Seconds 3
  $running = docker inspect $b --format "{{.State.Running}}"
  $out = (docker logs $b 2>&1) -join " "
  if ($running -eq "true") { Fail "a non-local host with an empty ACME_EMAIL started" }
  elseif ($out -notmatch "ACME_EMAIL is required") { Fail "it stopped, but not with the ACME_EMAIL message: $out" }
  else { Write-Host "ok: a non-local host with an empty ACME_EMAIL is refused" }
}
finally {
  docker rm -f xp-check-caddy-local xp-check-caddy-prod xp-check-caddy-web xp-check-caddy-api 2>$null | Out-Null
  docker network rm $net 2>$null | Out-Null
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
if ($failures.Count) { Write-Host "check-caddy: FAIL ($($failures.Count))"; exit 1 }
Write-Host "check-caddy: PASS"
