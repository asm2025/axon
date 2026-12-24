#Requires -Version 7.0
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Rest,
    [switch]$App,
    [switch]$Volumes,
    [switch]$Force
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts/lib/common.ps1')

function Write-ComposeLine {
    param([AllowEmptyString()][string]$Text = '')
    [Console]::Out.Write("$Text`n")
}

function Show-ComposeHelp {
    $lines = @(
        'compose: run Docker Compose for one environment (base file plus one overlay).',
        '',
        'USAGE',
        '  ./compose.ps1 <command> [env] [options]',
        '',
        'COMMANDS',
        '  up [env] [-App]         Start the stack in the background and wait until healthy; qa and production use existing images only.',
        '  down [env] [-Volumes] [-Force]',
        '                          Stop and remove the stack''s containers (and volumes with -Volumes).',
        '  restart [env]           Restart running containers of the stack.',
        '  ps [env]                List containers of the stack.',
        '  logs [env] [service]    Follow container logs (one service, or all).',
        '  config [env]            Print the resolved compose configuration without expanding vault files.',
        '  build [env]             Build the stack''s images (qa also tags version and Git commit; production replaces AXON_SERVER_IMAGE and AXON_WEB_IMAGE, so never run it on a deployment host).',
        '  help                    Show this help.',
        '',
        'OPTIONS',
        '  env                     development (default), qa or production; every qa and production command needs the settings of docker/.env.',
        '  -App                    up (development only): also start the app profile (axon-server, axon-web, axon-nginx-app).',
        '  -Volumes                down: also remove named volumes; asks you to type the environment name.',
        '  -Force                  down -Volumes: skip the confirmation in development and qa; required in production (which still asks).',
        '',
        'EXAMPLES',
        '  ./compose.ps1 up',
        '  ./compose.ps1 up development -App',
        '  ./compose.ps1 logs development axon-postgres',
        '  ./compose.ps1 down development -Volumes',
        '  ./compose.ps1 config development',
        '',
        'EXIT CODES',
        '  0  success',
        '  1  refused guard, unconfirmed prompt or failure',
        '  2  usage error',
        '  *  exit code returned by docker compose',
        '',
        'MORE',
        '  docs/scripts.md'
    )
    foreach ($line in $lines) {
        Write-ComposeLine -Text $line
    }
}

function Exit-ComposeUsage {
    param([Parameter(Mandatory)][string]$Message)
    Exit-AxonUsage -Script './compose.ps1' -Message $Message
}

function Confirm-ComposeOptions {
    param(
        [Parameter(Mandatory)][string]$Command,
        [bool]$AllowApp = $false,
        [bool]$AllowVolumes = $false,
        [bool]$AllowForce = $false
    )
    if ($App -and (-not $AllowApp)) {
        Exit-ComposeUsage -Message "unknown option '-App' for $Command"
    }
    if ($Volumes -and (-not $AllowVolumes)) {
        Exit-ComposeUsage -Message "unknown option '-Volumes' for $Command"
    }
    if ($Force -and (-not $AllowForce)) {
        Exit-ComposeUsage -Message "unknown option '-Force' for $Command"
    }
}

function Assert-ComposeEnvironment {
    param([Parameter(Mandatory)][string]$Environment)
    if ($null -eq (Get-AxonComposeFiles -Environment $Environment)) {
        exit 1
    }
    if (-not (Test-AxonPostgresEnvironment -Expected $Environment)) {
        exit 1
    }
}

function Resolve-ComposeTarget {
    param(
        [Parameter(Mandatory)][string]$Command,
        [AllowEmptyCollection()][string[]]$CommandArgs = @()
    )
    $envArg = ''
    $haveEnv = $false
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-ComposeUsage -Message "unknown option '$arg' for $Command"
        }
        if ($haveEnv) {
            Exit-ComposeUsage -Message "unexpected argument '$arg'"
        }
        $envArg = $arg
        $haveEnv = $true
    }
    if ($haveEnv) {
        return (Resolve-AxonEnvironment -Value $envArg -Script './compose.ps1')
    }
    return 'development'
}

function Invoke-ComposeUp {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    Confirm-ComposeOptions -Command 'up' -AllowApp $true
    $envName = Resolve-ComposeTarget -Command 'up' -CommandArgs $CommandArgs
    if ($App -and ($envName -cne 'development')) {
        Exit-ComposeUsage -Message '-App is only supported in development'
    }
    Assert-ComposeEnvironment -Environment $envName
    $arguments = @()
    if ($App) {
        $arguments += @('--profile', 'app')
    }
    $arguments += @('up', '-d', '--wait')
    if ($envName -cne 'development') {
        $arguments += '--no-build'
    }
    Invoke-AxonCompose -Environment $envName -Arguments $arguments
    exit $LASTEXITCODE
}

