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


function Get-DbRunningApps {
    param([Parameter(Mandatory)][string]$Environment)
    $docker = Find-AxonDocker
    if ($null -eq $docker) {
        $global:LASTEXITCODE = 2
        return @()
    }
    $out = @() | & $docker 'ps' '--filter' 'label=com.docker.compose.project=axon' '--format' '{{.Label "com.docker.compose.service"}}' 2>$null
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        $global:LASTEXITCODE = 2
        return @()
    }
    $services = @()
    foreach ($line in @($out)) {
        $services += ([string]$line).TrimEnd("`r", "`n")
    }
    $allowed = @()
    switch -CaseSensitive ($Environment) {
        'development' {
            $allowed = @('axon-server', 'axon-web', 'axon-nginx-app')
        }
        'qa' {
            $allowed = @('axon-api', 'axon-worker', 'axon-web')
        }
        'production' {
            $allowed = @('axon-api', 'axon-worker', 'axon-web')
        }
        default {
            $global:LASTEXITCODE = 2
            return @()
        }
    }
    $result = @()
    foreach ($service in $allowed) {
        if ($services -ccontains $service) {
            $result += $service
        }
    }
    $global:LASTEXITCODE = 0
    return $result
}

function Set-DbOwnerOnly {
    param([Parameter(Mandatory)][string]$Path)
    if ($IsWindows) {
        try {
            $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
            $rule = [System.Security.AccessControl.FileSystemAccessRule]::new(
                $sid,
                [System.Security.AccessControl.FileSystemRights]::FullControl,
                [System.Security.AccessControl.AccessControlType]::Allow)
            $acl = Get-Acl -LiteralPath $Path
            $acl.SetAccessRuleProtection($true, $false)
            foreach ($existing in @($acl.Access)) {
                [void]$acl.RemoveAccessRule($existing)
            }
            [void]$acl.AddAccessRule($rule)
            Set-Acl -LiteralPath $Path -AclObject $acl
        }
        catch {
            Write-AxonError -Message 'failed to restrict backup permissions'
            return $false
        }
        return $true
    }
    $chmod = Get-Command -Name 'chmod' -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    if ($null -eq $chmod) {
        Write-AxonError -Message 'chmod not found: cannot restrict backup permissions'
        return $false
    }
    & $chmod.Source '600' $Path
    if ($LASTEXITCODE -ne 0) {
        Write-AxonError -Message 'failed to restrict backup permissions'
        return $false
    }
    return $true
}

