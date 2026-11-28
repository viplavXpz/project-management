# Starts the project-local dev Postgres on 127.0.0.1:5544 (creates it on first run).
$bin = "C:\Program Files\PostgreSQL\18\bin"
$data = Join-Path $PSScriptRoot "..\.local\pgdata"
if (-not (Test-Path $data)) {
  & "$bin\initdb.exe" -D $data -U postgres --auth=trust -E UTF8 --locale=C | Out-Null
}
Start-Process -WindowStyle Hidden -FilePath "$bin\pg_ctl.exe" -ArgumentList @("-D",$data,"-o","-p 5544 -c listen_addresses=127.0.0.1","-l",(Join-Path $data "..\pg.log"),"start")