function Invoke-ComposeDown {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    Confirm-ComposeOptions -Command 'down' -AllowVolumes $true -AllowForce $true
    $envName = Resolve-ComposeTarget -Command 'down' -CommandArgs $CommandArgs
    if ($Force -and (-not $Volumes)) {
        Exit-ComposeUsage -Message '-Force requires -Volumes'
    }
    if (-not $Volumes) {
        Assert-ComposeEnvironment -Environment $envName
        $arguments = @()
        if ($envName -ceq 'development') {
            $arguments += @('--profile', 'app')
        }
        $arguments += @('down')
        Invoke-AxonCompose -Environment $envName -Arguments $arguments
        exit $LASTEXITCODE
    }
    $files = Get-AxonComposeFiles -Environment $envName
    if ($null -eq $files) {
        exit 1
    }
    if (($envName -ceq 'production') -and (-not $Force)) {
        Write-AxonError -Message 'refusing to remove production volumes without -Force'
        exit 1
    }
    if (-not (Test-AxonPostgresEnvironment -Expected $envName)) {
        exit 1
    }
    if (($envName -ceq 'production') -or (-not $Force)) {
        $prompt = "This removes the $envName volumes. Type '$envName' to confirm"
        if (-not (Confirm-AxonAction -Prompt $prompt -Expected $envName)) {
            exit 1
        }
    }
    $arguments = @()
    if ($envName -ceq 'development') {
        $arguments += @('--profile', 'app')
    }
    $arguments += @('down', '--volumes')
    Invoke-AxonCompose -Environment $envName -Arguments $arguments
    exit $LASTEXITCODE
}

function Invoke-ComposeRestart {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    Confirm-ComposeOptions -Command 'restart'
    $envName = Resolve-ComposeTarget -Command 'restart' -CommandArgs $CommandArgs
    Assert-ComposeEnvironment -Environment $envName
    $arguments = @()
    if ($envName -ceq 'development') {
        $arguments += @('--profile', 'app')
    }
    $arguments += @('restart')
    Invoke-AxonCompose -Environment $envName -Arguments $arguments
    exit $LASTEXITCODE
}

function Invoke-ComposePs {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    Confirm-ComposeOptions -Command 'ps'
    $envName = Resolve-ComposeTarget -Command 'ps' -CommandArgs $CommandArgs
    $arguments = @()
    if ($envName -ceq 'development') {
        $arguments += @('--profile', 'app')
    }
    $arguments += @('ps')
    Invoke-AxonCompose -Environment $envName -Arguments $arguments
    exit $LASTEXITCODE
}

function Invoke-ComposeLogs {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    Confirm-ComposeOptions -Command 'logs'
    $positionals = [System.Collections.Generic.List[string]]::new()
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-ComposeUsage -Message "unknown option '$arg' for logs"
        }
        $positionals.Add($arg)
        if ($positionals.Count -gt 2) {
            Exit-ComposeUsage -Message "unexpected argument '$arg'"
        }
    }
    $envName = 'development'
    $service = ''
    $haveService = $false
    if ($positionals.Count -ge 1) {
        $envName = Resolve-AxonEnvironment -Value $positionals[0] -Script './compose.ps1'
    }
    if ($positionals.Count -ge 2) {
        $service = $positionals[1]
        $haveService = $true
    }
    $arguments = @()
    if ($envName -ceq 'development') {
        $arguments += @('--profile', 'app')
    }
    $arguments += @('logs', '-f')
    if ($haveService) {
        $arguments += $service
    }
    Invoke-AxonCompose -Environment $envName -Arguments $arguments
    exit $LASTEXITCODE
}

function Invoke-ComposeConfig {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    Confirm-ComposeOptions -Command 'config'
    $envName = Resolve-ComposeTarget -Command 'config' -CommandArgs $CommandArgs
    $arguments = @()
    if ($envName -ceq 'development') {
        $arguments += @('--profile', 'app')
    }
    $arguments += @('config', '--no-env-resolution')
    Invoke-AxonCompose -Environment $envName -Arguments $arguments
    exit $LASTEXITCODE
}

function Get-ComposeVersion {
    $cargo = Join-Path (Join-Path $AxonRoot 'backend') 'Cargo.toml'
    if (-not [System.IO.File]::Exists($cargo)) {
        return 'unversioned'
    }
    $inPkg = $false
    foreach ($raw in [System.IO.File]::ReadAllLines($cargo)) {
        $trimmed = $raw.TrimEnd("`r").Trim()
        if ($trimmed.Length -eq 0 -or $trimmed.StartsWith('#')) {
            continue
        }
        if ($trimmed.StartsWith('[')) {
            $inPkg = ($trimmed -ceq '[workspace.package]')
            continue
        }
        if ($inPkg -and $trimmed -cmatch '^version\s*=') {
            $value = $trimmed.Substring($trimmed.IndexOf('=') + 1).Trim()
            if ($value.Contains('#')) {
                $value = $value.Substring(0, $value.IndexOf('#')).Trim()
            }
            if (($value.StartsWith('"') -and $value.EndsWith('"') -and $value.Length -ge 2) -or
                ($value.StartsWith("'") -and $value.EndsWith("'") -and $value.Length -ge 2)) {
                $value = $value.Substring(1, $value.Length - 2)
            }
            if ($value.Length -gt 0) {
                return $value
            }
        }
    }
    return 'unversioned'
}

