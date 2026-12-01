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
#
# Pattern mode (CI, needs no env file):
#   pwsh -File scripts/secret-scan.ps1 -Patterns -Paths . [-Allow .secret-scan-allow]
# looks for the shape of well-known credentials (AWS, Backblaze B2, Meta, private keys,
# healthchecks.io ping URLs, GitHub, Slack, and SECRET/PASSWORD/TOKEN assignments of 24+
# characters) and reports `CONTAINS A SECRET (<pattern name>)  <path>:<line>`, never the match.
# `*.example` files are ignored; the generic assignment pattern also ignores test fixtures
# (tests/, *.spec.*, *.test.*). The allow file lists `path` or `path:line` entries, each followed
# by a reason after whitespace; `#` starts a comment line.
# Exit code 1 when anything is found, 2 when it cannot run. Several paths may be given as
# `-Paths a, b c` (commas or spaces; `powershell -File` passes them as plain words).
param(
  [string[]]$Paths = @(),
  [string]$EnvFile = "",
  [string]$Allow = "",
  [switch]$Patterns,
  [switch]$SelfTest
)
$ErrorActionPreference = "Stop"
$MinLength = 8
$NamePattern = '(?i)(SECRET|PASSWORD|PASSWD|TOKEN|KEY|CREDENTIAL)'
$SkipDirs = @(".git", "node_modules", "target", ".svelte-kit")

# Pattern mode: name, regex, and whether test fixtures are exempt.
$PatternList = @(
  @{ Name = "aws_access_key_id"; Rx = 'AKIA[0-9A-Z]{16}'; FixtureExempt = $false },
  @{ Name = "aws_secret"; Rx = '(?i)aws_secret_access_key\s*[=:]\s*[''"]?[A-Za-z0-9/+=]{40}\b'; FixtureExempt = $false },
  @{ Name = "b2_key_id"; Rx = '\b00[0-9a-f]{23}\b'; FixtureExempt = $false },
  @{ Name = "b2_app_key"; Rx = '\bK00[0-9A-Za-z+/]{28}(?![A-Za-z0-9+/])'; FixtureExempt = $false },
  @{ Name = "meta_token"; Rx = '\bEAA[A-Za-z0-9]{60,}'; FixtureExempt = $false },
  @{ Name = "private_key"; Rx = '-----BEGIN [A-Z ]*PRIVATE KEY-----'; FixtureExempt = $false },
  @{ Name = "healthchecks_url"; Rx = 'hc-ping\.com/[0-9a-f-]{36}'; FixtureExempt = $false },
  @{ Name = "github_token"; Rx = 'gh[pousr]_[A-Za-z0-9]{36,}'; FixtureExempt = $false },
  @{ Name = "slack"; Rx = 'xox[abp]-'; FixtureExempt = $false },
  @{ Name = "generic_assignment"; Rx = '(SECRET|PASSWORD|TOKEN)[A-Z_]*\s*=\s*[''"]?[A-Za-z0-9+/=_-]{24,}'; FixtureExempt = $true }
)

function Test-Fixture([string]$path) {
  $p = $path.Replace([string][char]92, '/')
  return ($p -match '/tests?/' -or $p -match '\.(spec|test)\.[a-z]+$' -or $p -match '/fixtures?/')
}

# `path` or `path:line` entries (repo-relative, forward slashes), each with a reason.
function Read-Allow([string]$file) {
  $entries = @()
  if ($file -and (Test-Path -LiteralPath $file)) {
    foreach ($line in [IO.File]::ReadAllLines($file)) {
      $t = $line.Trim()
      if ($t -eq "" -or $t.StartsWith("#")) { continue }
      $entries += (($t -split '\s+', 2)[0])
    }
  }
  return $entries
}

