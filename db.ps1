#Requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts/lib/common.ps1')

$script:DbAdminUser = ''
$script:DbAdminPassword = ''
$script:DbAdminHost = ''
$script:DbAdminPort = ''
$script:DbAdminDatabase = ''
$script:DbAdminSslMode = ''

function Write-DbLine {
    param([AllowEmptyString()][string]$Text = '')
    [Console]::Out.Write("$Text`n")
}

function Show-DbHelp {
    $lines = @(
        'db: manage the axon database.',
        '',
        'USAGE',
        '  ./db.ps1 <command> [env] [options]',
        '',
        'COMMANDS',
        '  psql <env>              Open psql against the database (local container or ADMIN_DATABASE_URL).',
        '  backup <env>            Write a custom-format dump to !ref/backups/axon-<env>-<UTC>.dump.',
        '  restore <env> <file>    Restore a dump in one transaction; app services must be stopped.',
        '  drop <env> [-NoStop] [-Force]',
        '                          Empty schemas in place; development restarts its app services.',
        '  prepare                 Refresh backend/.sqlx from a scratch database.',
        '  test [arguments...]     Run cargo test in backend/ against the development database.',
        '  help                    Show this help.',
        '',
        'OPTIONS',
        '  env                     development, qa or production.',
        '  -Force                  drop: skip the typed confirmation in development and qa; refused in production.',
        '  -NoStop                 drop: qa and production require this assertion; unsupported in development.',
        '',
        'EXAMPLES',
        '  ./db.ps1 psql development',
        '  ./db.ps1 backup development',
        '  ./db.ps1 restore development ./axon-development-20260101T000000Z.dump',
        '  ./db.ps1 drop development',
        '  ./db.ps1 prepare',
        '  ./db.ps1 test -p axon-data',
        '',
        'EXIT CODES',
        '  0  success',
        '  1  refused guard, unconfirmed prompt or failure',
        '  2  usage error',
        '',
        'MORE',
        '  docs/scripts.md'
    )
    foreach ($line in $lines) {
        Write-DbLine -Text $line
    }
}

function Exit-DbUsage {
    param([Parameter(Mandatory)][string]$Message)
    Exit-AxonUsage -Script './db.ps1' -Message $Message
}

function Get-DbHostClass {
    param([Parameter(Mandatory)][string]$HostName)
    $lower = $HostName.ToLowerInvariant()
    if ($lower -ceq 'localhost' -or $lower -ceq 'localhost.') {
        return 'loopback'
    }
    $addr = $null
    if ([System.Net.IPAddress]::TryParse($HostName, [ref]$addr)) {
        if ($addr.IsIPv4MappedToIPv6) {
            $addr = $addr.MapToIPv4()
        }
        if ([System.Net.IPAddress]::IsLoopback($addr)) {
            return 'loopback'
        }
        if ($addr.Equals([System.Net.IPAddress]::Any) -or $addr.Equals([System.Net.IPAddress]::IPv6Any)) {
            return 'unspecified'
        }
        return 'other'
    }
    if ($HostName -match '^[0-9.]+$' -or $HostName.Contains(':')) {
        return 'invalid'
    }
    return 'other'
}

function Convert-DbUrlDecode {
    param([Parameter(Mandatory)][AllowEmptyString()][string]$Raw)
    $bytes = [System.Collections.Generic.List[byte]]::new()
    $i = 0
    while ($i -lt $Raw.Length) {
        $c = $Raw[$i]
        if ($c -eq [char]'%') {
            $hex = $Raw.Substring($i + 1, 2)
            $bytes.Add([Convert]::ToByte($hex, 16))
            $i += 3
        }
        else {
            $encoded = [System.Text.Encoding]::UTF8.GetBytes([string]$c)
            foreach ($b in $encoded) {
                $bytes.Add($b)
            }
            $i += 1
        }
    }
    return [System.Text.Encoding]::UTF8.GetString($bytes.ToArray())
}

