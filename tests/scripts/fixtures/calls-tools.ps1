#Requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Write-Output (Get-Location).Path
docker compose -f "/var/lib/postgresql" ps
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
curl -s "http://x/a b"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
7z t archive
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
exit 4
