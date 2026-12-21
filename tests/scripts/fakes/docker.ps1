$env:MSYS_NO_PATHCONV = '1'
# Pipe only real pipeline input: without one, the fake inherits standard input as native
# docker does, so a test sees a script that lets docker read its stdin.
if ($MyInvocation.ExpectingInput) {
    $input | & $env:AXON_TEST_BASH (Join-Path $PSScriptRoot 'docker') @args
}
else {
    & $env:AXON_TEST_BASH (Join-Path $PSScriptRoot 'docker') @args
}
exit $LASTEXITCODE