function Get-DbAdminConfig {
    $url = [string]$env:ADMIN_DATABASE_URL
    if ([string]::IsNullOrEmpty($url)) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL is empty'
        return $false
    }
    if ($url -match '[\x00-\x20\x7F]') {
        Write-AxonError -Message 'ADMIN_DATABASE_URL contains whitespace or control characters'
        return $false
    }
    $i = 0
    while ($i -lt $url.Length) {
        if ($url[$i] -eq [char]'%') {
            if ($i + 2 -ge $url.Length) {
                Write-AxonError -Message 'ADMIN_DATABASE_URL has a malformed percent escape'
                return $false
            }
            $hex = $url.Substring($i + 1, 2)
            if ($hex -cnotmatch '^[0-9A-Fa-f]{2}$') {
                Write-AxonError -Message 'ADMIN_DATABASE_URL has a malformed percent escape'
                return $false
            }
            $value = [Convert]::ToInt32($hex, 16)
            if ($value -le 0x1F -or $value -eq 0x7F) {
                Write-AxonError -Message 'ADMIN_DATABASE_URL contains percent-encoded control bytes'
                return $false
            }
            $i += 3
        }
        else {
            $i += 1
        }
    }
    $rest = ''
    if ($url.StartsWith('postgres://', [System.StringComparison]::Ordinal)) {
        $rest = $url.Substring(11)
    }
    elseif ($url.StartsWith('postgresql://', [System.StringComparison]::Ordinal)) {
        $rest = $url.Substring(13)
    }
    else {
        Write-AxonError -Message 'ADMIN_DATABASE_URL must be a postgres:// or postgresql:// URL'
        return $false
    }
    if ($rest.Contains('#')) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL is malformed'
        return $false
    }
    $base = $rest
    $query = ''
    $hasQuery = $false
    $q = $rest.IndexOf('?')
    if ($q -ge 0) {
        if ($rest.IndexOf('?', $q + 1) -ge 0) {
            Write-AxonError -Message 'ADMIN_DATABASE_URL is malformed'
            return $false
        }
        $base = $rest.Substring(0, $q)
        $query = $rest.Substring($q + 1)
        $hasQuery = $true
    }
    $sslMode = ''
    if ($hasQuery) {
        if ($query.Length -eq 0 -or $query.Contains('&')) {
            Write-AxonError -Message 'unsupported ADMIN_DATABASE_URL parameter'
            return $false
        }
        $eq = $query.IndexOf('=')
        if ($eq -lt 0) {
            Write-AxonError -Message 'ADMIN_DATABASE_URL has an unsupported query'
            return $false
        }
        $qname = $query.Substring(0, $eq)
        $qvalue = $query.Substring($eq + 1)
        if ($qname -cne 'sslmode') {
            Write-AxonError -Message 'unsupported ADMIN_DATABASE_URL parameter'
            return $false
        }
        if ($qvalue -cnotin @('disable', 'allow', 'prefer', 'require', 'verify-ca', 'verify-full')) {
            Write-AxonError -Message 'unsupported ADMIN_DATABASE_URL sslmode'
            return $false
        }
        $sslMode = $qvalue
    }
    $slash = $base.IndexOf('/')
    if ($slash -lt 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL is malformed'
        return $false
    }
    $authority = $base.Substring(0, $slash)
    $path = $base.Substring($slash + 1)
    if ($path.Contains('/')) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL must have one database path segment'
        return $false
    }
    if ($path.Length -eq 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has no database name'
        return $false
    }
    if ($authority.Length -eq 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL is malformed'
        return $false
    }
    $at = $authority.IndexOf('@')
    if ($at -lt 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL is missing user credentials'
        return $false
    }
    if ($authority.IndexOf('@', $at + 1) -ge 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has an ambiguous authority'
        return $false
    }
    $userInfo = $authority.Substring(0, $at)
    $hostPort = $authority.Substring($at + 1)
    $colon = $userInfo.IndexOf(':')
    if ($colon -lt 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has no password'
        return $false
    }
    $userRaw = $userInfo.Substring(0, $colon)
    $passRaw = $userInfo.Substring($colon + 1)
    if ($userRaw.Length -eq 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has an empty username'
        return $false
    }
    if ($passRaw.Length -eq 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has an empty password'
        return $false
    }
    $hostName = ''
    $port = ''
    if ($hostPort.StartsWith('[', [System.StringComparison]::Ordinal)) {
        $close = $hostPort.IndexOf(']')
        if ($close -lt 0) {
            Write-AxonError -Message 'ADMIN_DATABASE_URL is malformed'
            return $false
        }
        $hostName = $hostPort.Substring(1, $close - 1)
        $after = $hostPort.Substring($close + 1)
        if ($after.Length -gt 0) {
            if (-not $after.StartsWith(':', [System.StringComparison]::Ordinal)) {
                Write-AxonError -Message 'ADMIN_DATABASE_URL is malformed'
                return $false
            }
            $port = $after.Substring(1)
            if ($port.Length -eq 0) {
                Write-AxonError -Message 'ADMIN_DATABASE_URL has an invalid port'
                return $false
            }
        }
    }
    else {
        $first = $hostPort.IndexOf(':')
        if ($first -ge 0) {
            if ($hostPort.IndexOf(':', $first + 1) -ge 0) {
                Write-AxonError -Message 'ADMIN_DATABASE_URL is malformed'
                return $false
            }
            $hostName = $hostPort.Substring(0, $first)
            $port = $hostPort.Substring($first + 1)
            if ($port.Length -eq 0) {
                Write-AxonError -Message 'ADMIN_DATABASE_URL has an invalid port'
                return $false
            }
        }
        else {
            $hostName = $hostPort
        }
    }
    if ($hostName.Length -eq 0) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has no host'
        return $false
    }
    if ($hostName -cnotmatch '^[A-Za-z0-9._:-]+$') {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has an invalid host'
        return $false
    }
    if ($port.Length -gt 0) {
        if ($port -cnotmatch '^[0-9]{1,5}$') {
            Write-AxonError -Message 'ADMIN_DATABASE_URL has an invalid port'
            return $false
        }
        $portNumber = [int]$port
        if ($portNumber -lt 1 -or $portNumber -gt 65535) {
            Write-AxonError -Message 'ADMIN_DATABASE_URL has an invalid port'
            return $false
        }
    }
    $class = Get-DbHostClass -HostName $hostName
    if ($class -ceq 'loopback' -or $class -ceq 'unspecified') {
        Write-AxonError -Message 'refusing loopback or unspecified host: inside the container it names the container, not your machine; use host.docker.internal (Docker Desktop) or an address the container can reach'
        return $false
    }
    if ($class -ceq 'invalid') {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has an invalid host'
        return $false
    }
    $user = Convert-DbUrlDecode -Raw $userRaw
    $password = Convert-DbUrlDecode -Raw $passRaw
    $database = Convert-DbUrlDecode -Raw $path
    if ($user -match '[\x00-\x1F\x7F]' -or $password -match '[\x00-\x1F\x7F]' -or $database -match '[\x00-\x1F\x7F]') {
        Write-AxonError -Message 'ADMIN_DATABASE_URL contains control characters'
        return $false
    }
    if ($database -cnotmatch '^[A-Za-z0-9_][A-Za-z0-9_-]*$' -or $database.Length -gt 63) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL has an invalid database name'
        return $false
    }
    $lowerDb = $database.ToLowerInvariant()
    if ($lowerDb -ceq 'postgres' -or $lowerDb -ceq 'zitadel' -or $lowerDb.StartsWith('template', [System.StringComparison]::Ordinal)) {
        Write-AxonError -Message 'ADMIN_DATABASE_URL names a reserved database'
        return $false
    }
    $script:DbAdminUser = $user
    $script:DbAdminPassword = $password
    $script:DbAdminHost = $hostName
    $script:DbAdminPort = $port
    $script:DbAdminDatabase = $database
    $script:DbAdminSslMode = $sslMode
    return $true
}

