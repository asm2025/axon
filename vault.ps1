#Requires -Version 7.0
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Rest,
    [switch]$Force,
    [switch]$NewPassword
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts/lib/common.ps1')

function Write-VaultLine {
    param([AllowEmptyString()][string]$Text = '')
    [Console]::Out.Write("$Text`n")
}

function Show-VaultHelp {
    $lines = @(
        'vault: the encrypted secrets archive !ref/vault.7z and the folders !ref/vault/<env>/ extracted from it.',
        '',
        'USAGE',
        '  ./vault.ps1 <command> [options]',
        '',
        'COMMANDS',
        '  init [env] [-Force]    Write every missing vault file and key; all environments when env is left out.',
        '  unpack [-Force]        Extract !ref/vault.7z into !ref/vault/.',
        '  pack [-NewPassword] [-Force]',
        '                          Pack !ref/vault/ into !ref/vault.7z.',
        '  check                   Compare !ref/vault.7z with !ref/vault/ by SHA-256.',
        '  help                    Show this help.',
        '',
        'OPTIONS',
        '  -Force                 init: write an environment that the archive holds but that is not unpacked.',
        '                          unpack: replace extracted files that differ from the archive or exist only on disk.',
        '                          pack: drop files that are in the archive but no longer on disk.',
        '  -NewPassword          pack: change the archive password (asked twice).',
        '',
        'EXAMPLES',
        '  ./vault.ps1 init development',
        '  ./vault.ps1 unpack',
        '  ./vault.ps1 pack',
        '  ./vault.ps1 check',
        '',
        'EXIT CODES',
        '  0  success',
        '  1  refused, wrong password or failure',
        '  2  usage error',
        '  3  check found a difference between the archive and the extracted files',
        '',
        'MORE',
        '  docs/scripts.md'
    )
    foreach ($line in $lines) {
        Write-VaultLine -Text $line
    }
}

function Exit-VaultUsage {
    param([Parameter(Mandatory)][string]$Message)
    Exit-AxonUsage -Script './vault.ps1' -Message $Message
}

function Set-AxonPrivateMode {
    param(
        [Parameter(Mandatory)][string]$Path,
        [switch]$Directory
    )
    if ($IsWindows) {
        return
    }
    $mode = [System.IO.UnixFileMode]::UserRead -bor [System.IO.UnixFileMode]::UserWrite
    if ($Directory) {
        $mode = $mode -bor [System.IO.UnixFileMode]::UserExecute
    }
    [System.IO.File]::SetUnixFileMode($Path, $mode)
}

$script:VaultInitChanged = $false

function Update-AxonVaultFile {
    param(
        [Parameter(Mandatory)][string]$EnvName,
        [Parameter(Mandatory)][string]$FileName,
        [Parameter(Mandatory)][string[]]$Keys,
        [Parameter(Mandatory)][string[]]$Values
    )
    $dir = Join-Path $AxonVaultDir $EnvName
    $target = Join-Path $dir $FileName
    $existed = [System.IO.File]::Exists($target)
    $lines = [System.Collections.Generic.List[string]]::new()
    if ($existed) {
        $text = [System.IO.File]::ReadAllText($target)
        if ($text.Length -gt 0 -and $text[0] -eq [char]0xFEFF) {
            $text = $text.Substring(1)
        }
        if ($text.Length -gt 0) {
            $parts = $text -split "`n"
            $count = $parts.Count
            if ($count -gt 0 -and $parts[$count - 1] -eq '') {
                $count = $count - 1
            }
            for ($i = 0; $i -lt $count; $i++) {
                $ln = $parts[$i]
                if ($ln.EndsWith("`r")) {
                    $ln = $ln.Substring(0, $ln.Length - 1)
                }
                $lines.Add($ln)
            }
        }
    }

    $changed = [System.Collections.Generic.List[string]]::new()
    for ($k = 0; $k -lt $Keys.Count; $k++) {
        $key = $Keys[$k]
        $value = $Values[$k]
        $foundIndex = -1
        for ($i = 0; $i -lt $lines.Count; $i++) {
            if ($lines[$i].StartsWith("$key=", [System.StringComparison]::Ordinal)) {
                $foundIndex = $i
                break
            }
        }
        if ($foundIndex -ge 0) {
            $current = $lines[$foundIndex].Substring($key.Length + 1)
            if ($current.Length -eq 0) {
                $lines[$foundIndex] = "$key=$value"
                $changed.Add($key)
            }
        }
        else {
            $lines.Add("$key=$value")
            $changed.Add($key)
        }
    }

    if ($changed.Count -eq 0) {
        return
    }
    $script:VaultInitChanged = $true
    $tmp = Join-Path $dir (".$FileName." + [System.IO.Path]::GetRandomFileName())
    $content = ($lines -join "`n") + "`n"
    [System.IO.File]::WriteAllText($tmp, $content, [System.Text.UTF8Encoding]::new($false))
    Set-AxonPrivateMode -Path $tmp
    Move-Item -LiteralPath $tmp -Destination $target -Force
    Set-AxonPrivateMode -Path $target
    if ($existed) {
        Write-VaultLine -Text ("updated {0}/{1}: {2}" -f $EnvName, $FileName, ($changed -join ', '))
    }
    else {
        Write-VaultLine -Text ("created {0}/{1}" -f $EnvName, $FileName)
    }
}

