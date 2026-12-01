# Reads, sets or checks a bucket's lifecycle and CORS rules, and un-hides a deleted object,
# through Backblaze B2's native API (Plan 3B D15; Plan 8 H8). B2's S3 API does not manage B2
# lifecycle rules, so this uses b2_update_bucket and friends.
#
#   powershell -File scripts/b2-bucket.ps1 -Show
#   powershell -File scripts/b2-bucket.ps1 -Apply -Origin https://<APP_HOST>
#   powershell -File scripts/b2-bucket.ps1 -Apply -Origin https://<APP_HOST> -WhatIf   # prints the JSON, calls nothing
#   powershell -File scripts/b2-bucket.ps1 -Check -Origin https://<APP_HOST>           # exit 0 only if the media bucket is exactly right
#   powershell -File scripts/b2-bucket.ps1 -Check -Kind backup -Bucket <name>          # the backup bucket and the server's key
#   powershell -File scripts/b2-bucket.ps1 -Apply -Kind backup -EnvFile <owner key file>  # set the backup bucket's lifecycle
#   powershell -File scripts/b2-bucket.ps1 -Unhide -Key <object key>                   # bring back a deleted object
#   powershell -File scripts/b2-bucket.ps1 -SelfTest                                   # the script's own tests (no network)
#
# The rules -Apply sets on the media bucket: one lifecycle rule for every file (hidden files are
# deleted 30 days after hiding; files are never hidden by age; unfinished large files are
# cancelled after 8 days) and one CORS rule, "xperienz-app", for the given origin only (the rules
# of crates/storage/examples/b2-cors.rs). Both replace the bucket's existing rules.
#
# -Check (release checklist) reads the bucket and exits 0 only when:
#   media  : the bucket is private (allPrivate); the lifecycle is exactly the rule above; and the
#            only CORS rule is "xperienz-app" for exactly -Origin with GET, HEAD and PUT;
#   backup : (-Kind backup) the bucket is private; the lifecycle is one rule for every file:
#            hidden 35 days after upload, hidden versions deleted 30 days later, unfinished large
#            files cancelled after 8 days; there is no CORS rule; and the key in the env file
#            (the SERVER's key, BACKUP_S3_*) can list, read and write but holds none of
#            deleteFiles, writeBuckets, deleteBuckets, writeKeys, deleteKeys, bypassGovernance.
#            (Fix round S-2: a stolen server can then hide backups but never destroy them; B2 keeps
#            what it hides for 30 days. Pruning is the lifecycle's job, never the server's.)
# -Apply -Kind backup needs a key with writeBuckets, which the server's key must NOT have: run it
# with -EnvFile pointing at a file holding the owner's key as BACKUP_S3_ACCESS_KEY_ID /
# BACKUP_S3_SECRET_ACCESS_KEY / BACKUP_S3_BUCKET (or paste the printed JSON in the B2 web UI).
# It changes nothing and prints what differs.
#
# -Unhide -Key <k> removes the "hide" marker that a delete (the app's 30-day purge, or an S3
# delete) put over the object, so the newest real version shows again: the way a deleted final is
# recovered within B2's 30 days. (B2 has no separate un-hide call: `b2 file unhide` does the same
# list-versions then delete-file-version.) The application key needs listFiles and deleteFiles.
#
# Credentials are read from the env file into memory and never printed: for media
# S3_ACCESS_KEY_ID / S3_SECRET_ACCESS_KEY / S3_BUCKET (or STORAGE_*, as in deploy/.env); for
# -Kind backup BACKUP_S3_ACCESS_KEY_ID / BACKUP_S3_SECRET_ACCESS_KEY / BACKUP_S3_BUCKET. -Bucket
# overrides the bucket name. Each call has a 30 s timeout and is never retried (an update must
# not be applied twice).
param(
  [switch]$Show,
  [switch]$Apply,
  [switch]$Check,
  [switch]$Unhide,
  [switch]$SelfTest,
  [string]$Origin = "",
  [string]$Key = "",
  [string]$Bucket = "",
  [ValidateSet("media", "backup")][string]$Kind = "media",
  [switch]$WhatIf,
  [string]$EnvFile = ""
)
$ErrorActionPreference = "Stop"
$ApiBase = "https://api.backblazeb2.com/b2api/v2"
$TimeoutSec = 30
$script:FailCode = 1

