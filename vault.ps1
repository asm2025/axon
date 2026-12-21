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
        '  init [env] [-Force]     Write every missing vault file and key; all environments when env is left out.',
        '  unpack [-Force]         Extract !ref/vault.7z into !ref/vault/.',
        '  pack [-NewPassword] [-Force]',
        '                          Pack !ref/vault/ into !ref/vault.7z.',
        '  check                   Compare !ref/vault.7z with !ref/vault/ by SHA-256.',
        '  help                    Show this help.',
        '',
        'OPTIONS',
        '  -Force                  init: write an environment that the archive holds but that is not unpacked.',
        '                          unpack: replace extracted files that differ from the archive or exist only on disk.',
        '                          pack: drop files that are in the archive but no longer on disk.',
        '  -NewPassword            pack: change the archive password (asked twice).',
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
    $bits = 384
    if ($Directory) {
        $bits = 448
    }
    $method = $null
    foreach ($candidate in [System.IO.File].GetMethods()) {
        $parameters = $candidate.GetParameters()
        if ($candidate.Name -eq 'SetUnixFileMode' -and $parameters.Count -eq 2 -and $parameters[0].ParameterType -eq [string]) {
            $method = $candidate
            break
        }
    }
    if ($null -ne $method) {
        $modeType = $method.GetParameters()[1].ParameterType
        $mode = [System.Enum]::ToObject($modeType, $bits)
        [void]$method.Invoke($null, @($Path, $mode))
        return
    }
    $chmodMode = if ($Directory) { '700' } else { '600' }
    & chmod $chmodMode $Path
    if ($LASTEXITCODE -ne 0) {
        throw "chmod failed for $Path"
    }
}

function New-AxonPrivateDirectory {
    param([Parameter(Mandatory)][string]$Path)
    if (Test-Path -LiteralPath $Path -PathType Container) {
        return
    }
    $parent = [System.IO.Directory]::GetParent($Path)
    if ($null -ne $parent -and -not (Test-Path -LiteralPath $parent.FullName -PathType Container)) {
        New-AxonPrivateDirectory -Path $parent.FullName
    }
    [void][System.IO.Directory]::CreateDirectory($Path)
    Set-AxonPrivateMode -Path $Path -Directory
}

function Initialize-AxonVaultScratch {
    param([Parameter(Mandatory)][string]$WorkDir)
    if (Test-Path -LiteralPath $WorkDir) {
        Remove-Item -LiteralPath $WorkDir -Recurse -Force
    }
    New-AxonPrivateDirectory -Path $AxonTmpDir
    New-AxonPrivateDirectory -Path $WorkDir
    New-AxonPrivateDirectory -Path (Join-Path $WorkDir 'archive')
}

function Invoke-Axon7Zip {
    param(
        [Parameter(Mandatory)][string]$SevenZip,
        [Parameter(Mandatory)][string]$WorkingDirectory,
        [Parameter(Mandatory)][AllowEmptyString()][string]$Password,
        [Parameter(Mandatory)][string[]]$Arguments
    )
    Push-Location -LiteralPath $WorkingDirectory
    try {
        $Password | & $SevenZip @Arguments 2>&1 | Out-Null
        return $LASTEXITCODE
    }
    finally {
        Pop-Location
    }
}

