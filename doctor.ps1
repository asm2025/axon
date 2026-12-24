#Requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts/lib/common.ps1')

$script:DoctorEnv = 'development'
$script:DoctorSelect = ' '
$script:DoctorFailed = $false
$script:DoctorOffline = $false
$script:DoctorOs = ''
$script:DoctorOpenSsl = ''
$script:DoctorPostgresChecked = $false
$script:DoctorPostgresOk = $false
$script:DoctorOut = ''
$script:DoctorRc = 0
$script:DoctorSqlxExpected = '0.9.1'

function Show-DoctorHelp {
    $lines = @(
        'doctor: check whether this machine and an environment''s configuration are ready.',
        '',
        'USAGE',
        '  ./doctor.ps1 <command> [env]',
        '',
        'COMMANDS',
        '  check [env]             Run the readiness checks (default environment: development).',
        '  help                    Show this help.',
        '',
        'OPTIONS',
        '  env                     development (default), qa or production.',
        '  AXON_DOCTOR_ONLY        Comma-separated check names: tools, docker, cargo, sqlx, 7z, openssl,',
        '                          pnpm, flutter, vault, certificate, certificate-trusted, hosts, postgres,',
        '                          migration, identity, zitadel-bootstrap, web-packages for development;',
        '                          vault or deployment for qa and production.',
        '  AXON_DOCTOR_OFFLINE     1 skips the postgres, migration and identity probes; 0 or empty runs them.',
        '',
        'EXAMPLES',
        '  ./doctor.ps1 check',
        '  ./doctor.ps1 check development',
        '  $env:AXON_DOCTOR_ONLY = ''tools,vault''; ./doctor.ps1 check development',
        '  $env:AXON_DOCTOR_OFFLINE = ''1''; ./doctor.ps1 check development',
        '',
        'EXIT CODES',
        '  0  no FAIL row (WARN and SKIP rows included)',
        '  1  at least one FAIL row, refused guard or failure',
        '  2  usage error',
        '',
        'MORE',
        '  docs/scripts.md'
    )
    foreach ($line in $lines) {
        [Console]::Out.WriteLine($line)
    }
}

function Exit-DoctorUsage {
    param([Parameter(Mandatory)][string]$Message)
    Exit-AxonUsage -Script './doctor.ps1' -Message $Message
}

function Write-DoctorRow {
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Status,
        [Parameter(Mandatory)][AllowEmptyString()][string]$Detail
    )
    [Console]::Out.WriteLine("$Status $Name $Detail")
    if ($Status -ceq 'FAIL') {
        $script:DoctorFailed = $true
    }
}

function Test-DoctorSelected {
    param([Parameter(Mandatory)][string]$Name)
    return ($script:DoctorSelect.Contains(" $Name "))
}

function Test-DoctorListContains {
    param([Parameter(Mandatory)][string]$List, [Parameter(Mandatory)][string]$Item)
    foreach ($entry in ($List -split ' ')) {
        if ($entry -ceq $Item) {
            return $true
        }
    }
    return $false
}

function Build-DoctorSelection {
    param([Parameter(Mandatory)][string]$Environment)
    $toolRows = 'docker cargo sqlx 7z openssl pnpm flutter'
    if ($Environment -ceq 'development') {
        $rows = 'docker cargo sqlx 7z openssl pnpm flutter vault certificate certificate-trusted hosts postgres migration identity zitadel-bootstrap web-packages'
        $allowed = "tools $rows"
    }
    else {
        $rows = 'vault deployment'
        $allowed = 'vault deployment'
    }
    if (-not (Test-Path -LiteralPath 'Env:AXON_DOCTOR_ONLY')) {
        $script:DoctorSelect = " $rows "
        return
    }
    $raw = [string]$env:AXON_DOCTOR_ONLY
    if ($raw.Length -eq 0 -or $raw.StartsWith(',') -or $raw.EndsWith(',') -or $raw.Contains(',,')) {
        Exit-DoctorUsage -Message 'AXON_DOCTOR_ONLY has an empty check name'
    }
    $requested = ' '
    foreach ($item in $raw.Split(',')) {
        if (-not (Test-DoctorListContains -List $allowed -Item $item)) {
            Exit-DoctorUsage -Message "unknown or inapplicable check '$item' for $Environment"
        }
        if ($item -ceq 'tools') {
            foreach ($tool in $toolRows.Split(' ')) {
                $requested += "$tool "
            }
        }
        else {
            $requested += "$item "
        }
    }
    foreach ($row in $rows.Split(' ')) {
        if ($requested.Contains(" $row ")) {
            $script:DoctorSelect += "$row "
        }
    }
}

function Set-DoctorOs {
    if (-not [string]::IsNullOrEmpty($env:AXON_OS)) {
        $script:DoctorOs = $env:AXON_OS
        return
    }
    if ($IsWindows) {
        $script:DoctorOs = 'windows'
    }
    elseif ($IsMacOS) {
        $script:DoctorOs = 'macos'
    }
    else {
        $script:DoctorOs = 'linux'
    }
}

function Get-DoctorInstallHint {
    param([Parameter(Mandatory)][string]$Tool)
    switch ($Tool) {
        'docker' {
            switch ($script:DoctorOs) {
                'windows' { return 'winget install Docker.DockerDesktop' }
                'macos' { return 'brew install --cask docker' }
                default { return 'sudo apt install docker.io docker-compose-v2' }
            }
        }
        'cargo' {
            switch ($script:DoctorOs) {
                'windows' { return 'winget install Rustlang.Rustup then rustup default stable' }
                'macos' { return 'brew install rustup-init then rustup default stable' }
                default { return "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" }
            }
        }
        'sqlx' {
            return "cargo install sqlx-cli --version $($script:DoctorSqlxExpected) --locked"
        }
        '7z' {
            switch ($script:DoctorOs) {
                'windows' { return 'winget install 7zip.7zip' }
                'macos' { return 'brew install sevenzip' }
                default { return 'sudo apt install 7zip' }
            }
        }
        'openssl' {
            switch ($script:DoctorOs) {
                'windows' { return 'winget install Git.Git (includes OpenSSL)' }
                'macos' { return 'brew install openssl' }
                default { return 'sudo apt install openssl' }
            }
        }
        'pnpm' {
            switch ($script:DoctorOs) {
                'windows' { return 'winget install pnpm.pnpm' }
                'macos' { return 'brew install pnpm' }
                default { return 'corepack enable pnpm' }
            }
        }
        'flutter' {
            return 'install Flutter from https://docs.flutter.dev/get-started/install'
        }
        default {
            return "install $Tool"
        }
    }
}

function ConvertTo-DoctorToolPath {
    param([AllowEmptyString()][string]$Path)
    return ($Path -replace '\\', '/')
}

function Invoke-DoctorQuiet {
    param([Parameter(Mandatory)][scriptblock]$Action)
    $saved = [Console]::Error
    [Console]::SetError([System.IO.TextWriter]::Null)
    try {
        $result = & $Action
    }
    finally {
        [Console]::SetError($saved)
    }
    return $result
}

function Get-DoctorCommand {
    param([Parameter(Mandatory)][string]$Name)
    $found = Get-Command -Name $Name -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    if ($null -eq $found) {
        return ''
    }
    return $found.Source
}

