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
        # -p, because an exported COMPOSE_PROJECT_NAME outranks the file's `name:` and `down`
        # would then act on that project.
        $composeArgs = @('compose', '-p', 'axon', '-f', 'docker/docker-compose.yml', '-f', "docker/docker-compose.$Environment.yml")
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
        [AllowEmptyString()][string]$OutputPath = '',
        [AllowEmptyString()][string]$ErrorPath = ''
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
    $errOutStream = $null
    $disposeOut = $false
    $disposeErr = $false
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
        if (-not [string]::IsNullOrEmpty($ErrorPath)) {
            $errOutStream = [System.IO.File]::Open($ErrorPath, [System.IO.FileMode]::Create, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
            $disposeErr = $true
        }
        else {
            $errOutStream = [Console]::OpenStandardError()
        }
        $stdoutTask = $process.StandardOutput.BaseStream.CopyToAsync($outStream)
        $stderrTask = $process.StandardError.BaseStream.CopyToAsync($errOutStream)
        if (-not [string]::IsNullOrEmpty($InputPath)) {
            $inStream = [System.IO.File]::OpenRead($InputPath)
        }
        # A child that fails early closes its stdin. Its own error and exit code are the answer
        # then, not the broken pipe.
        try {
            if ($null -ne $inStream) {
                [void]$inStream.CopyToAsync($process.StandardInput.BaseStream).GetAwaiter().GetResult()
            }
            $process.StandardInput.Close()
        }
        catch [System.IO.IOException] {
            Write-Debug 'the child closed its input early'
        }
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
        if ($null -ne $errOutStream -and $disposeErr) {
            $errOutStream.Dispose()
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
        [string[]]$Arguments = @(),
        [AllowEmptyString()][string]$ErrorPath = ''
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
    Invoke-AxonProcessStream -FilePath $docker -Arguments $execArgs -InputPath $InputPath -OutputPath $OutputPath -ErrorPath $ErrorPath
}


function Test-AxonDevLoopbackHost {
    param([Parameter(Mandatory)][string]$HostName)
    $hostText = $HostName.Trim()
    if ($hostText.StartsWith('[') -and $hostText.EndsWith(']')) {
        $hostText = $hostText.Substring(1, $hostText.Length - 2)
    }
    $lower = $hostText.ToLowerInvariant()
    if ($lower -ceq 'localhost') {
        return $true
    }
    $address = $null
    if ([System.Net.IPAddress]::TryParse($hostText, [ref]$address)) {
        return [System.Net.IPAddress]::IsLoopback($address)
    }
    return $false
}

function Read-AxonDevDb {
    $file = Join-Path (Join-Path $AxonRoot 'backend') 'config/development.toml'
    if (-not [System.IO.File]::Exists($file)) {
        Write-AxonError -Message 'development config not found: backend/config/development.toml'
        return $false
    }
    $text = [System.IO.File]::ReadAllText($file)
    if ($text.Length -gt 0 -and $text[0] -eq [char]0xFEFF) {
        $text = $text.Substring(1)
    }
    $inDb = $false
    $seenDb = $false
    $urlSeen = $false
    $url = ''
    foreach ($raw in ($text -split "`n")) {
        $trimmed = $raw.TrimEnd("`r").Trim()
        if ($trimmed.Length -eq 0 -or $trimmed.StartsWith('#')) {
            continue
        }
        if ($trimmed -cmatch '^\[([^\]]*)\]') {
            $header = $Matches[1].Trim()
            if ($header -ceq 'database') {
                if ($seenDb) {
                    Write-AxonError -Message 'ambiguous [database] section in backend/config/development.toml'
                    return $false
                }
                $seenDb = $true
                $inDb = $true
            }
            else {
                $inDb = $false
            }
            continue
        }
        if ($inDb -and ($trimmed -cmatch '^url\s*=')) {
            if ($urlSeen) {
                Write-AxonError -Message 'ambiguous [database].url in backend/config/development.toml'
                return $false
            }
            $value = $trimmed.Substring($trimmed.IndexOf('=') + 1).Trim()
            $trailing = ''
            if ($value.StartsWith('"')) {
                $rest = $value.Substring(1)
                $end = $rest.IndexOf('"')
                if ($end -lt 0) {
                    Write-AxonError -Message 'malformed [database].url in backend/config/development.toml'
                    return $false
                }
                $url = $rest.Substring(0, $end)
                $trailing = $rest.Substring($end + 1)
            }
            elseif ($value.StartsWith("'")) {
                $rest = $value.Substring(1)
                $end = $rest.IndexOf("'")
                if ($end -lt 0) {
                    Write-AxonError -Message 'malformed [database].url in backend/config/development.toml'
                    return $false
                }
                $url = $rest.Substring(0, $end)
                $trailing = $rest.Substring($end + 1)
            }
            else {
                Write-AxonError -Message 'malformed [database].url in backend/config/development.toml'
                return $false
            }
            if ($url.Contains('\')) {
                Write-AxonError -Message 'malformed [database].url in backend/config/development.toml'
                return $false
            }
            $trailing = $trailing.Trim()
            if ($trailing.Length -gt 0 -and (-not $trailing.StartsWith('#'))) {
                Write-AxonError -Message 'malformed [database].url in backend/config/development.toml'
                return $false
            }
            $urlSeen = $true
        }
    }
    if ((-not $seenDb) -or (-not $urlSeen) -or [string]::IsNullOrEmpty($url)) {
        Write-AxonError -Message 'missing [database].url in backend/config/development.toml'
        return $false
    }
    $scheme = ''
    $rest = ''
    if ($url.StartsWith('postgres://', [System.StringComparison]::Ordinal)) {
        $scheme = 'postgres'
        $rest = $url.Substring(11)
    }
    elseif ($url.StartsWith('postgresql://', [System.StringComparison]::Ordinal)) {
        $scheme = 'postgresql'
        $rest = $url.Substring(13)
    }
    else {
        Write-AxonError -Message 'development database URL must use postgres:// or postgresql://'
        return $false
    }
    if ($url.Contains('?') -or $url.Contains('#')) {
        Write-AxonError -Message 'development database URL is malformed'
        return $false
    }
    $slash = $rest.IndexOf('/')
    if ($slash -lt 0) {
        Write-AxonError -Message 'development database URL is malformed'
        return $false
    }
    $authority = $rest.Substring(0, $slash)
    $path = $rest.Substring($slash + 1)
    if ($path.Length -eq 0 -or $path.Contains('/')) {
        Write-AxonError -Message 'development database URL is malformed'
        return $false
    }
    if ($authority.Contains('@')) {
        Write-AxonError -Message 'development database URL must not include credentials'
        return $false
    }
    $hostName = ''
    $portText = ''
    if ($authority.StartsWith('[')) {
        $close = $authority.IndexOf(']')
        if ($close -lt 0) {
            Write-AxonError -Message 'development database URL is malformed'
            return $false
        }
        $inside = $authority.Substring(1, $close - 1)
        $hostName = "[$inside]"
        $after = $authority.Substring($close + 1)
        if ($after.Length -gt 0) {
            if (-not $after.StartsWith(':')) {
                Write-AxonError -Message 'development database URL is malformed'
                return $false
            }
            $portText = $after.Substring(1)
            if ($portText.Length -eq 0) {
                Write-AxonError -Message 'development database URL has an invalid port'
                return $false
            }
        }
    }
    else {
        $firstColon = $authority.IndexOf(':')
        if ($firstColon -ge 0) {
            if ($authority.IndexOf(':', $firstColon + 1) -ge 0) {
                Write-AxonError -Message 'development database URL is malformed'
                return $false
            }
            $hostName = $authority.Substring(0, $firstColon)
            $portText = $authority.Substring($firstColon + 1)
            if ($portText.Length -eq 0) {
                Write-AxonError -Message 'development database URL has an invalid port'
                return $false
            }
        }
        else {
            $hostName = $authority
        }
    }
    if ($hostName.Length -eq 0 -or $hostName -ceq '[]') {
        Write-AxonError -Message 'development database URL has no host'
        return $false
    }
    $portNumber = 5432
    if ($portText.Length -gt 0) {
        if ($portText -cnotmatch '^[0-9]{1,5}$') {
            Write-AxonError -Message 'development database URL has an invalid port'
            return $false
        }
        $portNumber = [int]$portText
        if ($portNumber -lt 1 -or $portNumber -gt 65535) {
            Write-AxonError -Message 'development database URL has an invalid port'
            return $false
        }
    }
    if (-not (Test-AxonDevLoopbackHost -HostName $hostName)) {
        Write-AxonError -Message 'development database URL must use a loopback host'
        return $false
    }
    if ($path -cnotmatch '^[A-Za-z0-9_][A-Za-z0-9_-]*$' -or $path.Length -gt 63) {
        Write-AxonError -Message 'development database URL has an invalid database name'
        return $false
    }
    $lowerDb = $path.ToLowerInvariant()
    if ($lowerDb -ceq 'postgres' -or $lowerDb -ceq 'zitadel' -or $lowerDb.StartsWith('template', [System.StringComparison]::Ordinal)) {
        Write-AxonError -Message 'development database URL names a reserved database'
        return $false
    }
    $global:AxonDevDbScheme = $scheme
    $global:AxonDevDbHost = $hostName
    $global:AxonDevDbPort = $portNumber
    $global:AxonDevDbDatabase = $path
    $global:AxonDevDbUrl = $url
    return $true
}

function Get-AxonDevDbUrl {
    if (-not (Read-AxonDevDb)) {
        return $null
    }
    return $global:AxonDevDbUrl
}

function Test-AxonDevPort {
    param([Parameter(Mandatory)][int]$Port)
    $docker = Find-AxonDocker
    if ($null -eq $docker) {
        return $false
    }
    $out = @() | & $docker 'port' 'axon-postgres' '5432/tcp' 2>$null
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        return $false
    }
    foreach ($line in @($out)) {
        $trimmed = ([string]$line).Trim()
        if ($trimmed.Length -eq 0) {
            continue
        }
        $colon = $trimmed.LastIndexOf(':')
        if ($colon -lt 0) {
            continue
        }
        $published = $trimmed.Substring($colon + 1)
        if ($published -cne [string]$Port) {
            continue
        }
        $hostName = $trimmed.Substring(0, $colon)
        if (Test-AxonDevLoopbackHost -HostName $hostName) {
            return $true
        }
    }
    return $false
}
