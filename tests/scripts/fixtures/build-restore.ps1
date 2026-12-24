#Requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
& (Join-Path $root 'compose.ps1') 'build' 'qa'
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}
if (Test-Path -LiteralPath 'Env:AXON_VERSION') {
    [Console]::Out.Write("AFTER_VERSION=$($env:AXON_VERSION)`n")
}
else {
    [Console]::Out.Write("AFTER_VERSION=__UNSET__`n")
}
if (Test-Path -LiteralPath 'Env:AXON_GIT_SHA') {
    [Console]::Out.Write("AFTER_SHA=$($env:AXON_GIT_SHA)`n")
}
else {
    [Console]::Out.Write("AFTER_SHA=__UNSET__`n")
}
