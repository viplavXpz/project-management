# Runs one command with the stack's storage settings in its environment, without printing them.
#
#   powershell -File scripts/with-storage-env.ps1 -- cargo test -p storage --test conformance
#   powershell -File scripts/with-storage-env.ps1 -B2 -- cargo test -p storage --test conformance
#
# Default: the STORAGE_* lines of deploy/.env. With -B2: the owner's bucket from S3_ENDPOINT,
# S3_BUCKET, S3_ACCESS_KEY_ID and S3_SECRET_ACCESS_KEY, mapped as scripts/use-b2-storage.ps1 maps
# them (STORAGE_PUBLIC_ENDPOINT = STORAGE_ENDPOINT, STORAGE_REGION from the endpoint host).
# The values exist only in this process and the command it starts; they are removed again when
# the command ends, and the script's exit code is the command's.
#
# No param() block on purpose: Windows PowerShell 5.1 refuses `--` after -File when a script
# declares parameters, so the options before `--` are read from $args here.
$ErrorActionPreference = "Stop"

function Fail([string]$message, [int]$code = 1) {
  [Console]::Error.WriteLine($message)
  exit $code
}

# Every `NAME=value` of the env file (surrounding quotes removed). Never printed.
function Read-EnvValues([string]$path) {
  $values = @{}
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

$B2 = $false
$EnvFile = ""
$Command = @()
$i = 0
while ($i -lt $args.Count) {
  $a = [string]$args[$i]
  if ($a -eq "--") { $Command = @($args[($i + 1)..($args.Count)] | Where-Object { $null -ne $_ }); break }
  elseif ($a -eq "-B2") { $B2 = $true }
  elseif ($a -eq "-EnvFile" -and $i + 1 -lt $args.Count) { $i++; $EnvFile = [string]$args[$i] }
  else { Fail "with-storage-env: unknown option $a (put the command after --)" 64 }
  $i++
}
if ($Command.Count -eq 0) { Fail "usage: with-storage-env.ps1 [-B2] [-EnvFile <path>] -- <command> [args...]" 64 }
if (-not $EnvFile) { $EnvFile = Join-Path (Resolve-Path (Join-Path $PSScriptRoot "..")) "deploy\.env" }
if (-not (Test-Path -LiteralPath $EnvFile)) { Fail "with-storage-env: env file not found: $EnvFile" }
$file = Read-EnvValues $EnvFile

$storage = [ordered]@{}
if ($B2) {
  foreach ($name in @("S3_ENDPOINT", "S3_BUCKET", "S3_ACCESS_KEY_ID", "S3_SECRET_ACCESS_KEY")) {
    if ([string]::IsNullOrWhiteSpace($file[$name])) { Fail "with-storage-env: $name is missing or empty in the env file" }
  }
  # A bare host (s3.<region>.backblazeb2.com, as the B2 console shows it) means https.
  if ($file.S3_ENDPOINT -cnotmatch '^[a-z]+://') { $file.S3_ENDPOINT = "https://" + $file.S3_ENDPOINT.Trim() }
  if ($file.S3_ENDPOINT -cnotmatch '^https://s3\.([a-z0-9-]+)\.backblazeb2\.com/?$') {
    Fail "with-storage-env: S3_ENDPOINT is not a B2 S3 endpoint (https://s3.<region>.backblazeb2.com)"
  }
  $region = $Matches[1]
  $endpoint = $file.S3_ENDPOINT.TrimEnd('/')
  $storage.STORAGE_ENDPOINT = $endpoint
  $storage.STORAGE_PUBLIC_ENDPOINT = $endpoint
  $storage.STORAGE_REGION = $region
  $storage.STORAGE_BUCKET = $file.S3_BUCKET
  $storage.STORAGE_ACCESS_KEY_ID = $file.S3_ACCESS_KEY_ID
  $storage.STORAGE_SECRET_ACCESS_KEY = $file.S3_SECRET_ACCESS_KEY
  if ($file.ContainsKey("STORAGE_PATH_STYLE")) { $storage.STORAGE_PATH_STYLE = $file.STORAGE_PATH_STYLE }
} else {
  foreach ($name in @($file.Keys | Where-Object { $_ -like "STORAGE_*" } | Sort-Object)) {
    $storage[$name] = $file[$name]
  }
  foreach ($name in @("STORAGE_ENDPOINT", "STORAGE_BUCKET", "STORAGE_ACCESS_KEY_ID", "STORAGE_SECRET_ACCESS_KEY")) {
    if ([string]::IsNullOrWhiteSpace($storage[$name])) { Fail "with-storage-env: $name is missing or empty in the env file" }
  }
}
$file = $null

# Set them for this process (inherited by the command), remembering what was there before.
$previous = @{}
foreach ($name in $storage.Keys) {
  $previous[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
  [Environment]::SetEnvironmentVariable($name, $storage[$name], "Process")
}
$exe = $Command[0]
$rest = @()
if ($Command.Count -gt 1) { $rest = $Command[1..($Command.Count - 1)] }
$code = 1
try {
  $ErrorActionPreference = "Continue"
  & $exe @rest
  $code = $LASTEXITCODE
} finally {
  foreach ($name in $storage.Keys) {
    [Environment]::SetEnvironmentVariable($name, $previous[$name], "Process")
  }
}
exit $code
