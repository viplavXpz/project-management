# Starts the project-local dev Postgres on 127.0.0.1:5544 (creates the cluster on first run).
# After a crash or reboot a stale postmaster.pid may remain; pg_ctl copes with that.
$bin = "C:\Program Files\PostgreSQL\18\bin"
$data = Join-Path $PSScriptRoot "..\.local\pgdata"
if (-not (Test-Path $data)) {
  & "$bin\initdb.exe" -D $data -U postgres --auth=trust -E UTF8 --locale=C | Out-Null
  $first = $true
}
$log = Join-Path $data "..\pg.log"
# The -o value must reach pg_ctl as ONE argument, so it carries embedded quotes.
$args = @("start", "-D", $data, "-o", "`"-p 5544 -c listen_addresses=127.0.0.1`"", "-l", $log, "-w", "-t", "60")
$p = Start-Process -FilePath "$bin\pg_ctl.exe" -ArgumentList $args -WindowStyle Hidden -PassThru -Wait
if ($p.ExitCode -ne 0) { Write-Error "pg_ctl start failed (exit $($p.ExitCode)); see $log"; exit $p.ExitCode }
if ($first) {
  & "$bin\psql.exe" -w -U postgres -h 127.0.0.1 -p 5544 -v ON_ERROR_STOP=1 -f (Join-Path $PSScriptRoot "..\deploy\initdb\01-roles.sql")
}
# Roles added after the cluster was created (idempotent).
& "$bin\psql.exe" -w -U postgres -h 127.0.0.1 -p 5544 -v ON_ERROR_STOP=1 -v dev=1 -q -f (Join-Path $PSScriptRoot "..\deploy\roles\add-worker-role.sql") | Out-Null
& "$bin\psql.exe" -w -U postgres -h 127.0.0.1 -p 5544 -v ON_ERROR_STOP=1 -v dev=1 -q -f (Join-Path $PSScriptRoot "..\deploy\roles\add-notifier-role.sql") | Out-Null
& "$bin\psql.exe" -w -U postgres -h 127.0.0.1 -p 5544 -v ON_ERROR_STOP=1 -v dev=1 -q -f (Join-Path $PSScriptRoot "..\deployolesdd-ops-role.sql") | Out-Null
Write-Output "dev Postgres is up on 127.0.0.1:5544"