function Invoke-DbAdminPsql {
    $docker = Find-AxonDocker
    if ($null -eq $docker) {
        $global:LASTEXITCODE = 1
        return
    }
    $runArgs = [System.Collections.Generic.List[string]]::new()
    $runArgs.Add('run')
    $runArgs.Add('--rm')
    $runArgs.Add('-i')
    if ((-not [Console]::IsInputRedirected) -and (-not [Console]::IsOutputRedirected)) {
        $runArgs.Add('-t')
    }
    $runArgs.Add('--env')
    $runArgs.Add('PGPASSWORD')
    if ($script:DbAdminSslMode.Length -gt 0) {
        $runArgs.Add('--env')
        $runArgs.Add('PGSSLMODE')
    }
    foreach ($arg in @('postgres:18', 'psql', '-X', '-v', 'ON_ERROR_STOP=1', "--host=$($script:DbAdminHost)")) {
        $runArgs.Add($arg)
    }
    if ($script:DbAdminPort.Length -gt 0) {
        $runArgs.Add("--port=$($script:DbAdminPort)")
    }
    $runArgs.Add("--username=$($script:DbAdminUser)")
    $runArgs.Add("--dbname=$($script:DbAdminDatabase)")
    $hadPassword = Test-Path -LiteralPath 'Env:PGPASSWORD'
    $savedPassword = $null
    if ($hadPassword) {
        $savedPassword = [string]$env:PGPASSWORD
    }
    $hadSsl = Test-Path -LiteralPath 'Env:PGSSLMODE'
    $savedSsl = $null
    if ($hadSsl) {
        $savedSsl = [string]$env:PGSSLMODE
    }
    $code = 0
    try {
        $env:PGPASSWORD = $script:DbAdminPassword
        if ($script:DbAdminSslMode.Length -gt 0) {
            $env:PGSSLMODE = $script:DbAdminSslMode
        }
        elseif ($hadSsl) {
            Remove-Item -LiteralPath 'Env:PGSSLMODE' -ErrorAction SilentlyContinue
        }
        & $docker $runArgs.ToArray()
        $code = $LASTEXITCODE
    }
    finally {
        if ($hadPassword) {
            $env:PGPASSWORD = $savedPassword
        }
        else {
            Remove-Item -LiteralPath 'Env:PGPASSWORD' -ErrorAction SilentlyContinue
        }
        if ($hadSsl) {
            $env:PGSSLMODE = $savedSsl
        }
        else {
            Remove-Item -LiteralPath 'Env:PGSSLMODE' -ErrorAction SilentlyContinue
        }
    }
    $global:LASTEXITCODE = $code
}

