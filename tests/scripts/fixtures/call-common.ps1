#Requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../../../scripts/lib/common.ps1')
$op = ''
if ($args.Count -ge 1) { $op = [string]$args[0] }
$rest = @()
if ($args.Count -gt 1) { $rest = @($args[1..($args.Count - 1)]) }
switch ($op) {
    'env' {
        $value = ''
        if ($rest.Count -ge 1) { $value = [string]$rest[0] }
        $result = Resolve-AxonEnvironment -Value $value
        if ($null -eq $result) { exit 1 }
        Write-Output $result
        exit 0
    }
    'vault-get' {
        $result = Get-AxonVaultValue -Path $rest[0] -Key $rest[1]
        if ($null -eq $result) { exit 1 }
        Write-Output $result
        exit 0
    }
    'cwd-vault-get' {
        Push-Location -LiteralPath $rest[0]
        try {
            $result = Get-AxonVaultValue -Path $rest[1] -Key $rest[2]
        }
        finally {
            Pop-Location
        }
        if ($null -eq $result) { exit 1 }
        Write-Output $result
        exit 0
    }
    'base62' {
        $result = New-AxonRandomBase62 -Length ([int]$rest[0])
        Write-Output $result
        exit 0
    }
    'base64' {
        $result = New-AxonRandomBase64 -Bytes ([int]$rest[0])
        Write-Output $result
        exit 0
    }
    'sha256' {
        $result = Get-AxonSha256 -Path $rest[0]
        Write-Output $result
        exit 0
    }
    'cwd-sha256' {
        Push-Location -LiteralPath $rest[0]
        try {
            $result = Get-AxonSha256 -Path $rest[1]
        }
        finally {
            Pop-Location
        }
        Write-Output $result
        exit 0
    }
    'find-7z' {
        $result = Find-Axon7Zip
        if ($null -eq $result) { exit 1 }
        Write-Output $result
        exit 0
    }
    'find-docker' {
        $result = Find-AxonDocker
        if ($null -eq $result) { exit 1 }
        Write-Output $result
        exit 0
    }
    'cert-dir' {
        $result = Get-AxonCertDir
        Write-Output $result
        exit 0
    }
    'find-openssl' {
        $result = Find-AxonOpenSsl
        if ($null -eq $result) { exit 1 }
        Write-Output $result
        exit 0
    }
    'compose-files' {
        $result = Get-AxonComposeFiles -Environment ([string]$rest[0])
        if ($null -eq $result) { exit 1 }
        foreach ($line in $result) { Write-Output $line }
        exit 0
    }
    'compose' {
        $composeArgs = @()
        if ($rest.Count -gt 1) { $composeArgs = @($rest[1..($rest.Count - 1)]) }
        Invoke-AxonCompose -Environment ([string]$rest[0]) -Arguments $composeArgs
        exit $LASTEXITCODE
    }
    'compose-restore' {
        $composeArgs = @()
        if ($rest.Count -gt 1) { $composeArgs = @($rest[1..($rest.Count - 1)]) }
        Invoke-AxonCompose -Environment ([string]$rest[0]) -Arguments $composeArgs
        $rc = $LASTEXITCODE
        $afterEnv = '__UNSET__'
        if (Test-Path -LiteralPath 'Env:AXON_ENV') {
            $afterEnv = [string]$env:AXON_ENV
        }
        Write-Output "AFTER_ENV=$afterEnv"
        Write-Output "AFTER_CWD=$((Get-Location).Path)"
        exit $rc
    }
    'docker-exec' {
        Invoke-AxonDockerExec -Arguments $rest
        exit $LASTEXITCODE
    }
    'confirm' {
        $ok = Confirm-AxonAction -Prompt "Type '$([string]$rest[0])' to confirm" -Expected ([string]$rest[0])
        if ($ok) { exit 0 }
        exit 1
    }
    'check-postgres-env' {
        $required = $false
        if ($rest.Count -gt 1 -and [string]$rest[1] -ceq 'required') {
            $required = $true
        }
        $ok = Test-AxonPostgresEnvironment -Expected ([string]$rest[0]) -Required:$required
        if ($ok) { exit 0 }
        exit 1
    }
    'dev-url' {
        $result = Get-AxonDevDbUrl
        if ($null -eq $result) { exit 1 }
        Write-Output $result
        exit 0
    }
    'dev-port' {
        $ok = Test-AxonDevPort -Port ([int]$rest[0])
        if ($ok) { exit 0 }
        exit 1
    }
    'pg-local' {
        $pgArgs = @()
        if ($rest.Count -gt 2) {
            $pgArgs = @($rest[2..($rest.Count - 1)])
        }
        Invoke-AxonLocalPostgres -Database ([string]$rest[0]) -Tool ([string]$rest[1]) -Arguments $pgArgs
        exit $LASTEXITCODE
    }
    'password' {
        $result = Read-AxonPassword -Prompt 'Password'
        if ($null -eq $result) { exit 1 }
        Write-Output $result
        exit 0
    }
    default {
        [Console]::Error.WriteLine("unknown op: $op")
        exit 2
    }
}