function Invoke-DoctorCapture {
    param(
        [Parameter(Mandatory)][string]$FilePath,
        [string[]]$Arguments = @(),
        [bool]$Combined = $false
    )
    $out = @()
    if ($Combined) {
        $out = @() | & $FilePath @Arguments 2>&1
    }
    else {
        $out = @() | & $FilePath @Arguments 2>$null
    }
    $script:DoctorRc = $LASTEXITCODE
    $lines = @()
    foreach ($line in @($out)) {
        $lines += [string]$line
    }
    $script:DoctorOut = ($lines -join "`n")
}

function Invoke-DoctorOpenSsl {
    param([string[]]$Arguments = @())
    Invoke-DoctorCapture -FilePath $script:DoctorOpenSsl -Arguments $Arguments
}

function Test-DoctorDocker {
    $docker = Invoke-DoctorQuiet { Find-AxonDocker }
    if ($null -eq $docker -or [string]::IsNullOrEmpty([string]$docker)) {
        Write-DoctorRow -Name 'docker' -Status 'FAIL' -Detail "docker not found; fix: $(Get-DoctorInstallHint docker)"
        return
    }
    Invoke-DoctorCapture -FilePath $docker -Arguments @('--version')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'docker' -Status 'FAIL' -Detail "docker --version failed; fix: $(Get-DoctorInstallHint docker)"
        return
    }
    Invoke-DoctorCapture -FilePath $docker -Arguments @('compose', 'version')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'docker' -Status 'FAIL' -Detail "docker compose v2 not found; fix: $(Get-DoctorInstallHint docker)"
        return
    }
    Write-DoctorRow -Name 'docker' -Status 'PASS' -Detail 'docker and docker compose are available'
}

function Test-DoctorCargo {
    $cargo = Get-DoctorCommand -Name 'cargo'
    if ([string]::IsNullOrEmpty($cargo)) {
        Write-DoctorRow -Name 'cargo' -Status 'FAIL' -Detail "cargo not found; fix: $(Get-DoctorInstallHint cargo)"
        return
    }
    Invoke-DoctorCapture -FilePath $cargo -Arguments @('--version')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'cargo' -Status 'FAIL' -Detail "cargo --version failed; fix: $(Get-DoctorInstallHint cargo)"
        return
    }
    Write-DoctorRow -Name 'cargo' -Status 'PASS' -Detail 'cargo is available'
}

function Get-DoctorSqlxLockVersion {
    $lock = "$AxonRoot/backend/Cargo.lock"
    if (-not [System.IO.File]::Exists($lock)) {
        return $null
    }
    $inSqlx = $false
    $version = ''
    foreach ($raw in ([System.IO.File]::ReadAllLines($lock))) {
        $line = $raw.TrimEnd("`r")
        if ($line -ceq '[[package]]') {
            if ($inSqlx -and (-not [string]::IsNullOrEmpty($version))) {
                return $version
            }
            $inSqlx = $false
            $version = ''
        }
        elseif ($line -ceq 'name = "sqlx"') {
            $inSqlx = $true
        }
        elseif ($inSqlx -and $line.StartsWith('version = "') -and $line.EndsWith('"')) {
            $version = $line.Substring(11, $line.Length - 12)
        }
    }
    if ($inSqlx -and (-not [string]::IsNullOrEmpty($version))) {
        return $version
    }
    return $null
}

function Test-DoctorSqlx {
    $expected = Get-DoctorSqlxLockVersion
    if ($null -eq $expected) {
        $expected = ''
    }
    $script:DoctorSqlxExpected = if ([string]::IsNullOrEmpty($expected)) { '0.9.1' } else { $expected }
    $sqlx = Get-DoctorCommand -Name 'sqlx'
    if ([string]::IsNullOrEmpty($sqlx)) {
        Write-DoctorRow -Name 'sqlx' -Status 'FAIL' -Detail "sqlx-cli not found; fix: $(Get-DoctorInstallHint sqlx)"
        return
    }
    if ([string]::IsNullOrEmpty($expected)) {
        Write-DoctorRow -Name 'sqlx' -Status 'FAIL' -Detail 'could not read the sqlx version from backend/Cargo.lock; fix: restore backend/Cargo.lock'
        return
    }
    Invoke-DoctorCapture -FilePath $sqlx -Arguments @('--version')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'sqlx' -Status 'FAIL' -Detail "sqlx --version failed; fix: $(Get-DoctorInstallHint sqlx)"
        return
    }
    $match = [regex]::Match($script:DoctorOut, '[0-9]+\.[0-9]+\.[0-9]+[0-9A-Za-z.+-]*')
    $actual = if ($match.Success) { $match.Value } else { '' }
    if ($actual -cne $expected) {
        $shown = if ([string]::IsNullOrEmpty($actual)) { 'unknown' } else { $actual }
        Write-DoctorRow -Name 'sqlx' -Status 'FAIL' -Detail "sqlx-cli $shown does not match workspace sqlx $expected; fix: $(Get-DoctorInstallHint sqlx)"
        return
    }
    Write-DoctorRow -Name 'sqlx' -Status 'PASS' -Detail "sqlx-cli matches workspace sqlx $expected"
}

function Test-Doctor7z {
    $seven = Invoke-DoctorQuiet { Find-Axon7Zip }
    if ($null -eq $seven -or [string]::IsNullOrEmpty([string]$seven)) {
        Write-DoctorRow -Name '7z' -Status 'FAIL' -Detail "7z not found; fix: $(Get-DoctorInstallHint 7z)"
        return
    }
    Invoke-DoctorCapture -FilePath $seven -Arguments @('i')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name '7z' -Status 'FAIL' -Detail "7z i failed; fix: $(Get-DoctorInstallHint 7z)"
        return
    }
    Write-DoctorRow -Name '7z' -Status 'PASS' -Detail '7-Zip is available'
}

function Test-DoctorOpenSsl {
    $openssl = Invoke-DoctorQuiet { Find-AxonOpenSsl }
    if ($null -eq $openssl -or [string]::IsNullOrEmpty([string]$openssl)) {
        $script:DoctorOpenSsl = ''
        Write-DoctorRow -Name 'openssl' -Status 'FAIL' -Detail "openssl not found; fix: $(Get-DoctorInstallHint openssl)"
        return
    }
    $script:DoctorOpenSsl = [string]$openssl
    Invoke-DoctorCapture -FilePath $script:DoctorOpenSsl -Arguments @('version')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'openssl' -Status 'FAIL' -Detail "openssl version failed; fix: $(Get-DoctorInstallHint openssl)"
        return
    }
    Write-DoctorRow -Name 'openssl' -Status 'PASS' -Detail 'openssl is available'
}

function Test-DoctorPnpm {
    $pnpm = Get-DoctorCommand -Name 'pnpm'
    if ([string]::IsNullOrEmpty($pnpm)) {
        Write-DoctorRow -Name 'pnpm' -Status 'WARN' -Detail "pnpm not found (optional); fix: $(Get-DoctorInstallHint pnpm)"
        return
    }
    Invoke-DoctorCapture -FilePath $pnpm -Arguments @('--version')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'pnpm' -Status 'WARN' -Detail "pnpm --version failed (optional); fix: $(Get-DoctorInstallHint pnpm)"
        return
    }
    Write-DoctorRow -Name 'pnpm' -Status 'PASS' -Detail 'pnpm is available'
}