function Invoke-DbAdminStream {
    param(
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
    $runArgs = [System.Collections.Generic.List[string]]::new()
    foreach ($arg in @('run', '--rm', '-i', '--env', 'PGPASSWORD')) {
        $runArgs.Add($arg)
    }
    if ($script:DbAdminSslMode.Length -gt 0) {
        $runArgs.Add('--env')
        $runArgs.Add('PGSSLMODE')
    }
    $runArgs.Add('postgres:18')
    $runArgs.Add($Tool)
    if ($null -ne $Arguments) {
        foreach ($arg in $Arguments) {
            $runArgs.Add([string]$arg)
        }
    }
    $runArgs.Add("--host=$($script:DbAdminHost)")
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
    try {
        $env:PGPASSWORD = $script:DbAdminPassword
        if ($script:DbAdminSslMode.Length -gt 0) {
            $env:PGSSLMODE = $script:DbAdminSslMode
        }
        elseif ($hadSsl) {
            Remove-Item -LiteralPath 'Env:PGSSLMODE' -ErrorAction SilentlyContinue
        }
        Invoke-AxonProcessStream -FilePath $docker -Arguments $runArgs.ToArray() -InputPath $InputPath -OutputPath $OutputPath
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
}

function Invoke-DbBackup {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    if ($CommandArgs.Count -eq 0) {
        Exit-DbUsage -Message 'backup requires an environment: development, qa or production'
    }
    $envArg = [string]$CommandArgs[0]
    if ($CommandArgs.Count -gt 1) {
        $extra = [string]$CommandArgs[1]
        if ($extra.StartsWith('-')) {
            Exit-DbUsage -Message "unknown option '$extra' for backup"
        }
        Exit-DbUsage -Message "unexpected argument '$extra'"
    }
    $envName = Resolve-AxonEnvironment -Value $envArg -Script './db.ps1'
    $isAdmin = Test-Path -LiteralPath 'Env:ADMIN_DATABASE_URL'
    if ($isAdmin) {
        if (-not (Get-DbAdminConfig)) {
            return 1
        }
    }
    else {
        if (-not (Test-AxonPostgresEnvironment -Expected $envName -Required)) {
            return 1
        }
    }
    $backupDir = Join-Path (Join-Path $AxonRoot '!ref') 'backups'
    try {
        [void][System.IO.Directory]::CreateDirectory($backupDir)
    }
    catch {
        Write-AxonError -Message "cannot create backup directory: $backupDir"
        return 1
    }
    $tmp = Join-Path $backupDir ('.axon-' + $envName + '-' + [System.Guid]::NewGuid().ToString('N') + '.tmp')
    $published = $false
    try {
        $stream = [System.IO.File]::Open($tmp, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
        $stream.Dispose()
        if (-not (Set-DbOwnerOnly -Path $tmp)) {
            return 1
        }
        if ($isAdmin) {
            Invoke-DbAdminStream -Tool 'pg_dump' -OutputPath $tmp -Arguments @('--format=custom')
        }
        else {
            Invoke-AxonLocalPostgresStream -Database 'axon' -Tool 'pg_dump' -OutputPath $tmp -Arguments @('--format=custom')
        }
        if ($LASTEXITCODE -ne 0) {
            return 1
        }
        $info = [System.IO.FileInfo]::new($tmp)
        if ($info.Length -le 0) {
            Write-AxonError -Message 'pg_dump produced an empty dump'
            return 1
        }
        $stamp = [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssZ', [System.Globalization.CultureInfo]::InvariantCulture)
        $dst = Join-Path $backupDir "axon-$envName-$stamp.dump"
        try {
            [System.IO.File]::Move($tmp, $dst)
        }
        catch [System.IO.IOException] {
            if (Test-Path -LiteralPath $dst) {
                Write-AxonError -Message "backup file already exists: $dst"
            }
            else {
                Write-AxonError -Message "failed to publish backup: $dst"
            }
            return 1
        }
        $published = $true
        [Console]::Out.WriteLine($dst)
        [Console]::Error.WriteLine("warning: $dst contains unencrypted user data; delete it when done: Remove-Item -LiteralPath '$dst'")
        return 0
    }
    finally {
        if ((-not $published) -and (Test-Path -LiteralPath $tmp)) {
            Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
        }
    }
}

function Write-DbRestoreExplanation {
    [Console]::Error.WriteLine('restore: this replaces archived objects in the target database; it requires trusted dumps and stopped writers; unrelated objects are left alone')
}

function Invoke-DbRestore {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    if ($CommandArgs.Count -eq 0) {
        Exit-DbUsage -Message 'restore requires an environment and a dump file'
    }
    $envArg = [string]$CommandArgs[0]
    if ($CommandArgs.Count -lt 2) {
        Exit-DbUsage -Message 'restore requires a dump file'
    }
    $file = [string]$CommandArgs[1]
    if ($CommandArgs.Count -gt 2) {
        $extra = [string]$CommandArgs[2]
        if ($extra.StartsWith('-')) {
            Exit-DbUsage -Message "unknown option '$extra' for restore"
        }
        Exit-DbUsage -Message "unexpected argument '$extra'"
    }
    $envName = Resolve-AxonEnvironment -Value $envArg -Script './db.ps1'
    $resolved = Resolve-AxonPath -Path $file
    if (-not [System.IO.File]::Exists($resolved)) {
        Write-AxonError -Message "backup file not found: $file"
        return 1
    }
    try {
        $probe = [System.IO.File]::OpenRead($resolved)
        $probe.Dispose()
    }
    catch {
        Write-AxonError -Message "backup file is not readable: $file"
        return 1
    }
    if (Test-Path -LiteralPath 'Env:ADMIN_DATABASE_URL') {
        if (-not (Get-DbAdminConfig)) {
            return 1
        }
        Write-DbRestoreExplanation
        [Console]::Error.WriteLine('warning: local service checks cannot see remote writers')
        $target = "$($script:DbAdminHost)/$($script:DbAdminDatabase)"
        [Console]::Error.WriteLine("target: $target")
        if (-not (Confirm-AxonAction -Prompt "Type '$target' to confirm restoring to $target" -Expected $target)) {
            return 1
        }
        Invoke-DbAdminStream -Tool 'pg_restore' -InputPath $resolved -Arguments @('--single-transaction', '--exit-on-error', '--clean', '--if-exists', '--no-owner')
        if ($LASTEXITCODE -ne 0) {
            return 1
        }
        return 0
    }
    if (-not (Test-AxonPostgresEnvironment -Expected $envName -Required)) {
        return 1
    }
    $apps = @(Get-DbRunningApps -Environment $envName)
    $queryCode = $LASTEXITCODE
    if ($queryCode -ne 0) {
        Write-AxonError -Message 'could not query running services; refusing to restore'
        return 1
    }
    if ($apps.Count -gt 0) {
        $joined = $apps -join ' '
        Write-AxonError -Message "refusing to restore while app services are running: $joined; stop them before restoring"
        return 1
    }
    Write-DbRestoreExplanation
    Invoke-AxonLocalPostgresStream -Database 'axon' -Tool 'pg_restore' -InputPath $resolved -Arguments @('--single-transaction', '--exit-on-error', '--clean', '--if-exists', '--no-owner', '--dbname=axon')
    if ($LASTEXITCODE -ne 0) {
        return 1
    }
    return 0
}


$script:DbDropStopped = $false
$script:DbDropRecovered = $false
$script:DbDropServices = @()

function Invoke-DbDrop {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    if ($CommandArgs.Count -eq 0) {
        Exit-DbUsage -Message 'drop requires an environment: development, qa or production'
    }
    $envArg = [string]$CommandArgs[0]
    if ($envArg.StartsWith('-')) {
        Exit-DbUsage -Message 'options must follow the environment'
    }
    $envName = Resolve-AxonEnvironment -Value $envArg -Script './db.ps1'
    $noStop = $false
    $force = $false
    $seenNoStop = $false
    $seenForce = $false
    if ($CommandArgs.Count -gt 1) {
        foreach ($arg in @($CommandArgs[1..($CommandArgs.Count - 1)])) {
            $text = [string]$arg
            $lower = $text.ToLowerInvariant()
            switch -CaseSensitive ($lower) {
                '--no-stop' {
                    if ($seenNoStop) {
                        Exit-DbUsage -Message "duplicate option '--no-stop' for drop"
                    }
                    $seenNoStop = $true
                    $noStop = $true
                }
                '-nostop' {
                    if ($seenNoStop) {
                        Exit-DbUsage -Message "duplicate option '-NoStop' for drop"
                    }
                    $seenNoStop = $true
                    $noStop = $true
                }
                '--force' {
                    if ($seenForce) {
                        Exit-DbUsage -Message "duplicate option '--force' for drop"
                    }
                    $seenForce = $true
                    $force = $true
                }
                '-force' {
                    if ($seenForce) {
                        Exit-DbUsage -Message "duplicate option '-Force' for drop"
                    }
                    $seenForce = $true
                    $force = $true
                }
                default {
                    if ($text.StartsWith('-')) {
                        Exit-DbUsage -Message "unknown option '$text' for drop"
                    }
                    Exit-DbUsage -Message "unexpected argument '$text'"
                }
            }
        }
    }
    if (($envName -ceq 'development') -and $noStop) {
        Exit-DbUsage -Message '--no-stop is not supported in development'
    }
    if (Test-Path -LiteralPath 'Env:ADMIN_DATABASE_URL') {
        Write-AxonError -Message 'refusing drop while ADMIN_DATABASE_URL is set; unset ADMIN_DATABASE_URL and retry'
        return 1
    }
    if (($envName -ceq 'production') -and $force) {
        Write-AxonError -Message 'refusing to drop production with --force'
        return 1
    }
    if (($envName -cne 'development') -and (-not $noStop)) {
        Write-AxonError -Message "$envName requires --no-stop: stop the app services axon-api, axon-worker and axon-web first, then retry with --no-stop"
        return 1
    }
    if (-not (Test-AxonPostgresEnvironment -Expected $envName -Required)) {
        return 1
    }
    $apps = @(Get-DbRunningApps -Environment $envName)
    $queryCode = $LASTEXITCODE
    if ($queryCode -ne 0) {
        Write-AxonError -Message 'could not query running services; refusing to drop'
        return 1
    }
    if (($envName -cne 'development') -and ($apps.Count -gt 0)) {
        $joined = $apps -join ' '
        Write-AxonError -Message "refusing to drop while app services are running: $joined; stop them before retrying"
        return 1
    }
    if ($envName -ceq 'development') {
        [Console]::Error.WriteLine('reminder: if the server runs natively, restart it after the reset')
    }
    else {
        [Console]::Error.WriteLine('stop any native or remote writers before resetting; --no-stop asserts they are stopped')
    }
    if (-not $force) {
        if (-not (Confirm-AxonAction -Prompt "This resets the axon schemas in $envName. Type 'axon' to confirm" -Expected 'axon')) {
            return 1
        }
    }
    $script:DbDropStopped = $false
    $script:DbDropRecovered = $false
    $script:DbDropServices = @()
    $failed = $false
    # Out-Host keeps compose's output out of this function's return value, the exit code.
    try {
        if (($envName -ceq 'development') -and ($apps.Count -gt 0)) {
            $script:DbDropServices = @($apps)
            $script:DbDropStopped = $true
            $stopArgs = @('--profile', 'app', 'stop') + $script:DbDropServices
            Invoke-AxonCompose -Environment 'development' -Arguments $stopArgs | Out-Host
            if ($LASTEXITCODE -ne 0) {
                $joined = $script:DbDropServices -join ' '
                Write-AxonError -Message "failed to stop app services: $joined"
                $failed = $true
            }
        }
        if (-not $failed) {
            if (-not (Test-AxonPostgresEnvironment -Expected $envName -Required)) {
                $failed = $true
            }
        }
        if (-not $failed) {
            $sqlFile = Join-Path (Join-Path (Join-Path $AxonRoot 'scripts') 'lib') 'db-reset.sql'
            Invoke-AxonLocalPostgresStream -Database 'axon' -Tool 'psql' -InputPath $sqlFile -Arguments @()
            if ($LASTEXITCODE -ne 0) {
                $failed = $true
            }
        }
    }
    finally {
        if ($script:DbDropStopped -and (-not $script:DbDropRecovered)) {
            $script:DbDropRecovered = $true
            if ($script:DbDropServices.Count -gt 0) {
                $startArgs = @('--profile', 'app', 'start') + $script:DbDropServices
                Invoke-AxonCompose -Environment 'development' -Arguments $startArgs | Out-Host
                if ($LASTEXITCODE -ne 0) {
                    $joined = $script:DbDropServices -join ' '
                    Write-AxonError -Message "failed to restart app services: $joined; start them manually with ./compose.ps1 up development -App"
                    $failed = $true
                }
            }
        }
    }
    if ($failed) {
        return 1
    }
    return 0
}


$script:DbDevUser = ''
$script:DbDevPassword = ''
$script:DbPrepareCreated = $false
$script:DbPrepareCleaned = $false

function ConvertTo-DbPercentEncoded {
    param([Parameter(Mandatory)][AllowEmptyString()][string]$Value)
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($Value)
    $builder = [System.Text.StringBuilder]::new()
    foreach ($b in $bytes) {
        $code = [int]$b
        if (($code -ge 0x41 -and $code -le 0x5A) -or
            ($code -ge 0x61 -and $code -le 0x7A) -or
            ($code -ge 0x30 -and $code -le 0x39) -or
            $code -eq 0x2D -or $code -eq 0x2E -or $code -eq 0x5F -or $code -eq 0x7E) {
            [void]$builder.Append([char]$code)
        }
        else {
            [void]$builder.Append(('%{0:X2}' -f $code))
        }
    }
    return $builder.ToString()
}

function Invoke-DbLoadDevCredentials {
    $file = Join-Path (Join-Path $AxonVaultDir 'development') 'postgres.env'
    if (-not [System.IO.File]::Exists($file)) {
        Write-AxonError -Message 'vault file not found: !ref/vault/development/postgres.env'
        return $false
    }
    $user = Get-AxonVaultValue -Path $file -Key 'POSTGRES_USER'
    if ($null -eq $user) {
        Write-AxonError -Message 'missing POSTGRES_USER in !ref/vault/development/postgres.env'
        return $false
    }
    if ($user.Length -eq 0) {
        Write-AxonError -Message 'POSTGRES_USER is empty in !ref/vault/development/postgres.env'
        return $false
    }
    $password = Get-AxonVaultValue -Path $file -Key 'POSTGRES_PASSWORD'
    if ($null -eq $password) {
        Write-AxonError -Message 'missing POSTGRES_PASSWORD in !ref/vault/development/postgres.env'
        return $false
    }
    if ($password.Length -eq 0) {
        Write-AxonError -Message 'POSTGRES_PASSWORD is empty in !ref/vault/development/postgres.env'
        return $false
    }
    $script:DbDevUser = $user
    $script:DbDevPassword = $password
    return $true
}

function Get-DbDevConnectionUrl {
    param([Parameter(Mandatory)][string]$Database)
    $encodedUser = ConvertTo-DbPercentEncoded -Value $script:DbDevUser
    $encodedPassword = ConvertTo-DbPercentEncoded -Value $script:DbDevPassword
    # Compose publishes Postgres on 127.0.0.1 only. On Windows `localhost` tries ::1 first and
    # loses about 2 s per connection, which fails the tests that bound their waits.
    $hostName = [string]$global:AxonDevDbHost
    if ($hostName -ieq 'localhost') {
        $hostName = '127.0.0.1'
    }
    return "$($global:AxonDevDbScheme)://$encodedUser`:$encodedPassword@${hostName}:$($global:AxonDevDbPort)/$Database"
}

function Restore-DbEnvironmentVariable {
    param(
        [Parameter(Mandatory)][string]$Name,
        [bool]$HadValue,
        [AllowEmptyString()][string]$SavedValue = ''
    )
    if ($HadValue) {
        Set-Item -Path "Env:$Name" -Value $SavedValue
    }
    else {
        if (Test-Path -LiteralPath "Env:$Name") {
            Remove-Item -LiteralPath "Env:$Name" -ErrorAction SilentlyContinue
        }
    }
}

function Invoke-DbTest {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    if (-not (Read-AxonDevDb)) {
        exit 1
    }
    if (-not (Invoke-DbLoadDevCredentials)) {
        exit 1
    }
    $url = Get-DbDevConnectionUrl -Database $global:AxonDevDbDatabase
    $cargo = Get-Command -Name 'cargo' -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    if ($null -eq $cargo) {
        Write-AxonError -Message 'cargo not found: install Rust at https://rustup.rs'
        exit 1
    }
    $backend = Join-Path $AxonRoot 'backend'
    $hadDb = Test-Path -LiteralPath 'Env:DATABASE_URL'
    $savedDb = ''
    if ($hadDb) {
        $savedDb = [string]$env:DATABASE_URL
    }
    $hadOffline = Test-Path -LiteralPath 'Env:SQLX_OFFLINE'
    $savedOffline = ''
    if ($hadOffline) {
        $savedOffline = [string]$env:SQLX_OFFLINE
    }
    $code = 1
    $pushed = $false
    try {
        Push-Location -LiteralPath $backend
        $pushed = $true
        $env:DATABASE_URL = $url
        $env:SQLX_OFFLINE = 'true'
        $cargoArgs = @('test')
        if ($null -ne $CommandArgs) {
            $cargoArgs += $CommandArgs
        }
        & $cargo.Source @cargoArgs
        $code = $LASTEXITCODE
    }
    finally {
        if ($pushed) {
            Pop-Location
        }
        Restore-DbEnvironmentVariable -Name 'DATABASE_URL' -HadValue $hadDb -SavedValue $savedDb
        Restore-DbEnvironmentVariable -Name 'SQLX_OFFLINE' -HadValue $hadOffline -SavedValue $savedOffline
    }
    if ($code -ne 0) {
        exit 1
    }
    exit 0
}

function Invoke-DbPrepare {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    if ($CommandArgs.Count -gt 0) {
        $extra = [string]$CommandArgs[0]
        if ($extra.StartsWith('-')) {
            Exit-DbUsage -Message "unknown option '$extra' for prepare"
        }
        Exit-DbUsage -Message "unexpected argument '$extra'"
    }
    if (-not (Read-AxonDevDb)) {
        exit 1
    }
    if (-not (Invoke-DbLoadDevCredentials)) {
        exit 1
    }
    if (-not (Test-AxonPostgresEnvironment -Expected 'development' -Required)) {
        exit 1
    }
    if (-not (Test-AxonDevPort -Port $global:AxonDevDbPort)) {
        Write-AxonError -Message "development port $($global:AxonDevDbPort) is not published from axon-postgres 5432/tcp"
        exit 1
    }
    $prepareUrl = Get-DbDevConnectionUrl -Database 'axon_prepare'
    [void][System.IO.Directory]::CreateDirectory($AxonTmpDir)
    $createErrFile = Join-Path $AxonTmpDir ('prepare-' + [System.Guid]::NewGuid().ToString('N') + '.err')
    try {
        Invoke-AxonLocalPostgresStream -Database 'postgres' -Tool 'psql' -Arguments @('-c', 'CREATE DATABASE axon_prepare') -ErrorPath $createErrFile
        $createCode = $LASTEXITCODE
        $createErr = ''
        if (Test-Path -LiteralPath $createErrFile) {
            $createErr = [System.IO.File]::ReadAllText($createErrFile).TrimEnd("`r", "`n")
        }
        if ($createCode -ne 0) {
            if ($createErr -match 'already exists|42P04') {
                Write-AxonError -Message 'scratch database axon_prepare already exists; another prepare may be running, or an earlier one was killed. If no other prepare is running, recover with: ./db.ps1 psql development, then DROP DATABASE axon_prepare;'
            }
            else {
                Write-AxonError -Message "could not create scratch database axon_prepare: $createErr"
            }
            exit 1
        }
    }
    finally {
        if (Test-Path -LiteralPath $createErrFile) {
            Remove-Item -LiteralPath $createErrFile -Force -ErrorAction SilentlyContinue
        }
    }
    $script:DbPrepareCreated = $true
    $script:DbPrepareCleaned = $false
    $sqlx = Get-Command -Name 'sqlx' -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    $cargo = Get-Command -Name 'cargo' -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    $backend = Join-Path $AxonRoot 'backend'
    $hadDb = Test-Path -LiteralPath 'Env:DATABASE_URL'
    $savedDb = ''
    if ($hadDb) {
        $savedDb = [string]$env:DATABASE_URL
    }
    $hadOffline = Test-Path -LiteralPath 'Env:SQLX_OFFLINE'
    $savedOffline = ''
    if ($hadOffline) {
        $savedOffline = [string]$env:SQLX_OFFLINE
    }
    $failed = $false
    $pushed = $false
    try {
        Push-Location -LiteralPath $backend
        $pushed = $true
        $env:DATABASE_URL = $prepareUrl
        if ($null -eq $sqlx) {
            Write-AxonError -Message 'sqlx not found: install sqlx-cli'
            $failed = $true
        }
        else {
            & $sqlx.Source 'migrate' 'run' '--source' 'crates/data/migrations'
            if ($LASTEXITCODE -ne 0) {
                Write-AxonError -Message 'sqlx migrate run failed'
                $failed = $true
            }
        }
        if (-not $failed) {
            if ($null -eq $cargo) {
                Write-AxonError -Message 'cargo not found: install Rust at https://rustup.rs'
                $failed = $true
            }
            else {
                $env:SQLX_OFFLINE = 'false'
                & $cargo.Source 'sqlx' 'prepare' '--workspace'
                if ($LASTEXITCODE -ne 0) {
                    Write-AxonError -Message 'cargo sqlx prepare failed'
                    $failed = $true
                }
            }
        }
    }
    finally {
        if ($pushed) {
            Pop-Location
        }
        Restore-DbEnvironmentVariable -Name 'DATABASE_URL' -HadValue $hadDb -SavedValue $savedDb
        Restore-DbEnvironmentVariable -Name 'SQLX_OFFLINE' -HadValue $hadOffline -SavedValue $savedOffline
        if ($script:DbPrepareCreated -and (-not $script:DbPrepareCleaned)) {
            $script:DbPrepareCleaned = $true
            $cleanErrFile = Join-Path $AxonTmpDir ('prepare-' + [System.Guid]::NewGuid().ToString('N') + '.err')
            try {
                Invoke-AxonLocalPostgresStream -Database 'postgres' -Tool 'psql' -Arguments @('-c', 'DROP DATABASE IF EXISTS axon_prepare WITH (FORCE);') -ErrorPath $cleanErrFile
                $cleanCode = $LASTEXITCODE
                $cleanErr = ''
                if (Test-Path -LiteralPath $cleanErrFile) {
                    $cleanErr = [System.IO.File]::ReadAllText($cleanErrFile).TrimEnd("`r", "`n")
                }
                if ($cleanCode -ne 0) {
                    Write-AxonError -Message "failed to drop the scratch database axon_prepare: $cleanErr"
                    $failed = $true
                }
            }
            finally {
                if (Test-Path -LiteralPath $cleanErrFile) {
                    Remove-Item -LiteralPath $cleanErrFile -Force -ErrorAction SilentlyContinue
                }
            }
        }
    }
    if ($failed) {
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
    'backup' {
        $code = Invoke-DbBackup -CommandArgs $commandArgs
        exit $code
    }
    'restore' {
        $code = Invoke-DbRestore -CommandArgs $commandArgs
        exit $code
    }
    'drop' {
        $code = Invoke-DbDrop -CommandArgs $commandArgs
        exit $code
    }
    'test' {
        Invoke-DbTest -CommandArgs $commandArgs
    }
    'prepare' {
        Invoke-DbPrepare -CommandArgs $commandArgs
    }
    default {
        Exit-DbUsage -Message "unknown command '$command'"
    }
}
