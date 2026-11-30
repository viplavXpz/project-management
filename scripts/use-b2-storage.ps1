# Points the local production stack (deploy/docker-compose.yml) at the owner's Backblaze B2
# bucket (Plan 3B D15), or back at Garage with -Restore.
#
#   powershell -File scripts/use-b2-storage.ps1              # STORAGE_* <- S3_* (B2)
#   powershell -File scripts/use-b2-storage.ps1 -Restore     # STORAGE_* <- deploy/.env.garage-backup
#   powershell -File scripts/use-b2-storage.ps1 -SelfTest    # checks this script on fake values
#
# Reads S3_ENDPOINT, S3_BUCKET, S3_ACCESS_KEY_ID and S3_SECRET_ACCESS_KEY from the env file,
# maps them onto the STORAGE_* names the stack reads (STORAGE_PUBLIC_ENDPOINT = STORAGE_ENDPOINT,
# STORAGE_REGION from the endpoint host s3.<region>.backblazeb2.com), keeps the previous
# STORAGE_* lines in .env.garage-backup next to the env file (git-ignored by .env.*), and removes
# a stale STORAGE_ORIGINS (the stack then allows media from STORAGE_PUBLIC_ENDPOINT).
# Other lines are left untouched and in order.
#
# It never prints a credential: only the bucket name and the region.
param(
  [string]$EnvFile = "",
  [switch]$Restore,
  [switch]$SelfTest
)
$ErrorActionPreference = "Stop"

$B2EndpointPattern = '^https://s3\.([a-z0-9-]+)\.backblazeb2\.com/?$'
$StorageNames = @(
  "STORAGE_ENDPOINT", "STORAGE_PUBLIC_ENDPOINT", "STORAGE_REGION", "STORAGE_BUCKET",
  "STORAGE_ACCESS_KEY_ID", "STORAGE_SECRET_ACCESS_KEY"
)

function Fail([string]$message) {
  [Console]::Error.WriteLine($message)
  exit 1
}

function Read-EnvLines([string]$path) {
  if (-not (Test-Path -LiteralPath $path)) { Fail "env file not found: $path" }
  $text = [IO.File]::ReadAllText($path)
  $newline = if ($text.Contains("`r`n")) { "`r`n" } else { "`n" }
  $lines = [Collections.Generic.List[string]]::new()
  if ($text.Length -gt 0) {
    $parts = $text -split "\r?\n"
    # A trailing newline gives one empty last element: drop it, it is written back.
    $count = if ($text.EndsWith("`n")) { $parts.Count - 1 } else { $parts.Count }
    for ($i = 0; $i -lt $count; $i++) { $lines.Add($parts[$i]) }
  }
  return @{ Lines = $lines; Newline = $newline }
}

function Write-EnvLines([string]$path, $lines, [string]$newline) {
  $body = ($lines -join $newline)
  if ($lines.Count -gt 0) { $body += $newline }
  [IO.File]::WriteAllText($path, $body, [Text.UTF8Encoding]::new($false))
}