function Get-DoctorFlutterPin {
    $file = "$AxonRoot/app/pubspec.yaml"
    if (-not [System.IO.File]::Exists($file)) {
        return @{ State = 'absent'; Value = '' }
    }
    $inEnv = $false
    foreach ($raw in [System.IO.File]::ReadAllLines($file)) {
        $line = $raw.TrimEnd("`r")
        $trimmed = $line.Trim()
        if ($trimmed.Length -eq 0 -or $trimmed.StartsWith('#')) {
            continue
        }
        $indented = ($line.Length -gt 0 -and ($line[0] -eq ' ' -or $line[0] -eq "`t"))
        if (-not $indented) {
            if ($trimmed -cmatch '^environment\s*:') {
                $inEnv = $true
            }
            else {
                $inEnv = $false
            }
            continue
        }
        if ($inEnv -and $trimmed -cmatch '^flutter\s*:') {
            $value = $trimmed.Substring($trimmed.IndexOf(':') + 1).Trim()
            if ($value.Contains('#')) {
                $value = $value.Substring(0, $value.IndexOf('#')).Trim()
            }
            if ($value.StartsWith('"') -and $value.EndsWith('"')) {
                $value = $value.Substring(1, $value.Length - 2)
            }
            elseif ($value.StartsWith("'") -and $value.EndsWith("'")) {
                $value = $value.Substring(1, $value.Length - 2)
            }
            if ($value.Length -gt 0) {
                return @{ State = 'found'; Value = $value }
            }
        }
    }
    return @{ State = 'missing'; Value = '' }
}

function Test-DoctorFlutter {
    $flutter = Get-DoctorCommand -Name 'flutter'
    if ([string]::IsNullOrEmpty($flutter)) {
        Write-DoctorRow -Name 'flutter' -Status 'WARN' -Detail "flutter not found (optional); fix: $(Get-DoctorInstallHint flutter)"
        return
    }
    Invoke-DoctorCapture -FilePath $flutter -Arguments @('--version', '--suppress-analytics')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'flutter' -Status 'WARN' -Detail "flutter --version failed (optional); fix: $(Get-DoctorInstallHint flutter)"
        return
    }
    $match = [regex]::Match($script:DoctorOut, 'Flutter\s+([0-9][0-9A-Za-z.+-]*)')
    $actual = if ($match.Success) { $match.Groups[1].Value } else { '' }
    $pin = Get-DoctorFlutterPin
    if ($pin.State -ne 'found') {
        Write-DoctorRow -Name 'flutter' -Status 'PASS' -Detail 'flutter is available'
        return
    }
    if ($actual -cne $pin.Value) {
        $shown = if ([string]::IsNullOrEmpty($actual)) { 'unknown' } else { $actual }
        Write-DoctorRow -Name 'flutter' -Status 'WARN' -Detail "flutter $shown does not match app/pubspec.yaml pin $($pin.Value); fix: install Flutter $($pin.Value)"
        return
    }
    Write-DoctorRow -Name 'flutter' -Status 'PASS' -Detail "flutter matches app/pubspec.yaml pin $($pin.Value)"
}

function Get-DoctorVaultValue {
    param([string]$Path, [string]$Key)
    $value = Get-AxonVaultValue -Path $Path -Key $Key
    if ($null -eq $value) {
        return ''
    }
    return [string]$value
}

function Test-DoctorVaultFile {
    param(
        [string]$Environment,
        [string]$File,
        [string[]]$Keys
    )
    $path = "$AxonVaultDir/$Environment/$File"
    if (-not [System.IO.File]::Exists($path)) {
        $script:DoctorVaultIssues += "!ref/vault/$Environment/$File is missing; "
        return
    }
    foreach ($key in $Keys) {
        $value = Get-DoctorVaultValue -Path $path -Key $key
        if ($value.Length -eq 0) {
            $script:DoctorVaultIssues += "!ref/vault/$Environment/$File $key is missing or empty; "
        }
    }
}

function Test-DoctorVault {
    $envName = $script:DoctorEnv
    $script:DoctorVaultIssues = ''
    Test-DoctorVaultFile -Environment $envName -File 'postgres.env' -Keys @('POSTGRES_USER', 'POSTGRES_PASSWORD')
    Test-DoctorVaultFile -Environment $envName -File 'axon.env' -Keys @('AXON__DATABASE__USERNAME', 'AXON__DATABASE__PASSWORD', 'AXON__CRYPTO__KEYS', 'AXON__AUTH__API_KEY')
    if ($envName -ceq 'development') {
        Test-DoctorVaultFile -Environment $envName -File 'zitadel.env' -Keys @(
            'ZITADEL_MASTERKEY',
            'ZITADEL_DATABASE_POSTGRES_USER_USERNAME',
            'ZITADEL_DATABASE_POSTGRES_USER_PASSWORD',
            'ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME',
            'ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD'
        )
    }
    $postgresPath = "$AxonVaultDir/$envName/postgres.env"
    $axonPath = "$AxonVaultDir/$envName/axon.env"
    $pu = Get-DoctorVaultValue -Path $postgresPath -Key 'POSTGRES_USER'
    $pp = Get-DoctorVaultValue -Path $postgresPath -Key 'POSTGRES_PASSWORD'
    $au = Get-DoctorVaultValue -Path $axonPath -Key 'AXON__DATABASE__USERNAME'
    $ap = Get-DoctorVaultValue -Path $axonPath -Key 'AXON__DATABASE__PASSWORD'
    if ($pu.Length -gt 0 -and $au.Length -gt 0 -and $pu -cne $au) {
        $script:DoctorVaultIssues += 'axon.env AXON__DATABASE__USERNAME does not match postgres.env POSTGRES_USER; make the copied login equal; '
    }
    if ($pp.Length -gt 0 -and $ap.Length -gt 0 -and $pp -cne $ap) {
        $script:DoctorVaultIssues += 'axon.env AXON__DATABASE__PASSWORD does not match postgres.env POSTGRES_PASSWORD; make the copied password equal; '
    }
    if ($envName -ceq 'development') {
        $zitadelPath = "$AxonVaultDir/$envName/zitadel.env"
        $zu = Get-DoctorVaultValue -Path $zitadelPath -Key 'ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME'
        $zp = Get-DoctorVaultValue -Path $zitadelPath -Key 'ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD'
        if ($pu.Length -gt 0 -and $zu.Length -gt 0 -and $pu -cne $zu) {
            $script:DoctorVaultIssues += 'zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME does not match postgres.env POSTGRES_USER; make the copied login equal; '
        }
        if ($pp.Length -gt 0 -and $zp.Length -gt 0 -and $pp -cne $zp) {
            $script:DoctorVaultIssues += 'zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD does not match postgres.env POSTGRES_PASSWORD; make the copied password equal; '
        }
    }
    if ($script:DoctorVaultIssues.Length -gt 0) {
        $detail = $script:DoctorVaultIssues.TrimEnd(' ', ';')
        Write-DoctorRow -Name 'vault' -Status 'FAIL' -Detail "$detail; fix: run ./vault.ps1 init $envName and align copied logins"
    }
    else {
        Write-DoctorRow -Name 'vault' -Status 'PASS' -Detail 'all vault files and keys are present and copied logins match'
    }
}

