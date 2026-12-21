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