function Invoke-AxonVaultExtract {
    param(
        [Parameter(Mandatory)][string]$SevenZip,
        [Parameter(Mandatory)][string]$Password
    )
    $code = Invoke-Axon7Zip -SevenZip $SevenZip -WorkingDirectory $AxonRoot -Password $Password `
        -Arguments @('x', '-y', '-o!tmp/vault-work/archive', '!ref/vault.7z')
    if ($code -ne 0) {
        Write-AxonError -Message 'wrong password or damaged archive: !ref/vault.7z'
        return $false
    }
    return $true
}

function Invoke-AxonVaultPackArchive {
    param(
        [Parameter(Mandatory)][string]$SevenZip,
        [Parameter(Mandatory)][string]$Password
    )
    $folders = @()
    foreach ($env in $AxonEnvironments) {
        $envDir = Join-Path $AxonVaultDir $env
        if (Test-Path -LiteralPath $envDir -PathType Container) {
            $folders += $env
        }
    }
    $packArgs = @('a', '-t7z', '-mhe=on', '-p', '../../!tmp/vault-work/vault.7z') + $folders
    $code = Invoke-Axon7Zip -SevenZip $SevenZip -WorkingDirectory $AxonVaultDir -Password $Password -Arguments $packArgs
    if ($code -ne 0) {
        Write-AxonError -Message '7-Zip failed to pack the vault'
        return $false
    }
    $code = Invoke-Axon7Zip -SevenZip $SevenZip -WorkingDirectory $AxonRoot -Password $Password `
        -Arguments @('t', '!tmp/vault-work/vault.7z')
    if ($code -ne 0) {
        Write-AxonError -Message 'the new archive could not be verified'
        return $false
    }
    return $true
}

function Get-AxonVaultHashes {
    param([Parameter(Mandatory)][string]$Root)
    $result = [System.Collections.Generic.List[string]]::new()
    foreach ($env in $AxonEnvironments) {
        $envDir = Join-Path $Root $env
        if (Test-Path -LiteralPath $envDir -PathType Container) {
            $fullEnv = [System.IO.Path]::GetFullPath($envDir)
            $prefix = $fullEnv.TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
            $files = Get-ChildItem -LiteralPath $envDir -Recurse -File -Force
            foreach ($file in $files) {
                $full = [System.IO.Path]::GetFullPath($file.FullName)
                $rel = "$env/" + $full.Substring($prefix.Length).Replace('\', '/')
                $hash = Get-AxonSha256 -Path $file.FullName
                $result.Add("$rel`t$hash")
            }
        }
    }
    return $result.ToArray()
}

function Get-AxonVaultComparison {
    param(
        [Parameter(Mandatory)][string]$ArchiveRoot,
        [Parameter(Mandatory)][string]$DiskRoot
    )
    $archive = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::Ordinal)
    foreach ($entry in @(Get-AxonVaultHashes -Root $ArchiveRoot)) {
        $parts = $entry -split "`t", 2
        $archive[$parts[0]] = $parts[1]
    }
    $disk = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::Ordinal)
    foreach ($entry in @(Get-AxonVaultHashes -Root $DiskRoot)) {
        $parts = $entry -split "`t", 2
        $disk[$parts[0]] = $parts[1]
    }
    $paths = [System.Collections.Generic.List[string]]::new()
    foreach ($p in $archive.Keys) {
        $paths.Add($p)
    }
    foreach ($p in $disk.Keys) {
        if (-not $archive.ContainsKey($p)) {
            $paths.Add($p)
        }
    }
    $paths.Sort([System.StringComparer]::Ordinal)
    $out = [System.Collections.Generic.List[string]]::new()
    foreach ($p in $paths) {
        $inArchive = $archive.ContainsKey($p)
        $inDisk = $disk.ContainsKey($p)
        if ($inArchive -and $inDisk) {
            if ($archive[$p] -cne $disk[$p]) {
                $out.Add("differs: $p")
            }
        }
        elseif ($inArchive) {
            $out.Add("only in archive: $p")
        }
        else {
            $out.Add("only on disk: $p")
        }
    }
    return $out.ToArray()
}

