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
Write-Output "ADMIN_DATABASE_URL=$([Environment]::GetEnvironmentVariable('ADMIN_DATABASE_URL'))"
Write-Output "PGPASSWORD=$([Environment]::GetEnvironmentVariable('PGPASSWORD'))"
Write-Output "DATABASE_URL=$([Environment]::GetEnvironmentVariable('DATABASE_URL'))"
Write-Output "AXON_HOSTS_FILE=$([Environment]::GetEnvironmentVariable('AXON_HOSTS_FILE'))"
Write-Output "AXON_DOCTOR_ONLY=$([Environment]::GetEnvironmentVariable('AXON_DOCTOR_ONLY'))"
Write-Output "AXON_DOCTOR_OFFLINE=$([Environment]::GetEnvironmentVariable('AXON_DOCTOR_OFFLINE'))"
Write-Output "AXON_DOCTOR_ANY=$([Environment]::GetEnvironmentVariable('AXON_DOCTOR_ANY'))"
Write-Output "AXON_SERVER_IMAGE=$([Environment]::GetEnvironmentVariable('AXON_SERVER_IMAGE'))"
Write-Output "AXON_WEB_IMAGE=$([Environment]::GetEnvironmentVariable('AXON_WEB_IMAGE'))"
Write-Output "AXON__SERVER__PUBLIC_URL=$([Environment]::GetEnvironmentVariable('AXON__SERVER__PUBLIC_URL'))"
Write-Output "AXON__AUTH__OIDC__ISSUER=$([Environment]::GetEnvironmentVariable('AXON__AUTH__OIDC__ISSUER'))"
Write-Output "AXON_WEB_API_BASE_URL=$([Environment]::GetEnvironmentVariable('AXON_WEB_API_BASE_URL'))"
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