function Get-DoctorEffectiveValue {
    param([Parameter(Mandatory)][string]$Key)
    if (Test-Path -LiteralPath "Env:$Key") {
        return [string](Get-Item -Path "Env:$Key").Value
    }
    $file = "$AxonRoot/docker/.env"
    if (-not [System.IO.File]::Exists($file)) {
        return $null
    }
    foreach ($raw in [System.IO.File]::ReadAllLines($file)) {
        $line = $raw.TrimEnd("`r")
        $trimmed = $line.Trim()
        if ($trimmed.Length -eq 0 -or $trimmed.StartsWith('#')) {
            continue
        }
        if ($trimmed.StartsWith('export ')) {
            $trimmed = $trimmed.Substring(7).TrimStart()
        }
        if ($trimmed.StartsWith("$Key=")) {
            $value = $trimmed.Substring($Key.Length + 1)
            if ($value.StartsWith('"') -and $value.EndsWith('"') -and $value.Length -ge 2) {
                $value = $value.Substring(1, $value.Length - 2)
            }
            elseif ($value.StartsWith("'") -and $value.EndsWith("'") -and $value.Length -ge 2) {
                $value = $value.Substring(1, $value.Length - 2)
            }
            return $value
        }
    }
    return $null
}

function Test-DoctorNonEmptyValue {
    param([Parameter(Mandatory)][string]$Key)
    $value = Get-DoctorEffectiveValue -Key $Key
    return ($null -ne $value -and $value.Length -gt 0)
}

function Test-DoctorDeployment {
    $envName = $script:DoctorEnv
    $required = @(
        'AXON__SERVER__PUBLIC_URL',
        'AXON__SERVER__WEB_URL',
        'AXON__SERVER__TRUSTED_PROXIES',
        'AXON_WEB_API_BASE_URL'
    )
    if ($envName -ceq 'production') {
        $required += @('AXON_SERVER_IMAGE', 'AXON_WEB_IMAGE')
    }
    $mode = Get-DoctorEffectiveValue -Key 'AXON__AUTH__MODE'
    if ($null -eq $mode -or $mode.Length -eq 0) {
        $mode = 'oidc'
    }
    $issues = ''
    if ($mode -ceq 'oidc') {
        $required += @('AXON__AUTH__OIDC__ISSUER', 'AXON__AUTH__OIDC__AUDIENCES')
    }
    elseif ($mode -cne 'api_key') {
        $issues = 'AXON__AUTH__MODE must be oidc or api_key; fix: set AXON__AUTH__MODE to oidc or api_key in docker/.env or the environment'
    }
    $missing = @()
    foreach ($key in $required) {
        if (-not (Test-DoctorNonEmptyValue -Key $key)) {
            $missing += $key
        }
    }
    if ($missing.Count -gt 0) {
        if ($issues.Length -gt 0) {
            $issues += '; '
        }
        $issues += 'missing required settings: ' + ($missing -join ', ') + '; fix: copy docker/.env.example to docker/.env and set them'
    }
    if ($mode -ceq 'oidc') {
        $clientAny = $false
        foreach ($key in @('AXON__AUTH__OIDC__WEB_CLIENT_ID', 'AXON__AUTH__OIDC__APP_CLIENT_ID', 'AXON__AUTH__OIDC__CLI_CLIENT_ID')) {
            if (Test-DoctorNonEmptyValue -Key $key) {
                $clientAny = $true
            }
        }
        if (-not $clientAny) {
            if ($issues.Length -gt 0) {
                $issues += '; '
            }
            $issues += 'at least one of AXON__AUTH__OIDC__WEB_CLIENT_ID, AXON__AUTH__OIDC__APP_CLIENT_ID or AXON__AUTH__OIDC__CLI_CLIENT_ID is required; fix: set one in docker/.env or the environment'
        }
    }
    $email = Get-DoctorEffectiveValue -Key 'AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL'
    $subject = Get-DoctorEffectiveValue -Key 'AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT'
    if ($null -ne $email -and $null -ne $subject -and $email.Length -gt 0 -and $subject.Length -gt 0) {
        if ($issues.Length -gt 0) {
            $issues += '; '
        }
        $issues += 'AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL and AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT are both set; fix: keep only one by editing docker/.env or the environment'
    }
    if ($issues.Length -gt 0) {
        Write-DoctorRow -Name 'deployment' -Status 'FAIL' -Detail $issues
    }
    else {
        Write-DoctorRow -Name 'deployment' -Status 'PASS' -Detail 'all required deployment settings are set'
    }
}

function Test-DoctorCertificate {
    $dir = ConvertTo-DoctorToolPath (Get-AxonCertDir)
    $missing = @()
    foreach ($file in @('axon-dev-ca.crt', 'axon-dev-ca.key', 'axon.local.crt', 'axon.local.key', 'axon.local.pfx')) {
        $path = "$dir/$file"
        if (-not [System.IO.File]::Exists($path) -or ([System.IO.FileInfo]::new($path).Length -le 0)) {
            $missing += $file
        }
    }
    if ($missing.Count -gt 0) {
        Write-DoctorRow -Name 'certificate' -Status 'FAIL' -Detail ("certificate files missing or empty: " + ($missing -join ' ') + '; fix: ./cert.ps1 gen')
        return
    }
    if ([string]::IsNullOrEmpty($script:DoctorOpenSsl)) {
        $found = Invoke-DoctorQuiet { Find-AxonOpenSsl }
        if ($null -eq $found) {
            $script:DoctorOpenSsl = ''
        }
        else {
            $script:DoctorOpenSsl = [string]$found
        }
    }
    if ([string]::IsNullOrEmpty($script:DoctorOpenSsl)) {
        Write-DoctorRow -Name 'certificate' -Status 'FAIL' -Detail "openssl not found; fix: $(Get-DoctorInstallHint openssl)"
        return
    }
    $ca = "$dir/axon-dev-ca.crt"
    $leaf = "$dir/axon.local.crt"
    Invoke-DoctorOpenSsl -Arguments @('verify', '-CAfile', $ca, '-purpose', 'sslserver', '-verify_hostname', 'axon.local', $leaf)
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'certificate' -Status 'FAIL' -Detail 'certificate failed chain, purpose or hostname verification; fix: ./cert.ps1 gen'
        return
    }
    Invoke-DoctorOpenSsl -Arguments @('x509', '-checkend', '0', '-noout', '-in', $leaf)
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'certificate' -Status 'FAIL' -Detail 'server certificate is expired; fix: ./cert.ps1 gen'
        return
    }
    Invoke-DoctorOpenSsl -Arguments @('x509', '-checkend', '2592000', '-noout', '-in', $leaf)
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'certificate' -Status 'WARN' -Detail 'server certificate expires within 30 days; fix: ./cert.ps1 gen'
        return
    }
    Write-DoctorRow -Name 'certificate' -Status 'PASS' -Detail 'certificate chain, purpose, hostname and expiry are valid'
}