function Initialize-AxonVaultEnv {
    param([Parameter(Mandatory)][string]$EnvName)
    $script:VaultInitChanged = $false
    $dir = Join-Path $AxonVaultDir $EnvName
    if (-not (Test-Path -LiteralPath $dir -PathType Container)) {
        [void][System.IO.Directory]::CreateDirectory($dir)
    }
    Set-AxonPrivateMode -Path $dir -Directory

    Update-AxonVaultFile -EnvName $EnvName -FileName 'postgres.env' `
        -Keys @('POSTGRES_USER', 'POSTGRES_PASSWORD') `
        -Values @('postgres', (New-AxonRandomBase62 -Length 43))

    $pgFile = Join-Path $dir 'postgres.env'
    $pgUser = Get-AxonVaultValue -Path $pgFile -Key 'POSTGRES_USER'
    $pgPassword = Get-AxonVaultValue -Path $pgFile -Key 'POSTGRES_PASSWORD'

    Update-AxonVaultFile -EnvName $EnvName -FileName 'axon.env' `
        -Keys @('AXON__DATABASE__USERNAME', 'AXON__DATABASE__PASSWORD', 'AXON__CRYPTO__KEYS', 'AXON__AUTH__API_KEY') `
        -Values @($pgUser, $pgPassword, ('v1:' + (New-AxonRandomBase64 -Bytes 32)), ('axk_' + (New-AxonRandomBase62 -Length 43)))

    if ($EnvName -ceq 'development') {
        Update-AxonVaultFile -EnvName $EnvName -FileName 'zitadel.env' `
            -Keys @('ZITADEL_MASTERKEY', 'ZITADEL_DATABASE_POSTGRES_USER_USERNAME', 'ZITADEL_DATABASE_POSTGRES_USER_PASSWORD', 'ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME', 'ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD') `
            -Values @((New-AxonRandomBase62 -Length 32), 'zitadel', (New-AxonRandomBase62 -Length 43), $pgUser, $pgPassword)
    }

    if (-not $script:VaultInitChanged) {
        Write-VaultLine -Text ("{0}: complete" -f $EnvName)
    }
}

function Invoke-VaultInit {
    param([string[]]$CommandArgs)
    if ($NewPassword) {
        Exit-VaultUsage -Message "unknown option '-NewPassword' for init"
    }
    $envValue = ''
    $haveEnv = $false
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-VaultUsage -Message "unknown option '$arg' for init"
        }
        if ($haveEnv) {
            Exit-VaultUsage -Message "unexpected argument '$arg'"
        }
        $envValue = $arg
        $haveEnv = $true
    }
    if ($haveEnv) {
        $envScope = @(Resolve-AxonEnvironment -Value $envValue)
    }
    else {
        $envScope = @($AxonEnvironments)
    }
    if ((-not $Force) -and [System.IO.File]::Exists($AxonVaultArchive)) {
        foreach ($e in $envScope) {
            $dir = Join-Path $AxonVaultDir $e
            if (-not (Test-Path -LiteralPath $dir -PathType Container)) {
                Write-AxonError -Message "!ref/vault.7z exists but !ref/vault/$e/ does not: run vault unpack first, or pass -Force to create new values"
                exit 1
            }
        }
    }
    foreach ($e in $envScope) {
        Initialize-AxonVaultEnv -EnvName $e
    }
}

function Invoke-VaultUnpack {
    param([string[]]$CommandArgs)
    if ($NewPassword) {
        Exit-VaultUsage -Message "unknown option '-NewPassword' for unpack"
    }
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-VaultUsage -Message "unknown option '$arg' for unpack"
        }
        Exit-VaultUsage -Message "unexpected argument '$arg'"
    }
    Write-AxonError -Message 'not implemented yet'
    exit 1
}

function Invoke-VaultPack {
    param([string[]]$CommandArgs)
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-VaultUsage -Message "unknown option '$arg' for pack"
        }
        Exit-VaultUsage -Message "unexpected argument '$arg'"
    }
    Write-AxonError -Message 'not implemented yet'
    exit 1
}

function Invoke-VaultCheck {
    param([string[]]$CommandArgs)
    if ($NewPassword) {
        Exit-VaultUsage -Message "unknown option '-NewPassword' for check"
    }
    if ($Force) {
        Exit-VaultUsage -Message "unknown option '-Force' for check"
    }
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-VaultUsage -Message "unknown option '$arg' for check"
        }
        Exit-VaultUsage -Message "unexpected argument '$arg'"
    }
    Write-AxonError -Message 'not implemented yet'
    exit 1
}

$restList = @()
if ($null -ne $Rest) {
    $restList = @($Rest)
}
$command = ''
if ($restList.Count -ge 1) {
    $command = [string]$restList[0]
}
if ($restList.Count -eq 0 -or [string]::IsNullOrEmpty($command)) {
    Show-VaultHelp
    exit 0
}
$commandArgs = @()
if ($restList.Count -gt 1) {
    $commandArgs = @($restList[1..($restList.Count - 1)])
}
if ($command -ceq 'help' -or $command -ceq '-h' -or $command -ceq '--help') {
    Show-VaultHelp
    exit 0
}
switch -CaseSensitive ($command) {
    'init' {
        Invoke-VaultInit -CommandArgs $commandArgs
    }
    'unpack' {
        Invoke-VaultUnpack -CommandArgs $commandArgs
    }
    'pack' {
        Invoke-VaultPack -CommandArgs $commandArgs
    }
    'check' {
        Invoke-VaultCheck -CommandArgs $commandArgs
    }
    default {
        Exit-VaultUsage -Message "unknown command '$command'"
    }
}
exit 0
