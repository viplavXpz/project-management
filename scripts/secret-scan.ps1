# Checks files for the credentials of deploy/.env without ever printing one.
#
#   powershell -File scripts/secret-scan.ps1 -Paths .superpowers/sdd/plan-03b-client-decisions, C:\tmp\branch.diff
#   powershell -File scripts/secret-scan.ps1 -SelfTest
#
# Loads the credential values of the env file into memory: S3_ACCESS_KEY_ID,
# S3_SECRET_ACCESS_KEY, STORAGE_ACCESS_KEY_ID, STORAGE_SECRET_ACCESS_KEY and every other
# variable whose name looks like a credential (SECRET, PASSWORD, TOKEN, KEY, CREDENTIAL). Values
# shorter than 8 characters, and values that also appear in the published examples
# (.env.example, deploy/.env.example: the public Garage dev key, placeholders), are not
# credentials and are skipped. Then it reports, per file:
#   clean  <path>
#   CONTAINS A SECRET (<variable name>)  <path>
# never the value. Folders are scanned recursively (except .git, node_modules and target).
# Exit code 1 when anything is found, 2 when it cannot run. Several paths may be given as
# `-Paths a, b c` (commas or spaces; `powershell -File` passes them as plain words).
param(
  [string[]]$Paths = @(),
  [string]$EnvFile = "",
  [switch]$SelfTest
)
$ErrorActionPreference = "Stop"
$MinLength = 8
$NamePattern = '(?i)(SECRET|PASSWORD|PASSWD|TOKEN|KEY|CREDENTIAL)'
$SkipDirs = @(".git", "node_modules", "target")

function Fail([string]$message) {
  [Console]::Error.WriteLine($message)
  exit 2
}

# Every `NAME=value` of an env file (surrounding quotes removed). Never printed.
function Read-EnvValues([string]$path) {
  $values = [ordered]@{}
  foreach ($line in [IO.File]::ReadAllLines($path)) {
    if ($line -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=(.*)$') {
      $raw = $Matches[2].Trim()
      if ($raw.Length -ge 2 -and (($raw[0] -eq '"' -and $raw[-1] -eq '"') -or ($raw[0] -eq "'" -and $raw[-1] -eq "'"))) {
        $raw = $raw.Substring(1, $raw.Length - 2)
      }
      $values[$Matches[1]] = $raw
    }
  }
  return $values
}

function Get-Secrets([string]$envPath, [string]$root) {
  $public = @()
  foreach ($example in @((Join-Path $root ".env.example"), (Join-Path $root "deploy\.env.example"))) {
    if (Test-Path -LiteralPath $example) { $public += [IO.File]::ReadAllText($example) }
  }
  $publicText = $public -join "`n"
  $secrets = [ordered]@{}
  $values = Read-EnvValues $envPath
  foreach ($name in $values.Keys) {
    $value = $values[$name]
    if ($name -notmatch $NamePattern) { continue }
    if ($null -eq $value -or $value.Length -lt $MinLength) { continue }
    if ($publicText.Contains($value)) { continue }
    $secrets[$name] = $value
  }
  return $secrets
}

function Get-ScanFiles([string[]]$paths) {
  $files = [Collections.Generic.List[string]]::new()
  foreach ($p in $paths) {
    if (Test-Path -LiteralPath $p -PathType Leaf) { $files.Add((Resolve-Path -LiteralPath $p).Path); continue }
    if (-not (Test-Path -LiteralPath $p -PathType Container)) { Fail "secret-scan: not found: $p" }
    $stack = [Collections.Generic.Stack[string]]::new()
    $stack.Push((Resolve-Path -LiteralPath $p).Path)
    while ($stack.Count -gt 0) {
      $dir = $stack.Pop()
      foreach ($f in [IO.Directory]::GetFiles($dir)) { $files.Add($f) }
      foreach ($d in [IO.Directory]::GetDirectories($dir)) {
        if ($SkipDirs -notcontains (Split-Path -Leaf $d)) { $stack.Push($d) }
      }
    }
  }
  return $files
}

function Invoke-Scan([string[]]$paths, [string]$envPath, [string]$root) {
  if (-not (Test-Path -LiteralPath $envPath)) { Fail "secret-scan: env file not found: $envPath" }
  if ($paths.Count -eq 0) { Fail "usage: secret-scan.ps1 -Paths <files or folders>" }
  $secrets = Get-Secrets $envPath $root
  if ($secrets.Count -eq 0) { Fail "secret-scan: no credential values found in the env file; nothing to scan for" }
  $found = 0
  foreach ($file in (Get-ScanFiles $paths)) {
    # Latin-1 maps every byte to one char, so binary files and any text encoding of ASCII
    # secrets are searched alike.
    # Opened with FileShare.ReadWrite so a log another process still writes (e.g. a running
    # Postgres's pg.log) is scanned instead of stopping the whole scan.
    $stream = [IO.File]::Open($file, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete)
    try {
      $reader = [IO.StreamReader]::new($stream, [Text.Encoding]::GetEncoding(28591), $false)
      $text = $reader.ReadToEnd()
    } finally { $stream.Dispose() }
    $hits = @($secrets.Keys | Where-Object { $text.Contains($secrets[$_]) })
    if ($hits.Count -gt 0) {
      $found++
      Write-Output "CONTAINS A SECRET ($($hits -join ', '))  $file"
    } else {
      Write-Output "clean  $file"
    }
  }
  Write-Output "secret-scan: $($secrets.Count) credential value(s) checked; $found file(s) with a secret"
  if ($found -gt 0) { exit 1 }
  exit 0
}