function Get-AxonVaultFileCount {
    param([Parameter(Mandatory)][string]$Root)
    $count = 0
    foreach ($env in $AxonEnvironments) {
        $envDir = Join-Path $Root $env
        if (Test-Path -LiteralPath $envDir -PathType Container) {
            $count += @(Get-ChildItem -LiteralPath $envDir -Recurse -File -Force).Count
        }
    }
    return $count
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
    [System.IO.File]::Create($tmp).Dispose()
    Set-AxonPrivateMode -Path $tmp
    [System.IO.File]::WriteAllText($tmp, $content, [System.Text.UTF8Encoding]::new($false))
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
    New-AxonPrivateDirectory -Path $dir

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
        $envScope = @(Resolve-AxonEnvironment -Value $envValue -Script './vault.ps1')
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
    $work = Join-Path $AxonTmpDir 'vault-work'
    try {
        Initialize-AxonVaultScratch -WorkDir $work
        if (-not [System.IO.File]::Exists($AxonVaultArchive)) {
            Write-AxonError -Message 'no archive at !ref/vault.7z'
            return 1
        }
        $sevenZip = Find-Axon7Zip
        if ($null -eq $sevenZip) {
            return 1
        }
        $password = Read-AxonPassword -Prompt 'Vault password'
        if ($null -eq $password) {
            return 1
        }
        if (-not (Invoke-AxonVaultExtract -SevenZip $sevenZip -Password $password)) {
            return 1
        }
        $archiveRoot = Join-Path $work 'archive'
        $lines = @(Get-AxonVaultComparison -ArchiveRoot $archiveRoot -DiskRoot $AxonVaultDir)
        foreach ($line in $lines) {
            Write-VaultLine -Text $line
        }
        if (-not $Force) {
            foreach ($line in $lines) {
                if ($line.StartsWith('differs: ', [System.StringComparison]::Ordinal) -or
                    $line.StartsWith('only on disk: ', [System.StringComparison]::Ordinal)) {
                    Write-AxonError -Message 'refusing to overwrite; pack these changes first or pass -Force'
                    return 1
                }
            }
        }
        $count = Get-AxonVaultFileCount -Root $archiveRoot
        New-AxonPrivateDirectory -Path $AxonVaultDir
        foreach ($env in $AxonEnvironments) {
            $src = Join-Path $archiveRoot $env
            $dest = Join-Path $AxonVaultDir $env
            if (Test-Path -LiteralPath $dest) {
                Remove-Item -LiteralPath $dest -Recurse -Force
            }
            if (Test-Path -LiteralPath $src -PathType Container) {
                Move-Item -LiteralPath $src -Destination $dest
                Set-AxonPrivateMode -Path $dest -Directory
                if (-not $IsWindows) {
                    $dirs = Get-ChildItem -LiteralPath $dest -Recurse -Directory -Force
                    foreach ($dir in $dirs) {
                        Set-AxonPrivateMode -Path $dir.FullName -Directory
                    }
                    $files = Get-ChildItem -LiteralPath $dest -Recurse -File -Force
                    foreach ($file in $files) {
                        Set-AxonPrivateMode -Path $file.FullName
                    }
                }
            }
        }
        Write-VaultLine -Text ("unpacked {0} files into !ref/vault/" -f $count)
        return 0
    }
    finally {
        if (Test-Path -LiteralPath $work) {
            Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

function Read-VaultNewPassword {
    $first = Read-AxonPassword -Prompt 'New vault password'
    if ($null -eq $first) {
        return $null
    }
    $repeat = Read-AxonPassword -Prompt 'Repeat new vault password'
    if ($null -eq $repeat) {
        return $null
    }
    if ($first -cne $repeat) {
        Write-AxonError -Message 'the passwords differ'
        return $null
    }
    return $first
}

function Invoke-VaultPack {
    param([string[]]$CommandArgs)
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-VaultUsage -Message "unknown option '$arg' for pack"
        }
        Exit-VaultUsage -Message "unexpected argument '$arg'"
    }
    $work = Join-Path $AxonTmpDir 'vault-work'
    try {
        Initialize-AxonVaultScratch -WorkDir $work
        $anyEnv = $false
        foreach ($env in $AxonEnvironments) {
            $envDir = Join-Path $AxonVaultDir $env
            if (Test-Path -LiteralPath $envDir -PathType Container) {
                $anyEnv = $true
            }
        }
        if (-not $anyEnv) {
            Write-AxonError -Message 'nothing to pack: run vault init'
            return 1
        }
        $sevenZip = Find-Axon7Zip
        if ($null -eq $sevenZip) {
            return 1
        }
        $password = $null
        $currentPassword = $null
        if ([System.IO.File]::Exists($AxonVaultArchive)) {
            if ($NewPassword) {
                $currentPassword = Read-AxonPassword -Prompt 'Current vault password'
            }
            else {
                $currentPassword = Read-AxonPassword -Prompt 'Vault password'
            }
            if ($null -eq $currentPassword) {
                return 1
            }
            if (-not (Invoke-AxonVaultExtract -SevenZip $sevenZip -Password $currentPassword)) {
                return 1
            }
            $archiveRoot = Join-Path $work 'archive'
            $lines = @(Get-AxonVaultComparison -ArchiveRoot $archiveRoot -DiskRoot $AxonVaultDir)
            foreach ($line in $lines) {
                Write-VaultLine -Text $line
            }
            if (-not $Force) {
                foreach ($line in $lines) {
                    if ($line.StartsWith('only in archive: ', [System.StringComparison]::Ordinal)) {
                        Write-AxonError -Message 'refusing to drop files that are only in the archive; run vault unpack first or pass -Force'
                        return 1
                    }
                }
            }
            if ($NewPassword) {
                $password = Read-VaultNewPassword
                if ($null -eq $password) {
                    return 1
                }
            }
            else {
                $password = $currentPassword
            }
        }
        else {
            $password = Read-VaultNewPassword
            if ($null -eq $password) {
                return 1
            }
        }
        if (-not (Invoke-AxonVaultPackArchive -SevenZip $sevenZip -Password $password)) {
            return 1
        }
        $count = Get-AxonVaultFileCount -Root $AxonVaultDir
        $staged = Join-Path $work 'vault.7z'
        Set-AxonPrivateMode -Path $staged
        Move-Item -LiteralPath $staged -Destination $AxonVaultArchive -Force
        Write-VaultLine -Text ("packed {0} files into !ref/vault.7z" -f $count)
        return 0
    }
    finally {
        if (Test-Path -LiteralPath $work) {
            Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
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
    $work = Join-Path $AxonTmpDir 'vault-work'
    try {
        Initialize-AxonVaultScratch -WorkDir $work
        if (-not [System.IO.File]::Exists($AxonVaultArchive)) {
            Write-AxonError -Message 'no archive at !ref/vault.7z'
            return 1
        }
        $sevenZip = Find-Axon7Zip
        if ($null -eq $sevenZip) {
            return 1
        }
        $password = Read-AxonPassword -Prompt 'Vault password'
        if ($null -eq $password) {
            return 1
        }
        if (-not (Invoke-AxonVaultExtract -SevenZip $sevenZip -Password $password)) {
            return 1
        }
        $archiveRoot = Join-Path $work 'archive'
        $lines = @(Get-AxonVaultComparison -ArchiveRoot $archiveRoot -DiskRoot $AxonVaultDir)
        if ($lines.Count -eq 0) {
            Write-VaultLine -Text 'the vault matches !ref/vault.7z'
            return 0
        }
        foreach ($line in $lines) {
            Write-VaultLine -Text $line
        }
        return 3
    }
    finally {
        if (Test-Path -LiteralPath $work) {
            Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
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
    if ($Force) {
        Exit-VaultUsage -Message "unknown command '-Force'"
    }
    if ($NewPassword) {
        Exit-VaultUsage -Message "unknown command '-NewPassword'"
    }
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
$exitCode = 0
switch -CaseSensitive ($command) {
    'init' {
        Invoke-VaultInit -CommandArgs $commandArgs
        $exitCode = 0
    }
    'unpack' {
        $exitCode = Invoke-VaultUnpack -CommandArgs $commandArgs
    }
    'pack' {
        $exitCode = Invoke-VaultPack -CommandArgs $commandArgs
    }
    'check' {
        $exitCode = Invoke-VaultCheck -CommandArgs $commandArgs
    }
    default {
        Exit-VaultUsage -Message "unknown command '$command'"
    }
}
exit $exitCode