function Test-DoctorCertificateTrusted {
    $dir = ConvertTo-DoctorToolPath (Get-AxonCertDir)
    $ca = "$dir/axon-dev-ca.crt"
    $leaf = "$dir/axon.local.crt"
    if (-not [System.IO.File]::Exists($ca) -or ([System.IO.FileInfo]::new($ca).Length -le 0)) {
        Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail "missing $ca; fix: ./cert.ps1 gen"
        return
    }
    switch ($script:DoctorOs) {
        'windows' {
            if ([string]::IsNullOrEmpty($script:DoctorOpenSsl)) {
                $found = Invoke-DoctorQuiet { Find-AxonOpenSsl }
                $script:DoctorOpenSsl = if ($null -eq $found) { '' } else { [string]$found }
            }
            if ([string]::IsNullOrEmpty($script:DoctorOpenSsl)) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail "openssl not found; fix: $(Get-DoctorInstallHint openssl)"
                return
            }
            Invoke-DoctorOpenSsl -Arguments @('x509', '-noout', '-fingerprint', '-sha1', '-in', $ca)
            if ($script:DoctorRc -ne 0) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail 'could not compute the CA fingerprint; fix: ./cert.ps1 gen'
                return
            }
            $fingerprint = ([regex]::Replace($script:DoctorOut, '[^0-9A-Fa-f]', '')).ToLowerInvariant()
            if ($fingerprint.Length -gt 40) {
                $fingerprint = $fingerprint.Substring($fingerprint.Length - 40)
            }
            if ($fingerprint.Length -ne 40) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail 'could not parse the CA fingerprint; fix: ./cert.ps1 gen'
                return
            }
            $certutil = Get-DoctorCommand -Name 'certutil'
            if ([string]::IsNullOrEmpty($certutil)) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail 'certutil not found; fix: run ./cert.ps1 trust on Windows'
                return
            }
            Invoke-DoctorCapture -FilePath $certutil -Arguments @('-store', 'Root', 'Axon Development CA')
            if ($script:DoctorRc -ne 0) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail 'the dev CA is not trusted in the Root store; fix: ./cert.ps1 trust'
                return
            }
            $normalized = ([regex]::Replace($script:DoctorOut, '[^0-9A-Fa-f]', '')).ToLowerInvariant()
            if ($normalized.Contains($fingerprint)) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'PASS' -Detail 'the dev CA is trusted in the Windows Root store'
            }
            else {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail 'the dev CA is not trusted in the Root store; fix: ./cert.ps1 trust'
            }
        }
        'macos' {
            if (-not [System.IO.File]::Exists($leaf) -or ([System.IO.FileInfo]::new($leaf).Length -le 0)) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail "missing $leaf; fix: ./cert.ps1 gen"
                return
            }
            $security = Get-DoctorCommand -Name 'security'
            if ([string]::IsNullOrEmpty($security)) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail 'security not found; fix: run ./cert.ps1 trust'
                return
            }
            Invoke-DoctorCapture -FilePath $security -Arguments @('verify-cert', '-L', '-c', $leaf)
            if ($script:DoctorRc -ne 0) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail 'the dev certificate is not trusted; fix: ./cert.ps1 trust'
                return
            }
            Write-DoctorRow -Name 'certificate-trusted' -Status 'PASS' -Detail 'the dev certificate is trusted'
        }
        default {
            if (-not [System.IO.File]::Exists($leaf) -or ([System.IO.FileInfo]::new($leaf).Length -le 0)) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail "missing $leaf; fix: ./cert.ps1 gen"
                return
            }
            if ([string]::IsNullOrEmpty($script:DoctorOpenSsl)) {
                $found = Invoke-DoctorQuiet { Find-AxonOpenSsl }
                $script:DoctorOpenSsl = if ($null -eq $found) { '' } else { [string]$found }
            }
            if ([string]::IsNullOrEmpty($script:DoctorOpenSsl)) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail "openssl not found; fix: $(Get-DoctorInstallHint openssl)"
                return
            }
            Invoke-DoctorOpenSsl -Arguments @('verify', $leaf)
            if ($script:DoctorRc -ne 0) {
                Write-DoctorRow -Name 'certificate-trusted' -Status 'FAIL' -Detail 'the dev certificate is not trusted by the system store; fix: ./cert.ps1 trust'
                return
            }
            Write-DoctorRow -Name 'certificate-trusted' -Status 'PASS' -Detail 'the dev certificate is trusted by the system store'
        }
    }
}

function Test-DoctorHosts {
    $file = ''
    if (-not [string]::IsNullOrEmpty($env:AXON_HOSTS_FILE)) {
        $file = $env:AXON_HOSTS_FILE
    }
    elseif ($script:DoctorOs -ceq 'windows') {
        $root = if ([string]::IsNullOrEmpty($env:SystemRoot)) { 'C:\Windows' } else { $env:SystemRoot }
        $file = "$root/System32/drivers/etc/hosts"
    }
    else {
        $file = '/etc/hosts'
    }
    if (-not [System.IO.File]::Exists($file)) {
        Write-DoctorRow -Name 'hosts' -Status 'FAIL' -Detail "hosts file is not readable: $file; add '127.0.0.1 axon.local' and '::1 axon.local'"
        return
    }
    $foundV4 = $false
    $foundV6 = $false
    try {
        $lines = [System.IO.File]::ReadAllLines($file)
    }
    catch {
        Write-DoctorRow -Name 'hosts' -Status 'FAIL' -Detail "hosts file is not readable: $file; add '127.0.0.1 axon.local' and '::1 axon.local'"
        return
    }
    foreach ($raw in $lines) {
        $line = $raw.TrimEnd("`r")
        $comment = $line.IndexOf('#')
        if ($comment -ge 0) {
            $line = $line.Substring(0, $comment)
        }
        $trimmed = $line.Trim()
        if ($trimmed.Length -eq 0) {
            continue
        }
        $parts = $trimmed -split '\s+'
        if ($parts.Count -lt 2) {
            continue
        }
        $address = $parts[0]
        foreach ($token in $parts[1..($parts.Count - 1)]) {
            if ($token -ceq 'axon.local') {
                if ($address -ceq '127.0.0.1') {
                    $foundV4 = $true
                }
                elseif ($address -ceq '::1') {
                    $foundV6 = $true
                }
            }
        }
    }
    if (-not $foundV4 -or -not $foundV6) {
        Write-DoctorRow -Name 'hosts' -Status 'FAIL' -Detail "hosts is missing an axon.local entry; add both '127.0.0.1 axon.local' and '::1 axon.local' to $file"
    }
    else {
        Write-DoctorRow -Name 'hosts' -Status 'PASS' -Detail 'hosts maps axon.local to 127.0.0.1 and ::1'
    }
}

function Invoke-DoctorLocalPsqlCapture {
    param([string[]]$Arguments = @())
    [void][System.IO.Directory]::CreateDirectory($AxonTmpDir)
    $outFile = "$AxonTmpDir/doctor-out-" + [System.Guid]::NewGuid().ToString('N')
    $errFile = "$AxonTmpDir/doctor-err-" + [System.Guid]::NewGuid().ToString('N')
    try {
        Invoke-AxonLocalPostgresStream -Database 'axon' -Tool 'psql' -Arguments $Arguments -OutputPath $outFile -ErrorPath $errFile
        $code = $LASTEXITCODE
        $text = ''
        if ([System.IO.File]::Exists($outFile)) {
            $text = [System.IO.File]::ReadAllText($outFile)
        }
        $script:DoctorOut = $text
        $script:DoctorRc = $code
    }
    finally {
        if ([System.IO.File]::Exists($outFile)) {
            Remove-Item -LiteralPath $outFile -Force -ErrorAction SilentlyContinue
        }
        if ([System.IO.File]::Exists($errFile)) {
            Remove-Item -LiteralPath $errFile -Force -ErrorAction SilentlyContinue
        }
    }
}