function Invoke-SelfTest {
  $dir = Join-Path ([IO.Path]::GetTempPath()) ("secret-scan-selftest-" + [Guid]::NewGuid().ToString("N"))
  New-Item -ItemType Directory -Path (Join-Path $dir "deploy") | Out-Null
  New-Item -ItemType Directory -Path (Join-Path $dir "scan\node_modules") | Out-Null
  $failures = [Collections.Generic.List[string]]::new()
  function Check([bool]$ok, [string]$what) { if (-not $ok) { $failures.Add($what) } }
  $fakeSecret = "FAKEsecretValueSelftest0123"
  $fakeKeyId = "FAKEkeyIdSelftest9876"
  $publicKey = "GKpublicDevKeySelftest"
  try {
    $envPath = Join-Path $dir "deploy\.env"
    [IO.File]::WriteAllText($envPath, "S3_SECRET_ACCESS_KEY=`"$fakeSecret`"`nS3_ACCESS_KEY_ID=$fakeKeyId`nSTORAGE_ACCESS_KEY_ID=$publicKey`nS3_BUCKET=bucket-name-not-secret`nDB_PASSWORD=short`n")
    [IO.File]::WriteAllText((Join-Path $dir "deploy\.env.example"), "STORAGE_ACCESS_KEY_ID=$publicKey`n")
    [IO.File]::WriteAllText((Join-Path $dir "scan\clean.txt"), "bucket-name-not-secret and $publicKey and short")
    [IO.File]::WriteAllText((Join-Path $dir "scan\leak.log"), "x $fakeSecret y")
    [IO.File]::WriteAllText((Join-Path $dir "scan\node_modules\skipped.txt"), $fakeKeyId)
    $single = Join-Path $dir "single.diff"
    [IO.File]::WriteAllText($single, "+ key = $fakeKeyId")

    $ErrorActionPreference = "Continue"
    $out = & powershell -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -EnvFile $envPath -Paths "$(Join-Path $dir "scan")," $single 2>&1 | Out-String
    $code = $LASTEXITCODE
    $ErrorActionPreference = "Stop"
    Check ($code -eq 1) "exit code 1 when a secret is found (got $code)"
    Check (-not $out.Contains($fakeSecret)) "the output never contains a secret value"
    Check (-not $out.Contains($fakeKeyId)) "the output never contains a key id value"
    Check ($out -match "clean  .*clean\.txt") "a file with only public values is clean"
    Check ($out -match "CONTAINS A SECRET \(S3_SECRET_ACCESS_KEY\)  .*leak\.log") "a leaked secret is named by its variable"
    Check ($out -match "CONTAINS A SECRET \(S3_ACCESS_KEY_ID\)  .*single\.diff") "a single file path is scanned"
    Check (-not $out.Contains("skipped.txt")) "node_modules is skipped"
    Check ($out.Contains("2 credential value(s) checked")) "public example values and short values are not credentials"

    $out = & powershell -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -EnvFile $envPath -Paths (Join-Path $dir "scan\clean.txt") 2>&1 | Out-String
    Check ($LASTEXITCODE -eq 0) "exit code 0 when everything is clean (got $LASTEXITCODE)"
  } finally {
    Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
  }
  if ($failures.Count -gt 0) {
    foreach ($f in $failures) { Write-Output "FAIL: $f" }
    Write-Output "secret-scan self-test: $($failures.Count) failure(s)"
    exit 1
  }
  Write-Output "secret-scan self-test: all checks passed"
  exit 0
}

if ($SelfTest) { Invoke-SelfTest }
$Paths = @(@($Paths) + @($args) | ForEach-Object { ([string]$_) -split ',' } |
    ForEach-Object { $_.Trim() } | Where-Object { $_ -ne "" })
if ($EnvFile) {
  $envRoot = Split-Path -Parent (Split-Path -Parent ([IO.Path]::GetFullPath($EnvFile)))
} else {
  $envRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
  $EnvFile = Join-Path $envRoot "deploy\.env"
}
Invoke-Scan $Paths $EnvFile $envRoot