function Invoke-DbPsql {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    if ($CommandArgs.Count -eq 0) {
        Exit-DbUsage -Message 'psql requires an environment: development, qa or production'
    }
    $envArg = [string]$CommandArgs[0]
    if ($CommandArgs.Count -gt 1) {
        $extra = [string]$CommandArgs[1]
        if ($extra.StartsWith('-')) {
            Exit-DbUsage -Message "unknown option '$extra' for psql"
        }
        Exit-DbUsage -Message "unexpected argument '$extra'"
    }
    $envName = Resolve-AxonEnvironment -Value $envArg -Script './db.ps1'
    $rc = 0
    if (Test-Path -LiteralPath 'Env:ADMIN_DATABASE_URL') {
        if (-not (Get-DbAdminConfig)) {
            exit 1
        }
        Invoke-DbAdminPsql
        $rc = $LASTEXITCODE
    }
    else {
        if (-not (Test-AxonPostgresEnvironment -Expected $envName -Required)) {
            exit 1
        }
        Invoke-AxonLocalPostgres -Database 'axon' -Tool 'psql' -Arguments @()
        $rc = $LASTEXITCODE
    }
    if ($rc -ne 0) {
        exit 1
    }
    exit 0
}

$allArgs = @($args)
if ($allArgs.Count -eq 0) {
    Show-DbHelp
    exit 0
}
$command = [string]$allArgs[0]
$commandArgs = @()
if ($allArgs.Count -gt 1) {
    $commandArgs = @($allArgs[1..($allArgs.Count - 1)])
}
if ($command -ceq 'help' -or $command -ceq '-h' -or $command -ceq '--help') {
    Show-DbHelp
    exit 0
}
switch -CaseSensitive ($command) {
    'psql' {
        Invoke-DbPsql -CommandArgs $commandArgs
    }
    default {
        Exit-DbUsage -Message "unknown command '$command'"
    }
}
