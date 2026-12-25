#Requires -Version 7.0
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Rest
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts/lib/common.ps1')

function Write-JsLine {
    param([AllowEmptyString()][string]$Text = '')
    [Console]::Out.Write("$Text`n")
}

function Show-JsHelp {
    $lines = @(
        'js: run pnpm in web/ and check the web client.',
        '',
        'USAGE',
        '  ./js.ps1 <command>',
        '',
        'COMMANDS',
        '  install                 Install the web packages.',
        '  update                  Update the web packages within package.json ranges.',
        '  self-update             Update pnpm itself and move the packageManager pin in web/package.json.',
        '  build                   Build the web client.',
        '  check                   Run typecheck, lint, format:check, test and build, stopping at the first failure.',
        '  clean                   Remove generated folders from web/ without pnpm.',
        '  list                    List the web packages.',
        '  audit                   Audit the web packages at high severity, the level CI uses.',
        '  outdated                List outdated web packages.',
        '  help                    Show this help.',
        '',
        'OPTIONS',
        '  none',
        '',
        'EXAMPLES',
        '  ./js.ps1 install',
        '  ./js.ps1 check',
        '  ./js.ps1 clean',
        '',
        'EXIT CODES',
        '  0  success',
        '  1  failure; for audit and outdated, also means something was found',
        '  2  usage error',
        '',
        'MORE',
        '  docs/scripts.md'
    )
    foreach ($line in $lines) {
        Write-JsLine -Text $line
    }
}

function Exit-JsUsage {
    param([Parameter(Mandatory)][string]$Message)
    Exit-AxonUsage -Script './js.ps1' -Message $Message
}

function Confirm-JsNoArgs {
    param(
        [Parameter(Mandatory)][string]$Command,
        [AllowEmptyCollection()][string[]]$CommandArgs = @()
    )
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-JsUsage -Message "unknown option '$arg' for $Command"
        }
        Exit-JsUsage -Message "unexpected argument '$arg'"
    }
}

function Assert-JsWeb {
    $package = Join-Path (Join-Path $AxonRoot 'web') 'package.json'
    if (-not [System.IO.File]::Exists($package)) {
        Write-AxonError -Message 'web/package.json not found; this checkout has no web client'
        exit 1
    }
}

function Find-JsPnpm {
    $command = Get-Command -Name 'pnpm' -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    if ($null -ne $command) {
        return $command.Source
    }
    Write-AxonError -Message 'pnpm not found: install it (winget install pnpm.pnpm, brew install pnpm, npm install -g pnpm)'
    return $null
}

function Invoke-JsPnpm {
    param([AllowEmptyCollection()][string[]]$Arguments = @())
    $pnpm = Find-JsPnpm
    if ($null -eq $pnpm) {
        exit 1
    }
    $previous = Get-Location
    try {
        Set-Location -LiteralPath (Join-Path $AxonRoot 'web')
        & $pnpm @Arguments
        $code = $LASTEXITCODE
    }
    finally {
        Set-Location -LiteralPath $previous
    }
    if ($code -ne 0) {
        exit 1
    }
}

function Invoke-JsCheck {
    foreach ($script in @('typecheck', 'lint', 'format:check', 'test', 'build')) {
        Invoke-JsPnpm -Arguments @('run', $script)
    }
}

function Invoke-JsClean {
    $web = Join-Path $AxonRoot 'web'
    foreach ($name in @('node_modules', 'dist', 'coverage', 'test-results', 'playwright-report')) {
        $path = Join-Path $web $name
        if ([System.IO.Directory]::Exists($path) -or [System.IO.File]::Exists($path)) {
            Remove-Item -LiteralPath $path -Recurse -Force
            Write-JsLine -Text "removed web/$name"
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
    Show-JsHelp
    exit 0
}
$commandArgs = @()
if ($restList.Count -gt 1) {
    $commandArgs = @($restList[1..($restList.Count - 1)])
}
if ($command -ceq 'help' -or $command -ceq '-h' -or $command -ceq '--help') {
    Show-JsHelp
    exit 0
}
switch -CaseSensitive ($command) {
    'install' {
        Confirm-JsNoArgs -Command 'install' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsPnpm -Arguments @('install')
    }
    'update' {
        Confirm-JsNoArgs -Command 'update' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsPnpm -Arguments @('update')
    }
    'self-update' {
        Confirm-JsNoArgs -Command 'self-update' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsPnpm -Arguments @('self-update')
    }
    'build' {
        Confirm-JsNoArgs -Command 'build' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsPnpm -Arguments @('run', 'build')
    }
    'check' {
        Confirm-JsNoArgs -Command 'check' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsCheck
    }
    'clean' {
        Confirm-JsNoArgs -Command 'clean' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsClean
    }
    'list' {
        Confirm-JsNoArgs -Command 'list' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsPnpm -Arguments @('list')
    }
    'audit' {
        Confirm-JsNoArgs -Command 'audit' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsPnpm -Arguments @('audit', '--audit-level', 'high')
    }
    'outdated' {
        Confirm-JsNoArgs -Command 'outdated' -CommandArgs $commandArgs
        Assert-JsWeb
        Invoke-JsPnpm -Arguments @('outdated')
    }
    default {
        Exit-JsUsage -Message "unknown command '$command'"
    }
}
# Without this, a call in an open session keeps the exit code of an earlier command.
exit 0
