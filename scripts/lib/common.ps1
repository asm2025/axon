#Requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$AxonRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$AxonVaultDir = "$AxonRoot/!ref/vault"
$AxonVaultArchive = "$AxonRoot/!ref/vault.7z"
$AxonTmpDir = "$AxonRoot/!tmp"
$AxonEnvironments = @('development', 'qa', 'production')

function Write-AxonError {
    param([Parameter(Mandatory)][string]$Message)
    [Console]::Error.WriteLine("error: $Message")
}

function Exit-AxonUsage {
    param(
        [Parameter(Mandatory)][string]$Script,
        [Parameter(Mandatory)][string]$Message
    )
    Write-AxonError -Message $Message
    [Console]::Error.WriteLine("Run '$Script help' for usage.")
    exit 2
}

function Resolve-AxonPath {
    param([Parameter(Mandatory)][string]$Path)
    return $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
}

function Resolve-AxonEnvironment {
    param(
        [AllowEmptyString()][string]$Value = '',
        [string]$Script = ''
    )
    if ($AxonEnvironments -ccontains $Value) {
        return $Value
    }
    if ([string]::IsNullOrEmpty($Script)) {
        $entry = ''
        $stack = Get-PSCallStack
        for ($i = $stack.Count - 1; $i -ge 0; $i--) {
            if (-not [string]::IsNullOrEmpty($stack[$i].ScriptName)) {
                $entry = $stack[$i].ScriptName
                break
            }
        }
        if ([string]::IsNullOrEmpty($entry)) {
            $entry = $PSCommandPath
        }
        $Script = './' + [System.IO.Path]::GetFileName($entry)
    }
    Exit-AxonUsage -Script $Script -Message "unknown environment '$Value'; expected development, qa or production"
}

function Get-AxonVaultValue {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Key
    )
    $resolved = Resolve-AxonPath -Path $Path
    if (-not [System.IO.File]::Exists($resolved)) {
        return $null
    }
    $text = [System.IO.File]::ReadAllText($resolved)
    if ($text.Length -gt 0 -and $text[0] -eq [char]0xFEFF) {
        $text = $text.Substring(1)
    }
    $lines = $text -split "`n"
    foreach ($line in $lines) {
        $clean = $line
        if ($clean.EndsWith("`r")) {
            $clean = $clean.Substring(0, $clean.Length - 1)
        }
        if ($clean.StartsWith("$Key=", [System.StringComparison]::Ordinal)) {
            return $clean.Substring($Key.Length + 1)
        }
    }
    return $null
}

function New-AxonRandomBase62 {
    param([Parameter(Mandatory)][int]$Length)
    $alphabet = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz'
    $builder = [System.Text.StringBuilder]::new()
    for ($i = 0; $i -lt $Length; $i++) {
        $index = [System.Security.Cryptography.RandomNumberGenerator]::GetInt32(62)
        [void]$builder.Append($alphabet[$index])
    }
    return $builder.ToString()
}

function New-AxonRandomBase64 {
    param([Parameter(Mandatory)][int]$Bytes)
    $buffer = [System.Security.Cryptography.RandomNumberGenerator]::GetBytes($Bytes)
    return [Convert]::ToBase64String($buffer)
}

function Get-AxonSha256 {
    param([Parameter(Mandatory)][string]$Path)
    $resolved = Resolve-AxonPath -Path $Path
    $stream = [System.IO.File]::OpenRead($resolved)
    try {
        $hash = [System.Security.Cryptography.SHA256]::HashData($stream)
    }
    finally {
        $stream.Dispose()
    }
    return ([System.BitConverter]::ToString($hash).Replace('-', '').ToLowerInvariant())
}

function Find-Axon7Zip {
    if (-not [string]::IsNullOrEmpty($env:AXON_7Z)) {
        return $env:AXON_7Z
    }
    foreach ($name in @('7z', '7zz')) {
        $command = Get-Command -Name $name -ErrorAction SilentlyContinue |
            Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
            Select-Object -First 1
        if ($null -ne $command) {
            return $command.Source
        }
    }
    if (-not [string]::IsNullOrEmpty($env:ProgramFiles)) {
        $candidate = Join-Path (Join-Path $env:ProgramFiles '7-Zip') '7z.exe'
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return $candidate
        }
    }
    Write-AxonError -Message '7-Zip not found: install it (winget install 7zip.7zip, brew install sevenzip, apt install 7zip) or set AXON_7Z'
    return $null
}

function Read-AxonPassword {
    param([Parameter(Mandatory)][string]$Prompt)
    $line = $null
    if ([Console]::IsInputRedirected) {
        [Console]::Error.Write("${Prompt}: ")
        $line = [Console]::In.ReadLine()
    }
    else {
        $secure = Read-Host -AsSecureString -Prompt $Prompt
        if ($null -ne $secure) {
            $bstr = [System.IntPtr]::Zero
            try {
                $bstr = [System.Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure)
                $line = [System.Runtime.InteropServices.Marshal]::PtrToStringUni($bstr)
            }
            finally {
                if ($bstr -ne [System.IntPtr]::Zero) {
                    [System.Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr)
                }
                $secure.Dispose()
            }
        }
    }
    if ($null -eq $line) {
        Write-AxonError -Message 'no password given'
        return $null
    }
    if ($line.EndsWith("`r")) {
        $line = $line.Substring(0, $line.Length - 1)
    }
    if ($line.Length -eq 0) {
        Write-AxonError -Message 'no password given'
        return $null
    }
    if ($line -match '[^\x20-\x7E]') {
        Write-AxonError -Message 'the password must be printable ASCII'
        return $null
    }
    return $line
}