function Test-DoctorPostgres {
    if ($script:DoctorOffline) {
        Write-DoctorRow -Name 'postgres' -Status 'SKIP' -Detail 'offline'
        return
    }
    $script:DoctorPostgresChecked = $true
    $script:DoctorPostgresOk = $false
    if (-not (Invoke-DoctorQuiet { Read-AxonDevDb })) {
        Write-DoctorRow -Name 'postgres' -Status 'FAIL' -Detail 'development database URL could not be read; fix: repair backend/config/development.toml'
        return
    }
    if (-not (Invoke-DoctorQuiet { Test-AxonPostgresEnvironment -Expected 'development' -Required })) {
        Write-DoctorRow -Name 'postgres' -Status 'FAIL' -Detail 'axon-postgres is not the running development container; fix: ./compose.ps1 up development'
        return
    }
    $port = [int]$global:AxonDevDbPort
    if (-not (Test-AxonDevPort -Port $port)) {
        Write-DoctorRow -Name 'postgres' -Status 'FAIL' -Detail "development port $port is not published from axon-postgres 5432/tcp; fix: recreate the development stack with ./compose.ps1 up development"
        return
    }
    Invoke-DoctorLocalPsqlCapture -Arguments @('-c', 'SELECT 1')
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'postgres' -Status 'FAIL' -Detail 'Postgres did not answer SELECT 1 in axon; fix: check ./compose.ps1 logs development axon-postgres'
        return
    }
    $script:DoctorPostgresOk = $true
    Write-DoctorRow -Name 'postgres' -Status 'PASS' -Detail "development Postgres is running, published on port $port and answers SELECT 1"
}

function Test-DoctorMigration {
    if ($script:DoctorOffline) {
        Write-DoctorRow -Name 'migration' -Status 'SKIP' -Detail 'offline'
        return
    }
    if ($script:DoctorPostgresChecked -and (-not $script:DoctorPostgresOk)) {
        Write-DoctorRow -Name 'migration' -Status 'SKIP' -Detail 'postgres is unavailable'
        return
    }
    if (-not $script:DoctorPostgresChecked) {
        if (-not (Invoke-DoctorQuiet { Test-AxonPostgresEnvironment -Expected 'development' -Required })) {
            Write-DoctorRow -Name 'migration' -Status 'FAIL' -Detail 'development Postgres is unavailable; fix: ./compose.ps1 up development'
            return
        }
    }
    Invoke-DoctorLocalPsqlCapture -Arguments @('-t', '-A', '-c', "SELECT to_regclass('public._sqlx_migrations')")
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'migration' -Status 'FAIL' -Detail 'could not inspect public._sqlx_migrations; fix: check Postgres connectivity and permissions'
        return
    }
    $tableOut = ([regex]::Replace($script:DoctorOut, '[\r\n ]', ''))
    if ($tableOut.Length -eq 0) {
        Write-DoctorRow -Name 'migration' -Status 'SKIP' -Detail 'database has no migration table; run cargo serve'
        return
    }
    Invoke-DoctorLocalPsqlCapture -Arguments @('-t', '-A', '-F', '|', '-c', "SELECT version, success, encode(checksum, 'hex') FROM public._sqlx_migrations WHERE version = 1")
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'migration' -Status 'FAIL' -Detail 'could not read migration 1; fix: check Postgres connectivity and permissions'
        return
    }
    $row = ($script:DoctorOut -split "`n" | ForEach-Object { $_.TrimEnd("`r") } | Where-Object { $_.Trim().Length -gt 0 } | Select-Object -First 1)
    if ($null -eq $row -or [string]::IsNullOrEmpty($row)) {
        Write-DoctorRow -Name 'migration' -Status 'SKIP' -Detail 'database has no applied migration 1; run cargo serve'
        return
    }
    $parts = ([string]$row).Split('|')
    if ($parts.Count -lt 3) {
        Write-DoctorRow -Name 'migration' -Status 'FAIL' -Detail 'could not read migration 1; fix: check Postgres connectivity and permissions'
        return
    }
    $success = $parts[1]
    $hex = $parts[2].ToLowerInvariant()
    if ($success -cne 't' -and $success -cne 'true') {
        Write-DoctorRow -Name 'migration' -Status 'FAIL' -Detail 'migration 1 failed or is marked unsuccessful; fix: ./db.ps1 drop development (this deletes all data in the axon database)'
        return
    }
    if ([string]::IsNullOrEmpty($script:DoctorOpenSsl)) {
        $found = Invoke-DoctorQuiet { Find-AxonOpenSsl }
        $script:DoctorOpenSsl = if ($null -eq $found) { '' } else { [string]$found }
    }
    if ([string]::IsNullOrEmpty($script:DoctorOpenSsl)) {
        Write-DoctorRow -Name 'migration' -Status 'FAIL' -Detail "openssl not found; fix: $(Get-DoctorInstallHint openssl)"
        return
    }
    $migrationFile = ConvertTo-DoctorToolPath "$AxonRoot/backend/crates/data/migrations/0001_InitialSchema.sql"
    Invoke-DoctorOpenSsl -Arguments @('dgst', '-sha384', $migrationFile)
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'migration' -Status 'FAIL' -Detail 'could not hash 0001_InitialSchema.sql; fix: verify openssl and backend/crates/data/migrations/0001_InitialSchema.sql'
        return
    }
    $matches = [regex]::Matches($script:DoctorOut, '[0-9a-fA-F]{96}')
    $expected = ''
    if ($matches.Count -gt 0) {
        $expected = $matches[$matches.Count - 1].Value.ToLowerInvariant()
    }
    if ([string]::IsNullOrEmpty($expected) -or $hex -cne $expected) {
        Write-DoctorRow -Name 'migration' -Status 'FAIL' -Detail 'migration 1 checksum differs from 0001_InitialSchema.sql; fix: ./db.ps1 drop development (this deletes all data in the axon database)'
        return
    }
    Write-DoctorRow -Name 'migration' -Status 'PASS' -Detail 'applied migration 1 matches 0001_InitialSchema.sql'
}

function Get-DoctorLocalIssuer {
    $issuer = 'https://axon.local:44400'
    foreach ($name in @('development.toml', 'local.toml')) {
        $file = "$AxonRoot/backend/config/$name"
        if ([System.IO.File]::Exists($file)) {
            $found = (Read-DoctorAuthToml -Path $file)['auth.oidc.issuer']
            if (-not [string]::IsNullOrEmpty($found)) {
                $issuer = $found
            }
        }
    }
    return $issuer
}

