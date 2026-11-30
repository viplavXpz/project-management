# Reads or sets the media bucket's lifecycle and CORS rules through Backblaze B2's native API
# (Plan 3B D15). B2's S3 API does not manage B2 lifecycle rules, so this uses b2_update_bucket.
#
#   powershell -File scripts/b2-bucket.ps1 -Show
#   powershell -File scripts/b2-bucket.ps1 -Apply -Origin https://<APP_HOST>
#   powershell -File scripts/b2-bucket.ps1 -Apply -Origin https://<APP_HOST> -WhatIf   # prints the JSON, calls nothing
#
# The rules it applies: one lifecycle rule for every file (hidden files are deleted 30 days
# after hiding; files are never hidden by age; unfinished large files are cancelled after
# 8 days) and one CORS rule, "xperienz-app", for the given origin only (the rules of
# crates/storage/examples/b2-cors.rs). Both replace the bucket's existing rules.
#
# Credentials (S3_ACCESS_KEY_ID, S3_SECRET_ACCESS_KEY: the B2 application key id and key) and
# S3_BUCKET are read from the env file into memory; nothing secret is ever printed. Each call
# has a 30 s timeout and is never retried (an update must not be applied twice).
param(
  [switch]$Show,
  [switch]$Apply,
  [string]$Origin = "",
  [switch]$WhatIf,
  [string]$EnvFile = ""
)
$ErrorActionPreference = "Stop"
$ApiBase = "https://api.backblazeb2.com/b2api/v2"
$TimeoutSec = 30

function Fail([string]$message, [int]$code = 1) {
  [Console]::Error.WriteLine($message)
  exit $code
}

# The value of NAME in a `NAME=value` env file (surrounding quotes removed), or $null. Never printed.
function Get-EnvValue([string]$path, [string]$name) {
  $value = $null
  foreach ($line in [IO.File]::ReadAllLines($path)) {
    if ($line -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=(.*)$' -and $Matches[1] -eq $name) {
      $raw = $Matches[2].Trim()
      if ($raw.Length -ge 2 -and (($raw[0] -eq '"' -and $raw[-1] -eq '"') -or ($raw[0] -eq "'" -and $raw[-1] -eq "'"))) {
        $raw = $raw.Substring(1, $raw.Length - 2)
      }
      $value = $raw
    }
  }
  return $value
}

function Test-Origin([string]$o) {
  return $o -cmatch '^https://[A-Za-z0-9.-]+(:[0-9]+)?$'
}

function Get-LifecycleRules {
  return , @(
    [ordered]@{
      fileNamePrefix                                  = ""
      daysFromHidingToDeleting                        = 30
      daysFromUploadingToHiding                       = $null
      daysFromStartingToCancelingUnfinishedLargeFiles = 8
    }
  )
}

function Get-CorsRules([string]$o) {
  return , @(
    [ordered]@{
      corsRuleName      = "xperienz-app"
      allowedOrigins    = @($o)
      allowedOperations = @("s3_get", "s3_head", "s3_put")
      allowedHeaders    = @("content-type", "range")
      exposeHeaders     = @("ETag", "Content-Length", "Content-Range", "Accept-Ranges")
      maxAgeSeconds     = 3600
    }
  )
}

function ConvertTo-Text($value) {
  return ConvertTo-Json -InputObject $value -Depth 10
}

function Write-PasteInstructions([string]$o) {
  Write-Output "The application key cannot change bucket settings. Paste this into the B2 web UI:"
  Write-Output "Bucket Settings > Lifecycle Settings > Use custom lifecycle rules:"
  Write-Output (ConvertTo-Text (Get-LifecycleRules))
  Write-Output "Bucket Settings > CORS Rules > Use custom rules:"
  Write-Output (ConvertTo-Text (Get-CorsRules $o))
}

# The HTTP status and B2 error code of a failed call (never the request, its headers or token).
function Get-FailureText($err) {
  $status = $null
  $code = $null
  $message = $null
  try { $status = [int]$err.Exception.Response.StatusCode } catch { }
  try {
    if ($err.ErrorDetails -and $err.ErrorDetails.Message) {
      $body = $err.ErrorDetails.Message | ConvertFrom-Json
      $code = $body.code
      # B2's message describes the rejected field (it never echoes the key or the token).
      $message = [string]$body.message
      if ($message.Length -gt 300) { $message = $message.Substring(0, 300) }
    }
  } catch { }
  $parts = @()
  if ($status) { $parts += "HTTP $status" }
  if ($code) { $parts += "B2 code '$code'" }
  if ($message) { $parts += "B2 message '$message'" }
  if ($parts.Count -eq 0) { $parts += $err.Exception.GetType().Name }
  return @{ Status = $status; Text = ($parts -join ", ") }
}

