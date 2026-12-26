# Runs the production Caddy (the pinned image, the real Caddyfile and the start command from
# deploy/docker-compose.yml) in throwaway containers and checks, for real:
#   0. `caddy validate` accepts the Caddyfile (what release.sh runs before it touches anything);
#   1. APP_HOST=localhost with an EMPTY ACME_EMAIL starts and serves (FIN-B, item 6);
#   2. a host that is not localhost with an empty ACME_EMAIL does NOT start, and says why;
#   3. the access log never holds a cookie, an Authorization header or any query string (an OAuth
#      code or state, an unsubscribe token or person (SEC-9), Exotel's key and the caller's number,
#      a lead search; audit of 23 Dec, A12), nor a query string in the Referer, nor Apollo's
#      webhook token in the path, while the path itself is logged;
#   4. no `Server` or `Via` header goes out, and the security headers do (round 2, 6.8);
#   5. with the api upstream stopped (a release, a crash), Caddy answers 502 itself after its
#      30 s wait and writes its own error-log line (the whole request) for it, and NOTHING in the
#      whole container log holds a secret of those requests (round 2, 6.1). (That 502 still has
#      `Server: Caddy`: deploy/Caddyfile says why.)
# Containers are named xp-check-caddy-* and removed at the end. Needs Docker; touches no stack.
# Runs on Windows PowerShell 5.1 and on pwsh (CI's lint job, Linux).
#
#   powershell -File scripts/check-caddy.ps1 [-Port 15443]
#   pwsh -NoProfile -File scripts/check-caddy.ps1
param([int]$Port = 15443)
$ErrorActionPreference = "Continue"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$failures = New-Object System.Collections.Generic.List[string]
function Fail([string]$m) { $failures.Add($m); Write-Host "FAIL: $m" }
# $IsWindows does not exist in Windows PowerShell 5.1 (Desktop): that is Windows too.
$onWindows = ($PSVersionTable.PSEdition -eq "Desktop") -or $IsWindows
$curl = if ($onWindows) { "curl.exe" } else { "curl" }
$nul = if ($onWindows) { "NUL" } else { "/dev/null" }
$shell = if ($PSVersionTable.PSEdition -eq "Desktop") { "powershell" } else { "pwsh" }

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("xp-check-caddy-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmp | Out-Null
$envFile = Join-Path $tmp "check.env"
& $shell -NoProfile -File (Join-Path $PSScriptRoot "check-compose.ps1") -EmitEnv $envFile | Out-Null
$composeFile = [System.IO.Path]::Combine($root, "deploy", "docker-compose.yml")
$json = docker compose -f $composeFile --env-file $envFile config --format json | ConvertFrom-Json
$image = $json.services.caddy.image
$command = @($json.services.caddy.command)
if (-not $command -or $command.Count -lt 3) { throw "the caddy service has no start command" }
$caddyfile = [System.IO.Path]::Combine($root, "deploy", "Caddyfile")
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
  $runArgs = @("run", "-d", "--name", $name, "-e", "APP_HOST=$appHost", "-e", "ACME_EMAIL=$email", "--network", $net,
    "-e", "ACME_CA=https://acme-v02.api.letsencrypt.org/directory",
    "-v", "${caddyfile}:/etc/caddy/Caddyfile:ro", "-v", "${startFile}:/start.sh:ro")
  if ($publish) { $runArgs += @("-p", "127.0.0.1:${publish}:443") }
  $runArgs += @($image, "sh", "/start.sh")
  docker @runArgs | Out-Null
}
# The response headers of one request (status line included), as one string.
function Get-Head([string]$url) {
  ((& $curl -sk -o $nul -D - --max-time 45 $url) -join "`n")
}
function Test-Headers([string]$what, [string]$head) {
  if ($head -match "(?im)^server:") { Fail "$what has a Server header" }
  if ($head -match "(?im)^via:") { Fail "$what has a Via header" }
  if ($head -notmatch "(?im)^strict-transport-security:") { Fail "$what lacks Strict-Transport-Security" }
  if ($head -notmatch "(?im)^x-content-type-options: *nosniff") { Fail "$what lacks X-Content-Type-Options" }
}
$secrets = @("SECRETCOOKIE", "SECRETBEARER", "SECRETCODE", "SECRETSTATE", "SECRETTOKEN", "SECRETPERSON",
  "SECRETSETCOOKIE", "SECRETKEY", "SECRETCALLER", "SECRETSEARCH", "SECRETAPOLLO", "SECRETVERIFY")