function Test-DoctorIdentity {
    if ($script:DoctorOffline) {
        Write-DoctorRow -Name 'identity' -Status 'SKIP' -Detail 'offline'
        return
    }
    $curl = Get-DoctorCommand -Name 'curl'
    if ([string]::IsNullOrEmpty($curl)) {
        Write-DoctorRow -Name 'identity' -Status 'FAIL' -Detail 'curl not found; fix: install curl'
        return
    }
    $argsList = @('--disable', '--fail', '--silent', '--show-error', '--connect-timeout', '5', '--max-time', '15')
    if ($script:DoctorOs -ceq 'windows') {
        $argsList += '--ssl-revoke-best-effort'
    }
    $argsList += 'https://axon.local:44400/.well-known/openid-configuration'
    Invoke-DoctorCapture -FilePath $curl -Arguments $argsList
    if ($script:DoctorRc -ne 0) {
        Write-DoctorRow -Name 'identity' -Status 'FAIL' -Detail 'Zitadel discovery failed over trusted TLS; fix: ./compose.ps1 up development, check hosts and ./cert.ps1 trust'
        return
    }
    $expectedIssuer = Get-DoctorLocalIssuer
    $actual = ''
    if ($script:DoctorOut -match '"issuer"\s*:\s*"([^"]*)"') {
        $actual = $Matches[1]
    }
    if ([string]::IsNullOrEmpty($actual) -or $actual -cne $expectedIssuer) {
        Write-DoctorRow -Name 'identity' -Status 'FAIL' -Detail "Zitadel discovery issuer does not match $expectedIssuer; fix: ./compose.ps1 up development, check hosts and ./cert.ps1 trust"
        return
    }
    Write-DoctorRow -Name 'identity' -Status 'PASS' -Detail 'Zitadel discovery answers over trusted TLS'
}

function Remove-DoctorTomlComment {
    param([AllowEmptyString()][string]$InputText)
    $builder = [System.Text.StringBuilder]::new()
    $quote = ''
    $i = 0
    while ($i -lt $InputText.Length) {
        $c = $InputText[$i]
        if ($quote.Length -gt 0) {
            if ($c -eq '\' -and $quote -eq '"' -and ($i + 1) -lt $InputText.Length) {
                [void]$builder.Append($c)
                [void]$builder.Append($InputText[$i + 1])
                $i += 2
                continue
            }
            [void]$builder.Append($c)
            if ($c -eq $quote) {
                $quote = ''
            }
            $i += 1
            continue
        }
        if ($c -eq '"' -or $c -eq "'") {
            $quote = [string]$c
            [void]$builder.Append($c)
            $i += 1
            continue
        }
        if ($c -eq '#') {
            break
        }
        [void]$builder.Append($c)
        $i += 1
    }
    return $builder.ToString()
}

function ConvertFrom-DoctorQuotedValue {
    param([AllowEmptyString()][string]$Value)
    $trimmed = $Value.Trim()
    if ($trimmed.Length -ge 2 -and $trimmed.StartsWith('"') -and $trimmed.EndsWith('"')) {
        return $trimmed.Substring(1, $trimmed.Length - 2)
    }
    if ($trimmed.Length -ge 2 -and $trimmed.StartsWith("'") -and $trimmed.EndsWith("'")) {
        return $trimmed.Substring(1, $trimmed.Length - 2)
    }
    return $trimmed
}

function Test-DoctorArrayClosed {
    param([AllowEmptyString()][string]$Value)
    $quote = ''
    $i = 0
    while ($i -lt $Value.Length) {
        $c = $Value[$i]
        if ($quote.Length -gt 0) {
            if ($c -eq '\' -and $quote -eq '"') {
                $i += 2
                continue
            }
            if ([string]$c -eq $quote) {
                $quote = ''
            }
        }
        else {
            if ($c -eq '"' -or $c -eq "'") {
                $quote = [string]$c
            }
            elseif ($c -eq ']') {
                return $true
            }
        }
        $i += 1
    }
    return $false
}

function Get-DoctorArrayItems {
    param([AllowEmptyString()][string]$Raw)
    $items = @()
    $item = ''
    $quote = ''
    $i = 0
    while ($i -lt $Raw.Length) {
        $c = $Raw[$i]
        if ($quote.Length -gt 0) {
            if ($c -eq '\' -and $quote -eq '"' -and ($i + 1) -lt $Raw.Length) {
                $item += [string]$Raw[$i + 1]
                $i += 2
                continue
            }
            if ([string]$c -eq $quote) {
                $quote = ''
            }
            else {
                $item += [string]$c
            }
            $i += 1
            continue
        }
        if ($c -eq '"' -or $c -eq "'") {
            $quote = [string]$c
            $i += 1
        }
        elseif ($c -eq ',') {
            $items += $item.Trim()
            $item = ''
            $i += 1
        }
        else {
            $item += [string]$c
            $i += 1
        }
    }
    $items += $item.Trim()
    return $items
}

# Records one key of the auth tables. An inline table recurses with its own path.
function Set-DoctorTomlValue {
    param(
        [Parameter(Mandatory)][hashtable]$Values,
        [Parameter(Mandatory)][string]$Path,
        [AllowEmptyString()][string]$Value
    )
    $path = $Path -replace '[\s"'']', ''
    $value = $Value.Trim()
    if ($value.StartsWith('{')) {
        Read-DoctorInlineTable -Values $Values -Path $path -Body $value
        return
    }
    if ($path -ceq 'auth.oidc.audiences') {
        if ($value.StartsWith('[')) { $value = $value.Substring(1) }
        if ($value.EndsWith(']')) { $value = $value.Substring(0, $value.Length - 1) }
        # Any character left means a nonempty audience.
        $Values[$path] = @(Get-DoctorArrayItems -Raw $value) -join ''
        return
    }
    $Values[$path] = ConvertFrom-DoctorQuotedValue -Value $value
}

function Read-DoctorInlineTable {
    param(
        [Parameter(Mandatory)][hashtable]$Values,
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Body
    )
    $text = $Body.Substring(1)
    if ($text.EndsWith('}')) { $text = $text.Substring(0, $text.Length - 1) }
    $text += ','
    $pair = ''
    $quote = ''
    $depth = 0
    for ($i = 0; $i -lt $text.Length; $i++) {
        $c = [string]$text[$i]
        if ($quote.Length -gt 0) {
            if ($c -ceq '\' -and $quote -ceq '"' -and ($i + 1) -lt $text.Length) {
                $i += 1
                $c += [string]$text[$i]
            }
            elseif ($c -ceq $quote) {
                $quote = ''
            }
        }
        elseif ($c -ceq '"' -or $c -ceq "'") {
            $quote = $c
        }
        elseif ($c -ceq '[' -or $c -ceq '{') {
            $depth += 1
        }
        elseif ($c -ceq ']' -or $c -ceq '}') {
            $depth -= 1
        }
        elseif ($c -ceq ',' -and $depth -eq 0) {
            $eq = $pair.IndexOf('=')
            if ($eq -ge 0) {
                Set-DoctorTomlValue -Values $Values -Path "$Path.$($pair.Substring(0, $eq))" -Value $pair.Substring($eq + 1)
            }
            $pair = ''
            continue
        }
        $pair += $c
    }
}

# Reads a TOML file's values by dotted path, from the table, dotted and inline forms.
function Read-DoctorAuthToml {
    param([Parameter(Mandatory)][string]$Path)
    $values = [hashtable]::new([System.StringComparer]::Ordinal)
    $lines = [System.IO.File]::ReadAllLines($Path)
    $section = ''
    for ($i = 0; $i -lt $lines.Count; $i++) {
        $trimmed = (Remove-DoctorTomlComment -InputText $lines[$i]).Trim()
        if ($trimmed -match '^\[([^\]]*)\]') {
            $section = $Matches[1].Trim()
            continue
        }
        $eq = $trimmed.IndexOf('=')
        if ($eq -lt 1) {
            continue
        }
        $key = $trimmed.Substring(0, $eq)
        $value = $trimmed.Substring($eq + 1).Trim()
        if ($value.StartsWith('[')) {
            while (-not (Test-DoctorArrayClosed -Value $value) -and ($i + 1) -lt $lines.Count) {
                $i += 1
                $value += "`n" + (Remove-DoctorTomlComment -InputText $lines[$i])
            }
        }
        $full = if ($section.Length -gt 0) { "$section.$key" } else { $key }
        Set-DoctorTomlValue -Values $values -Path $full -Value $value
    }
    return $values
}

