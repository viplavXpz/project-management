# CI wrapper for the pattern secret scan: scans every file git tracks (not the working tree's
# build output) with the patterns of scripts/secret-scan.ps1 and the allow list in
# .secret-scan-allow. Never prints a match. Exit 0 clean, 1 a hit, 2 cannot run.
#
#   pwsh -File scripts/ci-secret-scan.ps1
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $root
try {
  $files = @(& git ls-files)
  if ($LASTEXITCODE -ne 0 -or $files.Count -eq 0) { [Console]::Error.WriteLine("ci-secret-scan: git ls-files failed"); exit 2 }
  $files = @($files | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf })
  # In-process call: no command-line length limit for thousands of paths.
  & (Join-Path $PSScriptRoot "secret-scan.ps1") -Patterns -Paths $files -Allow (Join-Path $root ".secret-scan-allow")
  exit $LASTEXITCODE
} finally { Pop-Location }