function Get-ComposeGitSha {
    $gitMarker = Join-Path $AxonRoot '.git'
    if (-not (Test-Path -LiteralPath $gitMarker)) {
        return 'unknown'
    }
    $git = Get-Command -Name 'git' -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    if ($null -eq $git) {
        return 'unknown'
    }
    $head = @() | & $git.Source '-C' $AxonRoot 'rev-parse' 'HEAD' 2>$null
    if ($LASTEXITCODE -ne 0) {
        return 'unknown'
    }
    $sha = (@($head) -join '').Trim()
    if ($sha.Length -eq 0) {
        return 'unknown'
    }
    if ($sha.Length -gt 12) {
        $sha = $sha.Substring(0, 12)
    }
    $status = @() | & $git.Source '-C' $AxonRoot 'status' '--porcelain' '--untracked-files=normal' '--' 'backend' 'web' 'docker/web' 'docker/server.Dockerfile' 'docker/web.Dockerfile' '.dockerignore' 2>$null
    # A failed status proves nothing about the tree, so it never earns a clean tag.
    $statusFailed = $LASTEXITCODE -ne 0
    $dirty = (@($status) -join '').Trim()
    if ($statusFailed -or $dirty.Length -gt 0) {
        return "$sha-dirty"
    }
    return $sha
}

function Invoke-ComposeBuild {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    Confirm-ComposeOptions -Command 'build'
    $envName = Resolve-ComposeTarget -Command 'build' -CommandArgs $CommandArgs
    $arguments = @()
    if ($envName -ceq 'development') {
        $arguments += @('--profile', 'app')
    }
    $arguments += @('build')
    $version = Get-ComposeVersion
    $sha = Get-ComposeGitSha
    $hadVersion = Test-Path -LiteralPath 'Env:AXON_VERSION'
    $savedVersion = if ($hadVersion) { [string]$env:AXON_VERSION } else { $null }
    $hadSha = Test-Path -LiteralPath 'Env:AXON_GIT_SHA'
    $savedSha = if ($hadSha) { [string]$env:AXON_GIT_SHA } else { $null }
    try {
        $env:AXON_VERSION = $version
        $env:AXON_GIT_SHA = $sha
        Invoke-AxonCompose -Environment $envName -Arguments $arguments
        $code = $LASTEXITCODE
    }
    finally {
        if ($hadVersion) {
            $env:AXON_VERSION = $savedVersion
        }
        else {
            Remove-Item -LiteralPath 'Env:AXON_VERSION' -ErrorAction SilentlyContinue
        }
        if ($hadSha) {
            $env:AXON_GIT_SHA = $savedSha
        }
        else {
            Remove-Item -LiteralPath 'Env:AXON_GIT_SHA' -ErrorAction SilentlyContinue
        }
    }
    exit $code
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
    if ($App) {
        Exit-ComposeUsage -Message "unknown command '-App'"
    }
    if ($Volumes) {
        Exit-ComposeUsage -Message "unknown command '-Volumes'"
    }
    if ($Force) {
        Exit-ComposeUsage -Message "unknown command '-Force'"
    }
    Show-ComposeHelp
    exit 0
}
$commandArgs = @()
if ($restList.Count -gt 1) {
    $commandArgs = @($restList[1..($restList.Count - 1)])
}
if ($command -ceq 'help' -or $command -ceq '-h' -or $command -ceq '--help') {
    Show-ComposeHelp
    exit 0
}
switch -CaseSensitive ($command) {
    'up' {
        Invoke-ComposeUp -CommandArgs $commandArgs
    }
    'down' {
        Invoke-ComposeDown -CommandArgs $commandArgs
    }
    'restart' {
        Invoke-ComposeRestart -CommandArgs $commandArgs
    }
    'ps' {
        Invoke-ComposePs -CommandArgs $commandArgs
    }
    'logs' {
        Invoke-ComposeLogs -CommandArgs $commandArgs
    }
    'config' {
        Invoke-ComposeConfig -CommandArgs $commandArgs
    }
    'build' {
        Invoke-ComposeBuild -CommandArgs $commandArgs
    }
    default {
        Exit-ComposeUsage -Message "unknown command '$command'"
    }
}