function Test-DoctorZitadelBootstrap {
    $file = "$AxonRoot/backend/config/local.toml"
    if (-not [System.IO.File]::Exists($file)) {
        Write-DoctorRow -Name 'zitadel-bootstrap' -Status 'FAIL' -Detail 'backend/config/local.toml is missing; fix: cargo xtask zitadel-bootstrap'
        return
    }
    $values = Read-DoctorAuthToml -Path $file
    $web = [string]$values['auth.oidc.web_client_id']
    $app = [string]$values['auth.oidc.app_client_id']
    $cli = [string]$values['auth.oidc.cli_client_id']
    $audiences = [string]$values['auth.oidc.audiences']
    $email = [string]$values['auth.bootstrap.admin_email']
    $subject = [string]$values['auth.bootstrap.admin_subject']
    $issues = ''
    if ([string]::IsNullOrEmpty($web) -or [string]::IsNullOrEmpty($app) -or [string]::IsNullOrEmpty($cli)) {
        $issues = 'local.toml is missing one or more OIDC client ids; fix: cargo xtask zitadel-bootstrap'
    }
    if ($audiences.Length -eq 0) {
        if ($issues.Length -gt 0) { $issues += '; ' }
        $issues += 'local.toml needs a nonempty auth.oidc.audiences list; fix: cargo xtask zitadel-bootstrap'
    }
    if ($email.Length -gt 0 -and $subject.Length -gt 0) {
        if ($issues.Length -gt 0) { $issues += '; ' }
        $issues += 'local.toml sets both admin_email and admin_subject; keep exactly one by editing the file manually'
    }
    elseif ($email.Length -eq 0 -and $subject.Length -eq 0) {
        if ($issues.Length -gt 0) { $issues += '; ' }
        $issues += 'local.toml needs exactly one nonempty admin_email or admin_subject; fix: cargo xtask zitadel-bootstrap'
    }
    if ($issues.Length -gt 0) {
        Write-DoctorRow -Name 'zitadel-bootstrap' -Status 'FAIL' -Detail $issues
    }
    else {
        Write-DoctorRow -Name 'zitadel-bootstrap' -Status 'PASS' -Detail 'local.toml has the client ids, audience and bootstrap rule'
    }
}

function Test-DoctorWebPackages {
    $root = "$AxonRoot/web"
    if (-not [System.IO.File]::Exists("$root/package.json")) {
        Write-DoctorRow -Name 'web-packages' -Status 'SKIP' -Detail 'web/package.json is not present before contract 04'
        return
    }
    $modules = "$root/node_modules/.modules.yaml"
    if ([System.IO.File]::Exists($modules) -and ([System.IO.FileInfo]::new($modules).Length -gt 0)) {
        Write-DoctorRow -Name 'web-packages' -Status 'PASS' -Detail 'web packages are installed'
        return
    }
    if ([System.IO.Directory]::Exists("$root/node_modules")) {
        $entries = @(Get-ChildItem -LiteralPath "$root/node_modules" -Force -ErrorAction SilentlyContinue)
        if ($entries.Count -gt 0) {
            Write-DoctorRow -Name 'web-packages' -Status 'PASS' -Detail 'web packages are installed'
            return
        }
    }
    Write-DoctorRow -Name 'web-packages' -Status 'WARN' -Detail 'web packages are not installed; fix: pnpm --dir web install'
}

function Invoke-DoctorMain {
    param([AllowEmptyCollection()][string[]]$Arguments = @())
    $allArgs = @($Arguments)
    if ($allArgs.Count -eq 0) {
        Show-DoctorHelp
        exit 0
    }
    $command = [string]$allArgs[0]
    if ($command -ceq 'help' -or $command -ceq '-h' -or $command -ceq '--help') {
        Show-DoctorHelp
        exit 0
    }
    if ($command -cne 'check') {
        Exit-DoctorUsage -Message "unknown command '$command'"
    }
    $rest = @()
    if ($allArgs.Count -gt 1) {
        $rest = @($allArgs[1..($allArgs.Count - 1)])
    }
    if ($rest.Count -gt 1) {
        Exit-DoctorUsage -Message "unexpected argument '$($rest[1])'"
    }
    if ($rest.Count -eq 1) {
        $envArg = [string]$rest[0]
        if ($envArg.StartsWith('-')) {
            Exit-DoctorUsage -Message "unknown option '$envArg'"
        }
        $script:DoctorEnv = Resolve-AxonEnvironment -Value $envArg -Script './doctor.ps1'
    }
    else {
        $script:DoctorEnv = 'development'
    }
    if (Test-Path -LiteralPath 'Env:AXON_DOCTOR_OFFLINE') {
        $offline = [string]$env:AXON_DOCTOR_OFFLINE
        if ($offline.Length -eq 0 -or $offline -ceq '0') {
            $script:DoctorOffline = $false
        }
        elseif ($offline -ceq '1') {
            $script:DoctorOffline = $true
        }
        else {
            Exit-DoctorUsage -Message 'AXON_DOCTOR_OFFLINE must be 0, 1 or empty'
        }
    }
    Set-DoctorOs
    Build-DoctorSelection -Environment $script:DoctorEnv
    if ($script:DoctorEnv -ceq 'development') {
        if (Test-DoctorSelected -Name 'docker') { Test-DoctorDocker }
        if (Test-DoctorSelected -Name 'cargo') { Test-DoctorCargo }
        if (Test-DoctorSelected -Name 'sqlx') { Test-DoctorSqlx }
        if (Test-DoctorSelected -Name '7z') { Test-Doctor7z }
        if (Test-DoctorSelected -Name 'openssl') { Test-DoctorOpenSsl }
        if (Test-DoctorSelected -Name 'pnpm') { Test-DoctorPnpm }
        if (Test-DoctorSelected -Name 'flutter') { Test-DoctorFlutter }
        if (Test-DoctorSelected -Name 'vault') { Test-DoctorVault }
        if (Test-DoctorSelected -Name 'certificate') { Test-DoctorCertificate }
        if (Test-DoctorSelected -Name 'certificate-trusted') { Test-DoctorCertificateTrusted }
        if (Test-DoctorSelected -Name 'hosts') { Test-DoctorHosts }
        if (Test-DoctorSelected -Name 'postgres') { Test-DoctorPostgres }
        if (Test-DoctorSelected -Name 'migration') { Test-DoctorMigration }
        if (Test-DoctorSelected -Name 'identity') { Test-DoctorIdentity }
        if (Test-DoctorSelected -Name 'zitadel-bootstrap') { Test-DoctorZitadelBootstrap }
        if (Test-DoctorSelected -Name 'web-packages') { Test-DoctorWebPackages }
    }
    else {
        if (Test-DoctorSelected -Name 'vault') { Test-DoctorVault }
        if (Test-DoctorSelected -Name 'deployment') { Test-DoctorDeployment }
    }
    if ($script:DoctorFailed) {
        exit 1
    }
    exit 0
}

$doctorScriptArgs = @($args)
Invoke-DoctorMain -Arguments $doctorScriptArgs
