#Requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$AxonRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$AxonVaultDir = "$AxonRoot/!ref/vault"
$AxonVaultArchive = "$AxonRoot/!ref/vault.7z"
$AxonTmpDir = "$AxonRoot/!tmp"
$AxonDockerDir = "$AxonRoot/docker"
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

function Get-AxonCertDir {
    if (-not [string]::IsNullOrEmpty($env:AXON_CERT_DIR)) {
        return $env:AXON_CERT_DIR
    }
    return (Join-Path $AxonDockerDir 'shared/nginx/certs')
}

function Find-AxonOpenSsl {
    if (-not [string]::IsNullOrEmpty($env:AXON_OPENSSL)) {
        return $env:AXON_OPENSSL
    }
    $command = Get-Command -Name 'openssl' -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    if ($null -ne $command) {
        return $command.Source
    }
    $roots = @()
    if (-not [string]::IsNullOrEmpty($env:ProgramFiles)) {
        $roots += $env:ProgramFiles
    }
    if (-not [string]::IsNullOrEmpty($env:ProgramW6432)) {
        if ($roots -notcontains $env:ProgramW6432) {
            $roots += $env:ProgramW6432
        }
    }
    foreach ($root in $roots) {
        foreach ($rel in @('Git/usr/bin/openssl.exe', 'Git/mingw64/bin/openssl.exe')) {
            $candidate = Join-Path $root $rel
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                return $candidate
            }
        }
    }
    Write-AxonError -Message 'openssl not found: install OpenSSL (or Git for Windows) or set AXON_OPENSSL'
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

function Find-AxonDocker {
    if (-not [string]::IsNullOrEmpty($env:AXON_DOCKER)) {
        return $env:AXON_DOCKER
    }
    $command = Get-Command -Name 'docker' -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    if ($null -ne $command) {
        return $command.Source
    }
    Write-AxonError -Message 'docker not found: install Docker or set AXON_DOCKER'
    return $null
}

function Get-AxonComposeFiles {
    param([Parameter(Mandatory)][string]$Environment)
    $base = Join-Path $AxonDockerDir 'docker-compose.yml'
    $overlay = Join-Path $AxonDockerDir "docker-compose.$Environment.yml"
    if (-not [System.IO.File]::Exists($base)) {
        Write-AxonError -Message 'compose file not found: docker/docker-compose.yml'
        return $null
    }
    if (-not [System.IO.File]::Exists($overlay)) {
        Write-AxonError -Message "compose file not found: docker/docker-compose.$Environment.yml"
        return $null
    }
    return @('-f', 'docker/docker-compose.yml', '-f', "docker/docker-compose.$Environment.yml")
}

function Invoke-AxonCompose {
    param(
        [Parameter(Mandatory)][string]$Environment,
        [string[]]$Arguments = @()
    )
    $files = Get-AxonComposeFiles -Environment $Environment
    if ($null -eq $files) {
        $global:LASTEXITCODE = 1
        return
    }
    $docker = Find-AxonDocker
    if ($null -eq $docker) {
        $global:LASTEXITCODE = 1
        return
    }
    $hadEnv = Test-Path -LiteralPath 'Env:AXON_ENV'
    $savedEnv = $null
    if ($hadEnv) {
        $savedEnv = [string]$env:AXON_ENV
    }
    $code = 0
    Push-Location -LiteralPath $AxonRoot
    try {
        $env:AXON_ENV = $Environment
        $composeArgs = @('compose', '-f', 'docker/docker-compose.yml', '-f', "docker/docker-compose.$Environment.yml")
        if ($null -ne $Arguments) {
            $composeArgs += $Arguments
        }
        & $docker @composeArgs
        $code = $LASTEXITCODE
    }
    finally {
        Pop-Location
        if ($hadEnv) {
            $env:AXON_ENV = $savedEnv
        }
        else {
            Remove-Item -LiteralPath 'Env:AXON_ENV' -ErrorAction SilentlyContinue
        }
    }
    $global:LASTEXITCODE = $code
}