try {
  # 0. What release.sh runs first.
  $validate = (docker run --rm -e APP_HOST=localhost -e ACME_EMAIL=ops@example.com -v "${caddyfile}:/etc/caddy/Caddyfile:ro" `
      $image caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile 2>&1) -join "`n"
  if ($LASTEXITCODE -ne 0) { Fail "caddy validate refuses the Caddyfile: $validate" }
  else { Write-Host "ok: caddy validate accepts the Caddyfile" }

  # 1. localhost, empty email.
  $a = "xp-check-caddy-local"
  Start-Caddy $a "localhost" "" $Port
  $served = $false
  for ($i = 0; $i -lt 30 -and -not $served; $i++) {
    Start-Sleep -Seconds 1
    $state = docker inspect $a --format "{{.State.Running}}"
    if ($state -ne "true") { break }
    # The proxies behind it do not exist here: any answer from Caddy over TLS proves it is up.
    $code = & $curl -sk -o $nul -w "%{http_code}" --max-time 3 "https://localhost:$Port/probe"
    if ($code -eq "200") { $served = $true }
  }
  if (-not $served) { Fail "localhost with an empty ACME_EMAIL did not start and serve: $(docker logs $a 2>&1 | Select-Object -Last 3)" }
  else { Write-Host "ok: localhost with an empty ACME_EMAIL serves (HTTP $code)" }

  if ($served) {
    # 3. The log filter, on the same running Caddy.
    $before = $failures.Count
    & $curl -sk -o $nul --max-time 5 -H "Cookie: xp_session=SECRETCOOKIE" -H "Authorization: Bearer SECRETBEARER" `
      -H "Referer: https://localhost:$Port/sales/people?q=SECRETSEARCH" `
      "https://localhost:$Port/api/auth/google/callback?code=SECRETCODE&state=SECRETSTATE&t=SECRETTOKEN&u=SECRETPERSON" | Out-Null
    & $curl -sk -o $nul --max-time 5 "https://localhost:$Port/api/hooks/calls/exotel/route?key=SECRETKEY&CallFrom=SECRETCALLER" | Out-Null
    & $curl -sk -o $nul --max-time 5 "https://localhost:$Port/api/hooks/whatsapp?hub.verify_token=SECRETVERIFY" | Out-Null
    & $curl -sk -o $nul --max-time 5 -X POST "https://localhost:$Port/api/sales/apollo/numbers/SECRETAPOLLO" | Out-Null
    Start-Sleep -Seconds 1
    $log = (docker logs $a 2>&1) -join "`n"
    $lines = @($log -split "`n" | Where-Object { $_ -match "http\.log\.access" })
    foreach ($path in @("google/callback", "exotel/route", "hooks/whatsapp", "apollo/numbers/")) {
      if (-not ($lines | Where-Object { $_ -match [regex]::Escape($path) })) { Fail "no access-log line for $path (the path itself must stay)" }
    }
    foreach ($s in $secrets) { if ($log -match $s) { Fail "the container log holds $s" } }
    if ($log -match "xp_session") { Fail "the session cookie name or value is in the log" }
    if ($failures.Count -eq $before) { Write-Host "ok: the access log holds no cookie, authorization, query string or Apollo token" }

    # 4. Headers of a proxied answer (web and api stand-ins).
    $before = $failures.Count
    Test-Headers "a web page" (Get-Head "https://localhost:$Port/probe")
    Test-Headers "an api answer" (Get-Head "https://localhost:$Port/api/health")
    if ($failures.Count -eq $before) { Write-Host "ok: no Server or Via header; the security headers are there" }

    # 5. The api upstream is gone: Caddy waits 30 s for it, then answers 502 itself and writes its
    # own error log line (the whole request). The requests run side by side (one wait, not three).
    $before = $failures.Count
    $linesBefore = @((docker logs $a 2>&1)).Count
    docker stop xp-check-caddy-api | Out-Null
    $requests = @(
      @("-H", "Cookie: xp_session=SECRETCOOKIE", "-H", "Authorization: Bearer SECRETBEARER",
        "-H", "Referer: https://localhost:$Port/sales/people?q=SECRETSEARCH",
        "https://localhost:$Port/api/auth/google/callback?code=SECRETCODE&state=SECRETSTATE&t=SECRETTOKEN&u=SECRETPERSON"),
      @("https://localhost:$Port/api/hooks/calls/exotel/route?key=SECRETKEY&CallFrom=SECRETCALLER&hub.verify_token=SECRETVERIFY"),
      @("-X", "POST", "https://localhost:$Port/api/sales/apollo/numbers/SECRETAPOLLO")
    )
    $jobs = foreach ($r in $requests) {
      Start-Job -ScriptBlock {
        param($c, $n, $rest)
        ((& $c -sk -o $n -D - --max-time 60 @rest) -join "`n")
      } -ArgumentList $curl, $nul, $r
    }
    $heads = @($jobs | Receive-Job -Wait -AutoRemoveJob)
    if ($heads.Count -ne $requests.Count) { Fail "only $($heads.Count) of $($requests.Count) answers with the upstream stopped" }
    foreach ($h in $heads) {
      if ($h -notmatch "(?m)^HTTP/\S+ 502") { Fail "with the upstream stopped the answer was not a 502: $(($h -split "`n")[0])" }
    }
    # What Caddy wrote for them: every logger (the access log, its own error log, the proxy's).
    $after = @(@(docker logs $a 2>&1) | Select-Object -Skip $linesBefore)
    $kinds = @($after | ForEach-Object {
        if ($_ -match '"level":"([a-z]+)".*?"logger":"([^"]+)"') { "$($Matches[2]) ($($Matches[1]))" } else { "(not JSON)" }
      } | Sort-Object -Unique)
    Write-Host "   Caddy's log lines for the 502s: $($kinds -join ', ')"
    # Caddy's own error line can reach the container log a moment after the answers, and the line
    # count above can slip (stdout and stderr are two streams), so read the whole log for it, for up
    # to 10 s. Nothing before this case makes Caddy write an error line: the upstream answered.
    $errors = @()
    for ($i = 0; $i -lt 10 -and -not $errors; $i++) {
      $errors = @(@(docker logs $a 2>&1) | ForEach-Object { "$_" } | Where-Object { $_ -match '"level":"error".*"logger":"http\.log\.error' })
      if (-not $errors) { Start-Sleep -Seconds 1 }
    }
    if (-not $errors) { Fail "no error-level line from Caddy's own log for the 502s (the case did not run)" }
    elseif (-not ($errors | Where-Object { $_ -match [regex]::Escape('"uri":"/api/sales/apollo/numbers/"') })) {
      Fail "Caddy's own log lost the Apollo path, or kept its token: $($errors -join ' | ')"
    }
    # The whole log of the container, every logger, start to end.
    $all = (docker logs $a 2>&1) -join "`n"
    foreach ($s in $secrets) { if ($all -match $s) { Fail "with the upstream stopped, the container log holds $s" } }
    if ($all -match "xp_session") { Fail "with the upstream stopped, the session cookie is in the log" }
    if ($failures.Count -eq $before) { Write-Host "ok: Caddy's own 502 is in its error log, and the log holds no secret" }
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