function Write-Rules([string]$title, $bucket) {
  Write-Output "$title"
  Write-Output "  bucket: $($bucket.bucketName)"
  Write-Output "  type: $($bucket.bucketType)"
  Write-Output "  lifecycle rules:"
  Write-Output (ConvertTo-Text @($bucket.lifecycleRules))
  Write-Output "  CORS rules:"
  Write-Output (ConvertTo-Text @($bucket.corsRules))
}

if (-not ($Show -xor $Apply)) { Fail "usage: b2-bucket.ps1 -Show | -Apply -Origin https://<APP_HOST> [-WhatIf]" 64 }
if ($Apply) {
  $Origin = $Origin.TrimEnd('/')
  if (-not (Test-Origin $Origin)) { Fail "b2-bucket: -Origin must be an https origin without a path, e.g. https://portal.example.com" 64 }
}
if ($Apply -and $WhatIf) {
  # Nothing is read or called: the body b2_update_bucket would get, ids left as placeholders.
  Write-Output "b2_update_bucket would be sent (accountId and bucketId come from the account at run time):"
  Write-Output (ConvertTo-Text ([ordered]@{
        accountId      = "FROM_b2_authorize_account"
        bucketId       = "FROM_b2_list_buckets"
        lifecycleRules = (Get-LifecycleRules)
        corsRules      = (Get-CorsRules $Origin)
      }))
  exit 0
}

if (-not $EnvFile) { $EnvFile = Join-Path (Resolve-Path (Join-Path $PSScriptRoot "..")) "deploy\.env" }
if (-not (Test-Path -LiteralPath $EnvFile)) { Fail "b2-bucket: env file not found: $EnvFile" }
$bucketName = Get-EnvValue $EnvFile "S3_BUCKET"
$keyId = Get-EnvValue $EnvFile "S3_ACCESS_KEY_ID"
$key = Get-EnvValue $EnvFile "S3_SECRET_ACCESS_KEY"
foreach ($pair in @(@("S3_BUCKET", $bucketName), @("S3_ACCESS_KEY_ID", $keyId), @("S3_SECRET_ACCESS_KEY", $key))) {
  if ([string]::IsNullOrWhiteSpace($pair[1])) { Fail "b2-bucket: $($pair[0]) is missing or empty in the env file" }
}
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

# Step 1: authorize (the Basic header is built in memory and dropped right after).
try {
  $basic = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes("${keyId}:${key}"))
  $auth = Invoke-RestMethod -Method Get -Uri "$ApiBase/b2_authorize_account" -TimeoutSec $TimeoutSec `
    -Headers @{ Authorization = "Basic $basic" }
} catch {
  $f = Get-FailureText $_
  Fail "b2-bucket: step b2_authorize_account failed ($($f.Text)); nothing changed"
} finally {
  $basic = $null; $key = $null
}
$headers = @{ Authorization = $auth.authorizationToken }
$apiUrl = "$($auth.apiUrl)/b2api/v2"

# Step 2: find the bucket by name.
try {
  $listBody = ConvertTo-Json -Compress -InputObject @{ accountId = $auth.accountId; bucketName = $bucketName }
  $list = Invoke-RestMethod -Method Post -Uri "$apiUrl/b2_list_buckets" -Headers $headers -TimeoutSec $TimeoutSec `
    -ContentType "application/json" -Body $listBody
} catch {
  $f = Get-FailureText $_
  Fail "b2-bucket: step b2_list_buckets failed ($($f.Text)); nothing changed"
}
$bucket = @($list.buckets) | Where-Object { $_.bucketName -eq $bucketName } | Select-Object -First 1
if (-not $bucket) { Fail "b2-bucket: bucket $bucketName not found for this application key; nothing changed" }

if ($Show) {
  Write-Rules "Current settings:" $bucket
  exit 0
}

Write-Rules "Before:" $bucket
$capabilities = @($auth.allowed.capabilities)
if ($capabilities -notcontains "writeBuckets") {
  Write-PasteInstructions $Origin
  exit 2
}

# Step 3: update (once; never retried).
try {
  $updateBody = ConvertTo-Json -Depth 10 -Compress -InputObject ([ordered]@{
      accountId       = $auth.accountId
      bucketId        = $bucket.bucketId
      lifecycleRules  = (Get-LifecycleRules)
      corsRules       = (Get-CorsRules $Origin)
      # No ifRevisionMatch: the v2 b2_update_bucket refuses it ("unknown field"). The update
      # replaces both rule sets whole, so a concurrent change is overwritten, never merged.
    })
  $updated = Invoke-RestMethod -Method Post -Uri "$apiUrl/b2_update_bucket" -Headers $headers -TimeoutSec $TimeoutSec `
    -ContentType "application/json" -Body $updateBody
} catch {
  $f = Get-FailureText $_
  if ($f.Status -eq 401) {
    Write-PasteInstructions $Origin
    exit 2
  }
  Fail "b2-bucket: step b2_update_bucket failed ($($f.Text)); run -Show to see what the bucket has now"
}
Write-Rules "After:" $updated