function Invoke-AxonDockerExec {
    param([string[]]$Arguments = @())
    $docker = Find-AxonDocker
    if ($null -eq $docker) {
        $global:LASTEXITCODE = 1
        return
    }
    $execArgs = @('exec')
    if ($null -ne $Arguments) {
        $execArgs += $Arguments
    }
    & $docker @execArgs
    $global:LASTEXITCODE = $LASTEXITCODE
}

function Confirm-AxonAction {
    param(
        [Parameter(Mandatory)][string]$Prompt,
        [Parameter(Mandatory)][string]$Expected
    )
    $line = $null
    if ([Console]::IsInputRedirected) {
        [Console]::Error.Write("${Prompt}: ")
        $line = [Console]::In.ReadLine()
    }
    else {
        $line = Read-Host -Prompt $Prompt
    }
    if ($null -eq $line) {
        Write-AxonError -Message 'confirmation did not match; aborted'
        return $false
    }
    if ($line.EndsWith("`r")) {
        $line = $line.Substring(0, $line.Length - 1)
    }
    if ($line -ceq $Expected) {
        return $true
    }
    Write-AxonError -Message 'confirmation did not match; aborted'
    return $false
}

function Test-AxonPostgresEnvironment {
    param(
        [Parameter(Mandatory)][string]$Expected,
        [switch]$Required
    )
    $docker = Find-AxonDocker
    if ($null -eq $docker) {
        return $false
    }
    # Empty pipeline input gives docker a closed stdin, as `</dev/null` does in common.sh,
    # so it can never consume a confirmation line piped to the script.
    if ($Required) {
        $out = @() | & $docker 'inspect' '--type' 'container' '--format' '{{.State.Running}}|{{index .Config.Labels "axon.env"}}' 'axon-postgres' 2>$null
        $code = $LASTEXITCODE
        if ($code -ne 0) {
            Write-AxonError -Message "axon-postgres container not found; start the $Expected stack with ./compose.ps1 up $Expected"
            return $false
        }
        $actual = (@($out) -join "`n").TrimEnd("`r", "`n")
        $index = $actual.IndexOf('|')
        $running = ''
        $label = ''
        if ($index -ge 0) {
            $running = $actual.Substring(0, $index)
            $label = $actual.Substring($index + 1)
        }
        if ($running -cne 'true') {
            Write-AxonError -Message "axon-postgres is not running; start the $Expected stack with ./compose.ps1 up $Expected"
            return $false
        }
        if ([string]::IsNullOrEmpty($label) -or $label -ceq '<no value>') {
            Write-AxonError -Message "axon-postgres has no axon.env label; recreate the $Expected stack with ./compose.ps1 up $Expected"
            return $false
        }
        if ($label -cne $Expected) {
            Write-AxonError -Message "axon-postgres belongs to '$label', not '$Expected'; stop that stack first"
            return $false
        }
        return $true
    }
    $out = @() | & $docker 'inspect' '--type' 'container' '--format' '{{index .Config.Labels "axon.env"}}' 'axon-postgres' 2>$null
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        return $true
    }
    $actual = (@($out) -join "`n").TrimEnd("`r", "`n")
    if ([string]::IsNullOrEmpty($actual) -or $actual -ceq '<no value>' -or $actual -ceq $Expected) {
        return $true
    }
    Write-AxonError -Message "axon-postgres belongs to '$actual', not '$Expected'; stop that stack first"
    return $false
}

function Invoke-AxonLocalPostgres {
    param(
        [Parameter(Mandatory)][string]$Database,
        [Parameter(Mandatory)][string]$Tool,
        [string[]]$Arguments = @()
    )
    $docker = Find-AxonDocker
    if ($null -eq $docker) {
        $global:LASTEXITCODE = 1
        return
    }
    $script = 'db="$1"; tool="$2"; shift 2; if [ "$tool" = psql ]; then exec psql -X -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$db" "$@"; fi; export PGUSER="$POSTGRES_USER" PGDATABASE="$db"; exec "$tool" "$@"'
    $execArgs = @('exec', '-i')
    if ((-not [Console]::IsInputRedirected) -and (-not [Console]::IsOutputRedirected)) {
        $execArgs += '-t'
    }
    $execArgs += @('axon-postgres', 'sh', '-c', $script, 'sh', $Database, $Tool)
    if ($null -ne $Arguments) {
        $execArgs += $Arguments
    }
    & $docker @execArgs
    $global:LASTEXITCODE = $LASTEXITCODE
}


