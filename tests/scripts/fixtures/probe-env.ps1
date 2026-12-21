#Requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Write-Output "HOME=$([Environment]::GetEnvironmentVariable('HOME'))"
Write-Output "AXON_OPENSSL=$([Environment]::GetEnvironmentVariable('AXON_OPENSSL'))"
Write-Output "AXON_CERT_DIR=$([Environment]::GetEnvironmentVariable('AXON_CERT_DIR'))"
Write-Output "AXON_OS=$([Environment]::GetEnvironmentVariable('AXON_OS'))"
Write-Output "AXON_SUDO=$([Environment]::GetEnvironmentVariable('AXON_SUDO'))"
if (Test-Path -LiteralPath 'Env:AXON_SUDO') {
    Write-Output 'AXON_SUDO_SET=yes'
}
else {
    Write-Output 'AXON_SUDO_SET=no'
}
$found = Get-Command -Name 'certutil' -ErrorAction SilentlyContinue |
    Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
    Select-Object -First 1
if ($null -ne $found) {
    Write-Output 'CERTUTIL_FOUND=yes'
    $input | & $found '-probe'
}
else {
    Write-Output 'CERTUTIL_FOUND=no'
}