# The name of a `NAME=value` line, or $null for comments and blank lines.
function Get-LineName([string]$line) {
  if ($line -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=') { return $Matches[1] }
  return $null
}

# The value of NAME (surrounding quotes removed), or $null. Never printed.
function Get-EnvValue($lines, [string]$name) {
  $value = $null
  foreach ($line in $lines) {
    if ((Get-LineName $line) -eq $name) {
      $raw = ($line -split '=', 2)[1].Trim()
      if ($raw.Length -ge 2 -and (($raw[0] -eq '"' -and $raw[-1] -eq '"') -or ($raw[0] -eq "'" -and $raw[-1] -eq "'"))) {
        $raw = $raw.Substring(1, $raw.Length - 2)
      }
      $value = $raw
    }
  }
  return $value
}

# Replaces NAME's line in place (every occurrence), or appends it when absent.
function Set-EnvLine($lines, [string]$name, [string]$value) {
  $found = $false
  for ($i = 0; $i -lt $lines.Count; $i++) {
    if ((Get-LineName $lines[$i]) -eq $name) { $lines[$i] = "$name=$value"; $found = $true }
  }
  if (-not $found) { $lines.Add("$name=$value") }
}

function Remove-EnvLine($lines, [string]$name) {
  for ($i = $lines.Count - 1; $i -ge 0; $i--) {
    if ((Get-LineName $lines[$i]) -eq $name) { $lines.RemoveAt($i) }
  }
}

function Get-BackupPath([string]$envPath) {
  return Join-Path (Split-Path -Parent ([IO.Path]::GetFullPath($envPath))) ".env.garage-backup"
}

function Invoke-UseB2([string]$envPath) {
  $file = Read-EnvLines $envPath
  $lines = $file.Lines
  $s3 = @{}
  foreach ($name in @("S3_ENDPOINT", "S3_BUCKET", "S3_ACCESS_KEY_ID", "S3_SECRET_ACCESS_KEY")) {
    $value = Get-EnvValue $lines $name
    if ([string]::IsNullOrWhiteSpace($value)) { Fail "use-b2-storage: $name is missing or empty in the env file; nothing changed" }
    $s3[$name] = $value
  }
  # A bare host (s3.<region>.backblazeb2.com, as the B2 console shows it) means https.
  if ($s3.S3_ENDPOINT -cnotmatch '^[a-z]+://') { $s3.S3_ENDPOINT = "https://" + $s3.S3_ENDPOINT.Trim() }
  if ($s3.S3_ENDPOINT -cnotmatch $B2EndpointPattern) {
    Fail "use-b2-storage: S3_ENDPOINT is not a B2 S3 endpoint (https://s3.<region>.backblazeb2.com); nothing changed"
  }
  $region = $Matches[1]
  $endpoint = $s3.S3_ENDPOINT.TrimEnd('/')

  # Keep the Garage lines. A second run (already on B2) must not overwrite them with B2 lines.
  $backupPath = Get-BackupPath $envPath
  $current = Get-EnvValue $lines "STORAGE_ENDPOINT"
  $alreadyB2 = ($null -ne $current) -and ($current.TrimEnd('/') -eq $endpoint)
  if (-not ($alreadyB2 -and (Test-Path -LiteralPath $backupPath))) {
    $backup = [Collections.Generic.List[string]]::new()
    $backup.Add("# STORAGE_* lines saved by scripts/use-b2-storage.ps1; put back with -Restore")
    foreach ($line in $lines) {
      $name = Get-LineName $line
      if ($null -ne $name -and $name.StartsWith("STORAGE_")) { $backup.Add($line) }
    }
    Write-EnvLines $backupPath $backup $file.Newline
  }

  $new = [ordered]@{
    STORAGE_ENDPOINT          = $endpoint
    STORAGE_PUBLIC_ENDPOINT   = $endpoint
    STORAGE_REGION            = $region
    STORAGE_BUCKET            = $s3.S3_BUCKET
    STORAGE_ACCESS_KEY_ID     = $s3.S3_ACCESS_KEY_ID
    STORAGE_SECRET_ACCESS_KEY = $s3.S3_SECRET_ACCESS_KEY
  }
  foreach ($name in $new.Keys) { Set-EnvLine $lines $name $new[$name] }
  Remove-EnvLine $lines "STORAGE_ORIGINS"
  Write-EnvLines $envPath $lines $file.Newline
  Write-Output "STORAGE_* now point at B2 bucket $($s3.S3_BUCKET) in $region (values not shown)"
}

function Invoke-Restore([string]$envPath) {
  $backupPath = Get-BackupPath $envPath
  if (-not (Test-Path -LiteralPath $backupPath)) { Fail "use-b2-storage: no backup at $backupPath; nothing changed" }
  $file = Read-EnvLines $envPath
  $lines = $file.Lines
  $saved = (Read-EnvLines $backupPath).Lines | Where-Object {
    $n = Get-LineName $_; $null -ne $n -and $n.StartsWith("STORAGE_")
  }
  $savedNames = @($saved | ForEach-Object { Get-LineName $_ })
  # Drop STORAGE_* names the backup does not have (they were added by the switch).
  for ($i = $lines.Count - 1; $i -ge 0; $i--) {
    $n = Get-LineName $lines[$i]
    if ($null -ne $n -and $n.StartsWith("STORAGE_") -and $savedNames -notcontains $n) { $lines.RemoveAt($i) }
  }
  # Put each saved line back in place; a name the switch removed goes after the last STORAGE_ line.
  foreach ($line in $saved) {
    $name = Get-LineName $line
    $found = $false
    for ($i = 0; $i -lt $lines.Count; $i++) {
      if ((Get-LineName $lines[$i]) -eq $name) { $lines[$i] = $line; $found = $true }
    }
    if (-not $found) {
      $last = -1
      for ($i = 0; $i -lt $lines.Count; $i++) {
        $n = Get-LineName $lines[$i]
        if ($null -ne $n -and $n.StartsWith("STORAGE_")) { $last = $i }
      }
      if ($last -ge 0) { $lines.Insert($last + 1, $line) } else { $lines.Add($line) }
    }
  }
  Write-EnvLines $envPath $lines $file.Newline
  Write-Output "STORAGE_* restored from $(Split-Path -Leaf $backupPath) (values not shown)"
}

function Invoke-SelfTest {
  $dir = Join-Path ([IO.Path]::GetTempPath()) ("use-b2-selftest-" + [Guid]::NewGuid().ToString("N"))
  New-Item -ItemType Directory -Path $dir | Out-Null
  $failures = [Collections.Generic.List[string]]::new()
  function Check([bool]$ok, [string]$what) { if (-not $ok) { $failures.Add($what) } }
  $self = $PSCommandPath
  function Run-Self([string[]]$arguments) {
    $ErrorActionPreference = "Continue"
    $out = & powershell -NoProfile -ExecutionPolicy Bypass -File $self @arguments 2>&1 | Out-String
    return @{ Out = $out; Code = $LASTEXITCODE }
  }
  try {
    # Fake values only, each distinctive so a leak is easy to find.
    $fake = @{
      S3_ACCESS_KEY_ID          = "FAKEb2KeyId0000selftest"
      S3_SECRET_ACCESS_KEY      = "FAKEb2Secret/with+chars=selftest"
      GARAGE_ACCESS_KEY_ID      = "GKFAKEgarageKeyIdSelftest"
      GARAGE_SECRET_ACCESS_KEY  = "FAKEgarageSecretSelftest0123456789"
      APP_SECRET                = "FAKEotherSecretSelftest"
    }
    $original = @(
      "# deploy/.env for the self-test (fake values)",
      "APP_HOST=xperienz.example.test",
      "APP_SECRET=$($fake.APP_SECRET)",
      "",
      "STORAGE_ENDPOINT=http://host.docker.internal:3900",
      "STORAGE_PUBLIC_ENDPOINT=http://localhost:3900",
      "STORAGE_REGION=garage",
      "STORAGE_BUCKET=xperienz-dev",
      "STORAGE_ACCESS_KEY_ID=$($fake.GARAGE_ACCESS_KEY_ID)",
      "STORAGE_SECRET_ACCESS_KEY=$($fake.GARAGE_SECRET_ACCESS_KEY)",
      "STORAGE_ORIGINS=http://localhost:3900",
      "# keys of the owner's bucket",
      "S3_ENDPOINT=https://s3.us-west-004.backblazeb2.com",
      "S3_BUCKET=owner-media-bucket",
      "S3_ACCESS_KEY_ID=$($fake.S3_ACCESS_KEY_ID)",
      "S3_SECRET_ACCESS_KEY=`"$($fake.S3_SECRET_ACCESS_KEY)`"",
      "BACKUP_S3_ENDPOINT=https://backup.example.test",
      "TRAILING=kept"
    )
    $envPath = Join-Path $dir ".env"
    $backupPath = Join-Path $dir ".env.garage-backup"
    $originalText = ($original -join "`r`n") + "`r`n"
    [IO.File]::WriteAllText($envPath, $originalText, [Text.UTF8Encoding]::new($false))

    function Check-NoLeak([string]$out, [string]$step) {
      foreach ($k in $fake.Keys) {
        Check (-not $out.Contains($fake[$k])) "$step prints the value of $k"
      }
    }

    # 1. Switch to B2.
    $r = Run-Self @("-EnvFile", $envPath)
    Check ($r.Code -eq 0) "switch exits 0 (got $($r.Code))"
    Check ($r.Out.Trim() -eq "STORAGE_* now point at B2 bucket owner-media-bucket in us-west-004 (values not shown)") "switch prints only the bucket and region line"
    Check-NoLeak $r.Out "switch"
    $after = [IO.File]::ReadAllText($envPath) -split "\r?\n"
    $expected = @(
      "# deploy/.env for the self-test (fake values)",
      "APP_HOST=xperienz.example.test",
      "APP_SECRET=$($fake.APP_SECRET)",
      "",
      "STORAGE_ENDPOINT=https://s3.us-west-004.backblazeb2.com",
      "STORAGE_PUBLIC_ENDPOINT=https://s3.us-west-004.backblazeb2.com",
      "STORAGE_REGION=us-west-004",
      "STORAGE_BUCKET=owner-media-bucket",
      "STORAGE_ACCESS_KEY_ID=$($fake.S3_ACCESS_KEY_ID)",
      "STORAGE_SECRET_ACCESS_KEY=$($fake.S3_SECRET_ACCESS_KEY)",
      "# keys of the owner's bucket",
      "S3_ENDPOINT=https://s3.us-west-004.backblazeb2.com",
      "S3_BUCKET=owner-media-bucket",
      "S3_ACCESS_KEY_ID=$($fake.S3_ACCESS_KEY_ID)",
      "S3_SECRET_ACCESS_KEY=`"$($fake.S3_SECRET_ACCESS_KEY)`"",
      "BACKUP_S3_ENDPOINT=https://backup.example.test",
      "TRAILING=kept",
      ""
    )
    Check (($after -join "|") -eq ($expected -join "|")) "switch rewrites STORAGE_* in place, drops STORAGE_ORIGINS, keeps the rest in order"
    Check ([IO.File]::ReadAllText($envPath).Contains("`r`n")) "switch keeps CRLF line endings"
    Check (Test-Path -LiteralPath $backupPath) "switch writes .env.garage-backup"
    if (Test-Path -LiteralPath $backupPath) {
      $backup = [IO.File]::ReadAllText($backupPath) -split "\r?\n" | Where-Object { $_ -match '^STORAGE_' }
      $garage = $original | Where-Object { $_ -match '^STORAGE_' }
      Check (($backup -join "|") -eq ($garage -join "|")) "the backup holds the previous STORAGE_* lines, STORAGE_ORIGINS included"
    }

    # 2. Running it again keeps the Garage backup (it must not back up the B2 lines).
    $r = Run-Self @("-EnvFile", $envPath)
    Check ($r.Code -eq 0) "second switch exits 0 (got $($r.Code))"
    Check-NoLeak $r.Out "second switch"
    if (Test-Path -LiteralPath $backupPath) {
      Check ([IO.File]::ReadAllText($backupPath).Contains("STORAGE_ENDPOINT=http://host.docker.internal:3900")) "a second switch keeps the Garage backup"
    }

    # 3. Restore puts the Garage lines back.
    $r = Run-Self @("-EnvFile", $envPath, "-Restore")
    Check ($r.Code -eq 0) "restore exits 0 (got $($r.Code))"
    Check-NoLeak $r.Out "restore"
    $restored = [IO.File]::ReadAllText($envPath) -split "\r?\n" | Where-Object { $_ -ne "" }
    $sortedRestored = ($restored | Sort-Object) -join "|"
    $sortedOriginal = (($original | Where-Object { $_ -ne "" }) | Sort-Object) -join "|"
    Check ($sortedRestored -eq $sortedOriginal) "restore gives back exactly the original lines"
    $restoredText = [IO.File]::ReadAllText($envPath)
    Check ($restoredText.IndexOf("STORAGE_ENDPOINT=http://host.docker.internal:3900") -lt $restoredText.IndexOf("# keys of the owner's bucket")) "restore puts STORAGE_ENDPOINT back in its place"

    # 4. Refusals: a non-B2 endpoint, a missing variable. The file stays as it was.
    $before = [IO.File]::ReadAllText($envPath)
    $bad = $before -replace 'S3_ENDPOINT=https://s3\.us-west-004\.backblazeb2\.com', 'S3_ENDPOINT=https://evil.example.test'
    [IO.File]::WriteAllText($envPath, $bad, [Text.UTF8Encoding]::new($false))
    $r = Run-Self @("-EnvFile", $envPath)
    Check ($r.Code -ne 0) "a non-B2 endpoint is refused"
    Check ($r.Out.Contains("S3_ENDPOINT")) "the refusal names S3_ENDPOINT"
    Check-NoLeak $r.Out "refusal (endpoint)"
    Check ([IO.File]::ReadAllText($envPath) -eq $bad) "a refused switch leaves the file untouched"
    $missing = ($before -split "\r?\n" | Where-Object { $_ -notmatch '^S3_SECRET_ACCESS_KEY=' }) -join "`r`n"
    [IO.File]::WriteAllText($envPath, $missing, [Text.UTF8Encoding]::new($false))
    $r = Run-Self @("-EnvFile", $envPath)
    Check ($r.Code -ne 0) "a missing S3_SECRET_ACCESS_KEY is refused"
    Check ($r.Out.Contains("S3_SECRET_ACCESS_KEY")) "the refusal names S3_SECRET_ACCESS_KEY"
    Check-NoLeak $r.Out "refusal (missing)"
    Check ([IO.File]::ReadAllText($envPath) -eq $missing) "a refused switch leaves the file untouched (missing)"

    # 5. Restore without a backup is refused.
    Remove-Item -LiteralPath $backupPath -ErrorAction SilentlyContinue
    $r = Run-Self @("-EnvFile", $envPath, "-Restore")
    Check ($r.Code -ne 0) "restore without a backup is refused"
  } finally {
    Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
  }
  if ($failures.Count -gt 0) {
    foreach ($f in $failures) { Write-Output "FAIL: $f" }
    Write-Output "use-b2-storage self-test: $($failures.Count) failure(s)"
    exit 1
  }
  Write-Output "use-b2-storage self-test: all checks passed"
  exit 0
}

if ($SelfTest) { Invoke-SelfTest }
if (-not $EnvFile) { $EnvFile = Join-Path (Resolve-Path (Join-Path $PSScriptRoot "..")) "deploy\.env" }
try {
  if ($Restore) { Invoke-Restore $EnvFile } else { Invoke-UseB2 $EnvFile }
} catch {
  # The message of our own errors names variables only; never echo an exception's data.
  Fail "use-b2-storage: $($_.Exception.Message)"
}