function Invoke-AxonProcessStream {
    param(
        [Parameter(Mandatory)][string]$FilePath,
        [string[]]$Arguments = @(),
        [AllowEmptyString()][string]$InputPath = '',
        [AllowEmptyString()][string]$OutputPath = ''
    )
    $launchFile = $FilePath
    $launchArgs = @()
    if ($null -ne $Arguments) {
        $launchArgs = @($Arguments)
    }
    if ((-not [string]::IsNullOrEmpty($env:AXON_TEST_BASH)) -and
        $FilePath.EndsWith('.ps1', [System.StringComparison]::OrdinalIgnoreCase)) {
        $bashPath = $FilePath.Substring(0, $FilePath.Length - 4)
        if ([System.IO.File]::Exists($bashPath)) {
            $launchFile = $env:AXON_TEST_BASH
            $launchArgs = @($bashPath) + $launchArgs
        }
    }
    $startInfo = [System.Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $launchFile
    $startInfo.UseShellExecute = $false
    $startInfo.RedirectStandardInput = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    $startInfo.CreateNoWindow = $true
    foreach ($arg in $launchArgs) {
        [void]$startInfo.ArgumentList.Add([string]$arg)
    }
    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $startInfo
    $inStream = $null
    $outStream = $null
    $disposeOut = $false
    $code = 1
    try {
        [void]$process.Start()
        if (-not [string]::IsNullOrEmpty($OutputPath)) {
            $outStream = [System.IO.File]::Open($OutputPath, [System.IO.FileMode]::Create, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
            $disposeOut = $true
        }
        else {
            $outStream = [Console]::OpenStandardOutput()
        }
        $errStream = [Console]::OpenStandardError()
        $stdoutTask = $process.StandardOutput.BaseStream.CopyToAsync($outStream)
        $stderrTask = $process.StandardError.BaseStream.CopyToAsync($errStream)
        if (-not [string]::IsNullOrEmpty($InputPath)) {
            $inStream = [System.IO.File]::OpenRead($InputPath)
            $stdinTask = $inStream.CopyToAsync($process.StandardInput.BaseStream)
            [void]$stdinTask.GetAwaiter().GetResult()
            $inStream.Dispose()
            $inStream = $null
        }
        $process.StandardInput.Close()
        $process.WaitForExit()
        [void]$stdoutTask.GetAwaiter().GetResult()
        [void]$stderrTask.GetAwaiter().GetResult()
        $code = $process.ExitCode
    }
    finally {
        if ($null -ne $inStream) {
            $inStream.Dispose()
        }
        if ($null -ne $outStream -and $disposeOut) {
            $outStream.Dispose()
        }
        $process.Dispose()
    }
    $global:LASTEXITCODE = $code
}

function Invoke-AxonLocalPostgresStream {
    param(
        [Parameter(Mandatory)][string]$Database,
        [Parameter(Mandatory)][string]$Tool,
        [AllowEmptyString()][string]$InputPath = '',
        [AllowEmptyString()][string]$OutputPath = '',
        [string[]]$Arguments = @()
    )
    $docker = Find-AxonDocker
    if ($null -eq $docker) {
        $global:LASTEXITCODE = 1
        return
    }
    $script = 'db="$1"; tool="$2"; shift 2; if [ "$tool" = psql ]; then exec psql -X -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$db" "$@"; fi; export PGUSER="$POSTGRES_USER" PGDATABASE="$db"; exec "$tool" "$@"'
    $execArgs = @('exec', '-i', 'axon-postgres', 'sh', '-c', $script, 'sh', $Database, $Tool)
    if ($null -ne $Arguments) {
        $execArgs += $Arguments
    }
    Invoke-AxonProcessStream -FilePath $docker -Arguments $execArgs -InputPath $InputPath -OutputPath $OutputPath
}