function Invoke-PatternScan([string[]]$paths, [string]$allowFile, [string]$root) {
  if ($paths.Count -eq 0) { Fail "usage: secret-scan.ps1 -Patterns -Paths <files or folders>" }
  $allow = Read-Allow $allowFile
  $rootFull = [IO.Path]::GetFullPath($root).TrimEnd([char]92, [char]47)
  $found = 0
  $count = 0
  foreach ($file in (Get-ScanFiles $paths)) {
    if ($file -match '\.example$') { continue }
    $full = [IO.Path]::GetFullPath($file)
    $rel = $full.Replace([string][char]92, '/')
    $rootSlash = $rootFull.Replace([string][char]92, '/') + '/'
    if ($rel.StartsWith($rootSlash, [StringComparison]::OrdinalIgnoreCase)) { $rel = $rel.Substring($rootSlash.Length) }
    if ($allow -contains $rel) { continue }
    $count++
    $stream = [IO.File]::Open($file, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete)
    try {
      $reader = [IO.StreamReader]::new($stream, [Text.Encoding]::GetEncoding(28591), $false)
      $text = $reader.ReadToEnd()
    } finally { $stream.Dispose() }
    $fixture = Test-Fixture $file
    $lines = $text.Split([char]10)
    foreach ($pat in $PatternList) {
      if ($pat.FixtureExempt -and $fixture) { continue }
      for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -notmatch $pat.Rx) { continue }
        if ($allow -contains "${rel}:$($i + 1)") { continue }
        $found++
        Write-Output "CONTAINS A SECRET ($($pat.Name))  ${rel}:$($i + 1)"
      }
    }
  }
  Write-Output "secret-scan: $($PatternList.Count) pattern(s) over $count file(s); $found hit(s)"
  if ($found -gt 0) { exit 1 }
  exit 0
}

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
  $psExe = (Get-Process -Id $PID).Path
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
    $out = & $psExe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -EnvFile $envPath -Paths "$(Join-Path $dir "scan")," $single 2>&1 | Out-String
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

    $out = & $psExe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -EnvFile $envPath -Paths (Join-Path $dir "scan\clean.txt") 2>&1 | Out-String
    Check ($LASTEXITCODE -eq 0) "exit code 0 when everything is clean (got $LASTEXITCODE)"

    # Pattern mode. The fake credentials are assembled at run time so this file holds none.
    $pdir = Join-Path $dir "pat"
    New-Item -ItemType Directory -Path (Join-Path $pdir "tests") | Out-Null
    $samples = [ordered]@{
      aws_access_key_id = "id: " + "AKIA" + "ABCDEFGHIJKLMNOP"
      aws_secret = "aws_secret_access_key = " + ("A1b2" * 10)
      b2_key_id = "key " + "00" + ("a1b2c3d4e5" * 2) + "f6a"
      b2_app_key = "key " + "K00" + ("Ab1+" * 7)
      meta_token = "t " + "EAA" + ("Zz9" * 22)
      private_key = "-----BEGIN RSA " + "PRIVATE KEY-----"
      healthchecks_url = "https://hc-ping.com/" + "01234567-89ab-cdef-0123-456789abcdef"
      github_token = "t " + "ghp_" + ("a1B2" * 10)
      slack = "t " + "xoxb" + "-123"
      generic_assignment = "API_TOKEN=" + ("q" * 30)
    }
    $i = 0
    foreach ($k in $samples.Keys) { [IO.File]::WriteAllText((Join-Path $pdir "f$i.txt"), "ok line`n$($samples[$k])`n"); $i++ }
    $out = & $psExe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Patterns -Paths $pdir 2>&1 | Out-String
    $code = $LASTEXITCODE
    Check ($code -eq 1) "patterns_find_each_kind_without_printing: exit 1 (got $code)"
    foreach ($k in $samples.Keys) {
      Check ($out -match "CONTAINS A SECRET \($k\)  .*f\d+\.txt:2") "patterns_find_each_kind_without_printing: $k reported with its line"
    }
    $leaked = $false
    foreach ($v in $samples.Values) { if ($out.Contains(($v -split ' ')[-1])) { $leaked = $true } }
    Check (-not $leaked) "patterns_find_each_kind_without_printing: no match is printed"

    # allow_file_suppresses_listed_path
    $allowFile = Join-Path $dir "allow.txt"
    $rootName = (Split-Path -Leaf $pdir)
    [IO.File]::WriteAllText((Join-Path $dir "only.txt"), "x`n" + $samples["slack"] + "`n")
    $onlyRel = (Join-Path $dir "only.txt").Replace([string][char]92, '/')
    [IO.File]::WriteAllText($allowFile, "# comment`n$onlyRel  a documented fake`n")
    $out = & $psExe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Patterns -Paths (Join-Path $dir "only.txt") -Allow $allowFile -EnvFile (Join-Path $dir "deploy\.env") 2>&1 | Out-String
    Check ($LASTEXITCODE -eq 0) "allow_file_suppresses_listed_path: exit 0 (got $LASTEXITCODE)"
    [IO.File]::WriteAllText($allowFile, "${onlyRel}:2  just that line`n")
    $out = & $psExe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Patterns -Paths (Join-Path $dir "only.txt") -Allow $allowFile -EnvFile (Join-Path $dir "deploy\.env") 2>&1 | Out-String
    Check ($LASTEXITCODE -eq 0) "allow_file_suppresses_listed_path: a path:line entry works (got $LASTEXITCODE)"
    [IO.File]::WriteAllText($allowFile, "other.txt  not this file`n")
    $out = & $psExe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Patterns -Paths (Join-Path $dir "only.txt") -Allow $allowFile -EnvFile (Join-Path $dir "deploy\.env") 2>&1 | Out-String
    Check ($LASTEXITCODE -eq 1) "allow_file_suppresses_listed_path: an unlisted path still fails (got $LASTEXITCODE)"

    # example_files_are_ignored (and test fixtures are exempt from the generic pattern only)
    $ex = Join-Path $dir "ex"
    New-Item -ItemType Directory -Path (Join-Path $ex "tests") | Out-Null
    [IO.File]::WriteAllText((Join-Path $ex ".env.example"), $samples["github_token"] + "`n" + $samples["generic_assignment"] + "`n")
    [IO.File]::WriteAllText((Join-Path $ex "tests/fixture.ts"), $samples["generic_assignment"] + "`n")
    $out = & $psExe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Patterns -Paths $ex 2>&1 | Out-String
    Check ($LASTEXITCODE -eq 0) "example_files_are_ignored: exit 0 (got $LASTEXITCODE)"
    [IO.File]::WriteAllText((Join-Path $ex "tests/fixture.ts"), $samples["private_key"] + "`n")
    $out = & $psExe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Patterns -Paths $ex 2>&1 | Out-String
    Check ($LASTEXITCODE -eq 1) "example_files_are_ignored: a real pattern in a fixture still fails (got $LASTEXITCODE)"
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
# A third positional word is a path of the env-value mode (the pattern mode names -Allow).
if (-not $Patterns -and $Allow) { $Paths = @(@($Paths) + @($Allow)); $Allow = "" }
if ($Patterns) {
  $Paths = @(@($Paths) + @($args) | ForEach-Object { ([string]$_) -split ',' } |
      ForEach-Object { $_.Trim() } | Where-Object { $_ -ne "" })
  $patRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
  Invoke-PatternScan $Paths $Allow $patRoot
}
$Paths = @(@($Paths) + @($args) | ForEach-Object { ([string]$_) -split ',' } |
    ForEach-Object { $_.Trim() } | Where-Object { $_ -ne "" })
if ($EnvFile) {
  $envRoot = Split-Path -Parent (Split-Path -Parent ([IO.Path]::GetFullPath($EnvFile)))
} else {
  $envRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
  $EnvFile = Join-Path $envRoot "deploy\.env"
}
Invoke-Scan $Paths $EnvFile $envRoot
