$env:MSYS_NO_PATHCONV = '1'
$input | & $env:AXON_TEST_BASH (Join-Path $PSScriptRoot 'cargo') @args
exit $LASTEXITCODE