function Fail([string]$message, [int]$code = 1) {
  $script:FailCode = $code
  throw $message
}

# The one place that talks to the network. The self-test replaces $script:B2Http.
$script:B2Http = {
  param([string]$Method, [string]$Uri, $Headers, [string]$Body)
  $p = @{ Method = $Method; Uri = $Uri; TimeoutSec = $TimeoutSec }
  if ($Headers) { $p.Headers = $Headers }
  if ($Body) { $p.ContentType = "application/json"; $p.Body = $Body }
  return Invoke-RestMethod @p
}
function Invoke-B2([string]$Method, [string]$Uri, $Headers, $BodyObject = $null) {
  $body = ""
  if ($null -ne $BodyObject) { $body = ConvertTo-Json -Depth 10 -Compress -InputObject $BodyObject }
  return & $script:B2Http $Method $Uri $Headers $body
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

# Media bucket: hidden files are deleted 30 days after hiding; nothing is hidden by age.
function Get-LifecycleRules([string]$kind = "media") {
  if ($kind -eq "backup") {
    # Fix round S-2: every upload (WAL-G base backups and WAL, the pg_dump files) is hidden 35
    # days after upload, and a hidden version is deleted 30 days after hiding. The server never
    # deletes, so this rule is the only pruning; anything hidden by mistake (or by a stolen key)
    # can be un-hidden for 30 days.
    return , @(
      [ordered]@{
        fileNamePrefix                                  = ""
        daysFromHidingToDeleting                        = 30
        daysFromUploadingToHiding                       = 35
        daysFromStartingToCancelingUnfinishedLargeFiles = 8
      }
    )
  }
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

function Write-PasteInstructions([string]$o, [string]$kind = "media") {
  Write-Output "The application key cannot change bucket settings. Paste this into the B2 web UI:"
  Write-Output "Bucket Settings > Lifecycle Settings > Use custom lifecycle rules:"
  Write-Output (ConvertTo-Text (Get-LifecycleRules $kind))
  if ($kind -eq "backup") {
    Write-Output "Bucket Settings > CORS Rules: none (the backup bucket has no CORS rule)."
  } else {
    Write-Output "Bucket Settings > CORS Rules > Use custom rules:"
    Write-Output (ConvertTo-Text (Get-CorsRules $o))
  }
}

# What the backup bucket's key may do (fix round S-2): enough to archive and restore, nothing
# that destroys or reconfigures. Returns the problems found.
$script:BackupKeyNeeds = @("listFiles", "readFiles", "writeFiles")
$script:BackupKeyForbidden = @("deleteFiles", "writeBuckets", "deleteBuckets", "writeKeys", "deleteKeys", "bypassGovernance")
function Get-KeyProblems($capabilities) {
  $problems = New-Object System.Collections.Generic.List[string]
  $caps = @($capabilities)
  foreach ($c in $script:BackupKeyNeeds) {
    if ($caps -notcontains $c) { $problems.Add("key: lacks $c (WAL-G and the dump upload need list, read and write)") }
  }
  foreach ($c in $script:BackupKeyForbidden) {
    if ($caps -contains $c) { $problems.Add("key: holds $c; the server's backup key must not (create a key without it: deploy/backup/README.md)") }
  }
  return , $problems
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

# Authorizes and finds the bucket. Returns @{ Auth; Headers; ApiUrl; Bucket }. The key lives only
# in this function's locals.
function Connect-B2([string]$envFile, [string]$kind, [string]$bucketOverride) {
  if (-not (Test-Path -LiteralPath $envFile)) { Fail "b2-bucket: env file not found: $envFile" }
  if ($kind -eq "backup") {
    $names = @{ Bucket = @("BACKUP_S3_BUCKET"); Id = @("BACKUP_S3_ACCESS_KEY_ID"); Secret = @("BACKUP_S3_SECRET_ACCESS_KEY") }
  } else {
    $names = @{ Bucket = @("S3_BUCKET", "STORAGE_BUCKET"); Id = @("S3_ACCESS_KEY_ID", "STORAGE_ACCESS_KEY_ID"); Secret = @("S3_SECRET_ACCESS_KEY", "STORAGE_SECRET_ACCESS_KEY") }
  }
  $pick = {
    param($list)
    foreach ($n in $list) { $v = Get-EnvValue $envFile $n; if (-not [string]::IsNullOrWhiteSpace($v)) { return $v } }
    return $null
  }
  $bucketName = & $pick $names.Bucket
  if ($bucketOverride) { $bucketName = $bucketOverride }
  $keyId = & $pick $names.Id
  $secret = & $pick $names.Secret
  foreach ($pair in @(@($names.Bucket[0], $bucketName), @($names.Id[0], $keyId), @($names.Secret[0], $secret))) {
    if ([string]::IsNullOrWhiteSpace($pair[1])) { Fail "b2-bucket: $($pair[0]) is missing or empty in the env file" }
  }
  [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

  # Step 1: authorize (the Basic header is built in memory and dropped right after).
  try {
    $basic = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes("${keyId}:${secret}"))
    $auth = Invoke-B2 "Get" "$ApiBase/b2_authorize_account" @{ Authorization = "Basic $basic" }
  } catch {
    $f = Get-FailureText $_
    Fail "b2-bucket: step b2_authorize_account failed ($($f.Text)); nothing changed"
  } finally {
    $basic = $null; $secret = $null
  }
  $headers = @{ Authorization = $auth.authorizationToken }
  $apiUrl = "$($auth.apiUrl)/b2api/v2"

  # Step 2: find the bucket by name.
  try {
    $list = Invoke-B2 "Post" "$apiUrl/b2_list_buckets" $headers @{ accountId = $auth.accountId; bucketName = $bucketName }
  } catch {
    $f = Get-FailureText $_
    Fail "b2-bucket: step b2_list_buckets failed ($($f.Text)); nothing changed"
  }
  $bucket = @($list.buckets) | Where-Object { $_.bucketName -eq $bucketName } | Select-Object -First 1
  if (-not $bucket) { Fail "b2-bucket: bucket $bucketName not found for this application key; nothing changed" }
  return @{ Auth = $auth; Headers = $headers; ApiUrl = $apiUrl; Bucket = $bucket }
}

# What differs from the required rules; an empty list means the bucket is exactly right.
function Get-BucketProblems($bucket, [string]$kind, [string]$origin) {
  $problems = New-Object System.Collections.Generic.List[string]
  if ($bucket.bucketType -ne "allPrivate") { $problems.Add("the bucket is $($bucket.bucketType), not allPrivate") }

  $want = (Get-LifecycleRules $kind)[0]
  $have = @($bucket.lifecycleRules)
  if ($have.Count -ne 1) {
    $problems.Add("lifecycle: $($have.Count) rules, expected exactly 1")
  } else {
    $r = $have[0]
    if ("$($r.fileNamePrefix)" -ne "") { $problems.Add("lifecycle: the rule covers prefix '$($r.fileNamePrefix)', expected every file") }
    if ("$($r.daysFromUploadingToHiding)" -ne "$($want.daysFromUploadingToHiding)") {
      if ($null -eq $want.daysFromUploadingToHiding) {
        $problems.Add("lifecycle: files are hidden $($r.daysFromUploadingToHiding) days after upload; expected never (the app deletes files itself)")
      } else {
        $problems.Add("lifecycle: files are hidden after '$($r.daysFromUploadingToHiding)' days, expected $($want.daysFromUploadingToHiding) (the server never deletes: this rule prunes)")
      }
    }
    if ("$($r.daysFromHidingToDeleting)" -ne "$($want.daysFromHidingToDeleting)") {
      $problems.Add("lifecycle: hidden files are deleted after $($r.daysFromHidingToDeleting) days, expected $($want.daysFromHidingToDeleting)")
    }
    if ("$($r.daysFromStartingToCancelingUnfinishedLargeFiles)" -ne "$($want.daysFromStartingToCancelingUnfinishedLargeFiles)") {
      $problems.Add("lifecycle: unfinished large files are cancelled after $($r.daysFromStartingToCancelingUnfinishedLargeFiles) days, expected $($want.daysFromStartingToCancelingUnfinishedLargeFiles)")
    }
  }

  $cors = @($bucket.corsRules)
  if ($kind -eq "backup") {
    if ($cors.Count -ne 0) { $problems.Add("CORS: $($cors.Count) rules on the backup bucket, expected none") }
  } else {
    if ($cors.Count -ne 1) {
      $problems.Add("CORS: $($cors.Count) rules, expected exactly the one rule 'xperienz-app'")
    } else {
      $c = $cors[0]
      if ($c.corsRuleName -ne "xperienz-app") { $problems.Add("CORS: the rule is named '$($c.corsRuleName)', expected 'xperienz-app'") }
      $origins = @($c.allowedOrigins)
      if ($origins.Count -ne 1 -or $origins[0] -cne $origin) {
        $problems.Add("CORS: allowed origins are [$($origins -join ', ')], expected exactly [$origin]")
      }
      $ops = @($c.allowedOperations | Sort-Object)
      if (($ops -join ",") -ne "s3_get,s3_head,s3_put") {
        $problems.Add("CORS: allowed operations are [$($ops -join ', ')], expected s3_get, s3_head, s3_put")
      }
    }
  }
  return , $problems
}

function Invoke-Check($conn, [string]$kind, [string]$origin) {
  $problems = Get-BucketProblems $conn.Bucket $kind $origin
  if ($kind -eq "backup") {
    foreach ($p in (Get-KeyProblems $conn.Auth.allowed.capabilities)) { $problems.Add($p) }
  }
  if ($problems.Count -eq 0) {
    Write-Output "b2-bucket -Check: bucket $($conn.Bucket.bucketName) ($kind) is exactly as required"
    return 0
  }
  Write-Output "b2-bucket -Check: bucket $($conn.Bucket.bucketName) ($kind) FAILS:"
  foreach ($p in $problems) { Write-Output "  - $p" }
  Write-Output "Fix it with: scripts/b2-bucket.ps1 -Apply -Origin <origin> (media bucket) or -Apply -Kind backup -EnvFile <owner key file>, or paste the rules in the B2 web UI."
  return 1
}

# Removes the hide marker over $objectKey. Returns 0 on success.
function Invoke-Unhide($conn, [string]$objectKey) {
  if ([string]::IsNullOrWhiteSpace($objectKey)) { Fail "b2-bucket: -Unhide needs -Key <object key>" 64 }
  try {
    $versions = Invoke-B2 "Post" "$($conn.ApiUrl)/b2_list_file_versions" $conn.Headers @{
      bucketId = $conn.Bucket.bucketId; startFileName = $objectKey; prefix = $objectKey; maxFileCount = 20
    }
  } catch {
    $f = Get-FailureText $_
    Fail "b2-bucket: step b2_list_file_versions failed ($($f.Text)); nothing changed"
  }
  $mine = @($versions.files) | Where-Object { $_.fileName -ceq $objectKey }
  # B2 lists newest first. The object is hidden when the newest entry is a hide marker.
  $newest = $mine | Select-Object -First 1
  if (-not $newest) { Fail "b2-bucket: no versions of '$objectKey' exist (older than the bucket's retention, or the key is wrong); nothing changed" }
  if ($newest.action -ne "hide") {
    Write-Output "b2-bucket -Unhide: '$objectKey' is not hidden (newest entry: $($newest.action)); nothing to do"
    return 0
  }
  if (-not (@($mine) | Where-Object { $_.action -eq "upload" })) {
    Fail "b2-bucket: '$objectKey' is hidden but no earlier version is listed: it cannot be recovered; nothing changed"
  }
  try {
    Invoke-B2 "Post" "$($conn.ApiUrl)/b2_delete_file_version" $conn.Headers @{ fileName = $objectKey; fileId = $newest.fileId } | Out-Null
  } catch {
    $f = Get-FailureText $_
    Fail "b2-bucket: step b2_delete_file_version failed ($($f.Text)); the object is still hidden (the key needs deleteFiles)"
  }
  Write-Output "b2-bucket -Unhide: removed the hide marker; '$objectKey' is visible again"
  return 0
}

# -Apply: replaces the bucket's lifecycle (and, for media, CORS) rules. Returns 0, or 2 when the
# key cannot change bucket settings (the JSON to paste is printed instead).
function Invoke-Apply($conn, [string]$kind, [string]$origin) {
  $bucket = $conn.Bucket
  Write-Rules "Before:" $bucket
  $capabilities = @($conn.Auth.allowed.capabilities)
  if ($capabilities -notcontains "writeBuckets") {
    Write-PasteInstructions $origin $kind
    return 2
  }
  # Step 3: update (once; never retried).
  try {
    $updated = Invoke-B2 "Post" "$($conn.ApiUrl)/b2_update_bucket" $conn.Headers ([ordered]@{
        accountId      = $conn.Auth.accountId
        bucketId       = $bucket.bucketId
        lifecycleRules = (Get-LifecycleRules $kind)
        corsRules      = $(if ($kind -eq "backup") { , @() } else { (Get-CorsRules $origin) })
        # No ifRevisionMatch: the v2 b2_update_bucket refuses it ("unknown field"). The update
        # replaces both rule sets whole, so a concurrent change is overwritten, never merged.
      })
  } catch {
    $f = Get-FailureText $_
    if ($f.Status -eq 401) {
      Write-PasteInstructions $origin $kind
      return 2
    }
    Fail "b2-bucket: step b2_update_bucket failed ($($f.Text)); run -Show to see what the bucket has now"
  }
  Write-Rules "After:" $updated
  return 0
}

# ---------------------------------------------------------------------------------------------
if ($SelfTest) {
  $script:fails = 0
  function Assert-That([string]$name, [bool]$cond, [string]$detail = "") {
    if ($cond) { Write-Output "ok   $name" } else { $script:fails++; Write-Output "FAIL $name $detail" }
  }
  $secretValue = "SECRETKEY-0123456789"
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ("xp-b2-selftest-" + [guid]::NewGuid().ToString("N"))
  New-Item -ItemType Directory -Path $tmp | Out-Null
  $env1 = Join-Path $tmp "media.env"
  [IO.File]::WriteAllLines($env1, [string[]]@("S3_BUCKET=media-bucket", "S3_ACCESS_KEY_ID=keyid123", "S3_SECRET_ACCESS_KEY=$secretValue"))
  $env2 = Join-Path $tmp "backup.env"
  [IO.File]::WriteAllLines($env2, [string[]]@("BACKUP_S3_BUCKET=backup-bucket", "BACKUP_S3_ACCESS_KEY_ID=keyid456", "BACKUP_S3_SECRET_ACCESS_KEY=$secretValue"))
  $origin = "https://portal.example.com"

  # A bucket as B2 returns it; $o overrides fields.
  function New-Bucket($o = @{}) {
    $b = [ordered]@{
      bucketName = "media-bucket"; bucketId = "bkt1"; bucketType = "allPrivate"
      lifecycleRules = (Get-LifecycleRules "media")
      corsRules = (Get-CorsRules $origin)
    }
    foreach ($k in $o.Keys) { $b[$k] = $o[$k] }
    return [pscustomobject]$b
  }
  # A fake network: records every call, answers from a table of canned responses.
  $script:calls = New-Object System.Collections.Generic.List[string]
  $script:bucketToServe = New-Bucket
  $script:versionsToServe = @()
  $script:capsToServe = @("listBuckets", "listFiles", "readFiles", "writeFiles", "deleteFiles")
  $script:B2Http = {
    param([string]$Method, [string]$Uri, $Headers, [string]$Body)
    $script:calls.Add("$Method $Uri $Body")
    if ($Uri -like "*b2_authorize_account") { return [pscustomobject]@{ authorizationToken = "TOKEN"; apiUrl = "https://api001.example.test"; accountId = "acc1"; allowed = @{ capabilities = $script:capsToServe } } }
    if ($Uri -like "*b2_update_bucket") { return [pscustomobject]@{ bucketName = "x"; bucketType = "allPrivate"; lifecycleRules = @(); corsRules = @() } }
    if ($Uri -like "*b2_list_buckets") { return [pscustomobject]@{ buckets = @($script:bucketToServe) } }
    if ($Uri -like "*b2_list_file_versions") { return [pscustomobject]@{ files = @($script:versionsToServe) } }
    if ($Uri -like "*b2_delete_file_version") { return [pscustomobject]@{} }
    throw "unexpected call $Uri"
  }
  function Run-Check([string]$kind, [string]$envPath, $bucket) {
    $script:bucketToServe = $bucket
    $conn = Connect-B2 $envPath $kind ""
    return (Invoke-Check $conn $kind $origin)
  }

  # check_passes_exact_rules
  $out = Run-Check "media" $env1 (New-Bucket) 6>&1 | Out-String
  Assert-That "check_passes_exact_rules" ($out -match "exactly as required") $out
  $rc = @(Run-Check "media" $env1 (New-Bucket) | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_passes_exact_rules (exit 0)" ($rc -eq 0) "rc=$rc"

  # check_fails_on_extra_cors_origin
  $cors = Get-CorsRules $origin
  $cors[0].allowedOrigins = @($origin, "https://evil.example.com")
  $rc = @(Run-Check "media" $env1 (New-Bucket @{ corsRules = $cors }) | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_fails_on_extra_cors_origin" ($rc -eq 1) "rc=$rc"
  $two = @((Get-CorsRules $origin)[0], [ordered]@{ corsRuleName = "other"; allowedOrigins = @("*"); allowedOperations = @("s3_get") })
  $rc = @(Run-Check "media" $env1 (New-Bucket @{ corsRules = $two }) | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_fails_on_extra_cors_rule" ($rc -eq 1) "rc=$rc"

  # check_fails_on_1_day_retention (media needs 30)
  $life = Get-LifecycleRules "media"
  $life[0].daysFromHidingToDeleting = 1
  $rc = @(Run-Check "media" $env1 (New-Bucket @{ lifecycleRules = $life }) | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_fails_on_1_day_retention" ($rc -eq 1) "rc=$rc"
  $rc = @(Run-Check "media" $env1 (New-Bucket @{ bucketType = "allPublic" }) | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_fails_on_public_bucket" ($rc -eq 1) "rc=$rc"
  $hiding = Get-LifecycleRules "media"
  $hiding[0].daysFromUploadingToHiding = 90
  $rc = @(Run-Check "media" $env1 (New-Bucket @{ lifecycleRules = $hiding }) | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_fails_when_files_are_hidden_by_age" ($rc -eq 1) "rc=$rc"

  # The backup bucket (fix round S-2): uploads hidden after 35 days, hidden versions deleted 30
  # days later, no CORS, private; and the server's key can neither delete nor change the bucket.
  $script:capsToServe = @("listBuckets", "listFiles", "readFiles", "writeFiles")
  $backupOk = New-Bucket @{ bucketName = "backup-bucket"; lifecycleRules = (Get-LifecycleRules "backup"); corsRules = @() }
  $rc = @(Run-Check "backup" $env2 $backupOk | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_passes_backup_bucket" ($rc -eq 0) "rc=$rc"
  $r = (Get-LifecycleRules "backup")[0]
  Assert-That "backup_rule_is_35_days_then_30_hidden" ($r.daysFromUploadingToHiding -eq 35 -and $r.daysFromHidingToDeleting -eq 30 -and $r.fileNamePrefix -eq "") (ConvertTo-Json $r -Compress)
  $keepLast = @([ordered]@{ fileNamePrefix = ""; daysFromHidingToDeleting = 1; daysFromUploadingToHiding = $null; daysFromStartingToCancelingUnfinishedLargeFiles = 8 })
  $rc = @(Run-Check "backup" $env2 (New-Bucket @{ bucketName = "backup-bucket"; lifecycleRules = $keepLast; corsRules = @() }) | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_fails_backup_keep_only_last_version" ($rc -eq 1) "rc=$rc"
  $backup30 = New-Bucket @{ bucketName = "backup-bucket"; lifecycleRules = (Get-LifecycleRules "media"); corsRules = @() }
  $rc = @(Run-Check "backup" $env2 $backup30 | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_fails_backup_never_hidden_by_age" ($rc -eq 1) "rc=$rc"
  foreach ($cap in @("deleteFiles", "writeBuckets", "writeKeys")) {
    $script:capsToServe = @("listBuckets", "listFiles", "readFiles", "writeFiles", $cap)
    $out = Run-Check "backup" $env2 $backupOk | Out-String
    $rc = @(Run-Check "backup" $env2 $backupOk | Where-Object { $_ -is [int] })[-1]
    Assert-That "check_fails_backup_key_with_$cap" ($rc -eq 1 -and $out -match $cap) "rc=$rc"
  }
  $script:capsToServe = @("listBuckets", "listFiles", "readFiles")
  $rc = @(Run-Check "backup" $env2 $backupOk | Where-Object { $_ -is [int] })[-1]
  Assert-That "check_fails_backup_key_that_cannot_write" ($rc -eq 1) "rc=$rc"
  # -Apply -Kind backup (with an owner key holding writeBuckets) sends the backup rule and no CORS.
  $script:capsToServe = @("listBuckets", "writeBuckets")
  $script:calls.Clear()
  $script:bucketToServe = $backupOk
  $conn = Connect-B2 $env2 "backup" ""
  $rc = @(Invoke-Apply $conn "backup" "" | Where-Object { $_ -is [int] })[-1]
  $upd = @($script:calls | Where-Object { $_ -like "*b2_update_bucket*" })
  Assert-That "apply_backup_sends_lifecycle_without_cors" ($rc -eq 0 -and $upd.Count -eq 1 -and $upd[0] -match '"daysFromUploadingToHiding":35' -and $upd[0] -match '"daysFromHidingToDeleting":30' -and $upd[0] -match '"corsRules":\[\]') ($upd -join "|")
  $script:capsToServe = @("listBuckets", "listFiles", "readFiles", "writeFiles", "deleteFiles")

  # unhide_removes_the_hide_marker: newest entry is a hide marker over an upload.
  $script:calls.Clear()
  $script:bucketToServe = New-Bucket
  $script:versionsToServe = @(
    [pscustomobject]@{ fileName = "projects/p1/final.exr"; fileId = "hide1"; action = "hide" },
    [pscustomobject]@{ fileName = "projects/p1/final.exr"; fileId = "up1"; action = "upload" }
  )
  $conn = Connect-B2 $env1 "media" ""
  $rc = @(Invoke-Unhide $conn "projects/p1/final.exr" | Where-Object { $_ -is [int] })[-1]
  $deleted = @($script:calls | Where-Object { $_ -like "*b2_delete_file_version*" })
  Assert-That "unhide_removes_the_hide_marker" ($rc -eq 0 -and $deleted.Count -eq 1 -and $deleted[0] -match '"fileId":"hide1"' -and $deleted[0] -notmatch "up1") ($deleted -join "|")
  # A visible object is left alone; an object with no earlier version is refused.
  $script:calls.Clear()
  $script:versionsToServe = @([pscustomobject]@{ fileName = "a.bin"; fileId = "up2"; action = "upload" })
  $conn = Connect-B2 $env1 "media" ""
  $rc = @(Invoke-Unhide $conn "a.bin" | Where-Object { $_ -is [int] })[-1]
  Assert-That "unhide_leaves_a_visible_object_alone" ($rc -eq 0 -and -not (@($script:calls) -like "*b2_delete_file_version*")) ""
  $script:versionsToServe = @([pscustomobject]@{ fileName = "b.bin"; fileId = "hide3"; action = "hide" })
  $conn = Connect-B2 $env1 "media" ""
  $refused = $false
  try { Invoke-Unhide $conn "b.bin" | Out-Null } catch { $refused = $true }
  Assert-That "unhide_refuses_when_nothing_to_restore" $refused ""

  # never_prints_keys: every output stream of the flows, and the recorded calls' URLs/bodies.
  $script:calls.Clear()
  $script:versionsToServe = @(
    [pscustomobject]@{ fileName = "k.bin"; fileId = "h4"; action = "hide" },
    [pscustomobject]@{ fileName = "k.bin"; fileId = "u4"; action = "upload" }
  )
  $all = & {
    $c = Connect-B2 $env1 "media" ""
    Invoke-Check $c "media" $origin | Out-Null
    Invoke-Unhide $c "k.bin" | Out-Null
    Write-Rules "x" $c.Bucket
    try { Connect-B2 (Join-Path $tmp "missing.env") "media" "" } catch { Write-Output $_.Exception.Message }
  } *>&1 | Out-String
  # The Basic header carries the key (base64); it is a header, never in a URL or body.
  $leaks = @($script:calls | Where-Object { $_ -match [regex]::Escape($secretValue) })
  Assert-That "never_prints_keys" (($all -notmatch [regex]::Escape($secretValue)) -and $leaks.Count -eq 0) ""

  Remove-Item -Recurse -Force $tmp
  Write-Output "b2-bucket -SelfTest: $($script:fails) failure(s)"
  if ($script:fails -gt 0) { exit 1 }
  exit 0
}

# ---------------------------------------------------------------------------------------------
try {
  $modes = @($Show, $Apply, $Check, $Unhide) | Where-Object { $_ }
  if (@($modes).Count -ne 1) {
    Fail "usage: b2-bucket.ps1 -Show | -Apply -Origin https://<APP_HOST> [-WhatIf] | -Check [-Origin ...] [-Kind backup -Bucket <name>] | -Unhide -Key <object key> | -SelfTest" 64
  }
  if (($Apply -or $Check) -and $Kind -eq "media") {
    $Origin = $Origin.TrimEnd('/')
    if (-not (Test-Origin $Origin)) { Fail "b2-bucket: -Origin must be an https origin without a path, e.g. https://portal.example.com" 64 }
  }
  if ($Apply -and $WhatIf) {
    # Nothing is read or called: the body b2_update_bucket would get, ids left as placeholders.
    Write-Output "b2_update_bucket would be sent (accountId and bucketId come from the account at run time):"
    Write-Output (ConvertTo-Text ([ordered]@{
          accountId      = "FROM_b2_authorize_account"
          bucketId       = "FROM_b2_list_buckets"
          lifecycleRules = (Get-LifecycleRules $Kind)
          corsRules      = $(if ($Kind -eq "backup") { , @() } else { (Get-CorsRules $Origin) })
        }))
    exit 0
  }

  if (-not $EnvFile) { $EnvFile = Join-Path (Resolve-Path (Join-Path $PSScriptRoot "..")) "deploy\.env" }
  $conn = Connect-B2 $EnvFile $Kind $Bucket
  $bucket = $conn.Bucket

  if ($Show) {
    Write-Rules "Current settings:" $bucket
    exit 0
  }
  if ($Check) {
    exit (@(Invoke-Check $conn $Kind $Origin | Where-Object { $_ -is [int] })[-1])
  }
  if ($Unhide) {
    exit (@(Invoke-Unhide $conn $Key | Where-Object { $_ -is [int] })[-1])
  }

  # -Apply
  exit (@(Invoke-Apply $conn $Kind $Origin | Where-Object { $_ -is [int] })[-1])
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  exit $script:FailCode
}
