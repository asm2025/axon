#Requires -Version 7.0
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Rest,
    [switch]$Force
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts/lib/common.ps1')

$script:CertWorkDir = ''
$script:CertOpenSsl = ''
$script:CertCommandExit = 0
$script:CertOk = $true

function Write-CertLine {
    param([AllowEmptyString()][string]$Text = '')
    [Console]::Out.Write("$Text`n")
}

function Show-CertHelp {
    $lines = @(
        'cert: generate and trust the development TLS certificate for axon.local.',
        '',
        'USAGE',
        '  ./cert.ps1 <command> [options]',
        '',
        'COMMANDS',
        '  setup [-Force]          Generate the dev CA and server certificate, then trust the CA.',
        '  gen [-Force]            Generate the dev CA and axon.local server certificate; renew it when it expires within 30 days.',
        '  trust                   Install the dev CA into the OS root store, replacing an older one.',
        '  help                    Show this help.',
        '',
        'OPTIONS',
        '  -Force                  gen, setup: replace the CA and server certificate; the new CA must be trusted again.',
        '',
        'EXAMPLES',
        '  ./cert.ps1 setup',
        '  ./cert.ps1 gen',
        '  ./cert.ps1 gen -Force',
        '  ./cert.ps1 trust',
        '',
        'EXIT CODES',
        '  0  success',
        '  1  missing CA, missing tool or command failure',
        '  2  usage error',
        '',
        'MORE',
        '  docs/scripts.md'
    )
    foreach ($line in $lines) {
        Write-CertLine -Text $line
    }
}

function Exit-CertUsage {
    param([Parameter(Mandatory)][string]$Message)
    Exit-AxonUsage -Script './cert.ps1' -Message $Message
}

function ConvertTo-CertSlashPath {
    param([Parameter(Mandatory)][string]$Path)
    return ($Path -replace '\\', '/')
}

function Get-CertDirectory {
    return (ConvertTo-CertSlashPath (Get-AxonCertDir))
}

function Initialize-CertWorkDir {
    if ([string]::IsNullOrEmpty($script:CertWorkDir)) {
        $tmp = ConvertTo-CertSlashPath $AxonTmpDir
        $script:CertWorkDir = "$tmp/cert-work"
        if (Test-Path -LiteralPath $script:CertWorkDir) {
            Remove-Item -LiteralPath $script:CertWorkDir -Recurse -Force
        }
        if ($IsWindows) {
            [System.IO.Directory]::CreateDirectory($script:CertWorkDir) | Out-Null
        }
        else {
            [System.IO.Directory]::CreateDirectory($tmp) | Out-Null
            & mkdir '-m' '700' $script:CertWorkDir
            if ($LASTEXITCODE -ne 0) {
                Write-AxonError -Message "could not create scratch directory $script:CertWorkDir"
                $script:CertOk = $false
                return $false
            }
        }
    }
    return $true
}

function Remove-CertWorkDir {
    if (-not [string]::IsNullOrEmpty($script:CertWorkDir)) {
        if (Test-Path -LiteralPath $script:CertWorkDir) {
            Remove-Item -LiteralPath $script:CertWorkDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

function Find-CertExecutable {
    param([Parameter(Mandatory)][string]$Name)
    $command = Get-Command -Name $Name -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    if ($null -eq $command) {
        return $Name
    }
    return $command.Source
}

function Test-CertCommandExists {
    param([Parameter(Mandatory)][string]$Name)
    $command = Get-Command -Name $Name -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandType -eq 'Application' -or $_.CommandType -eq 'ExternalScript' } |
        Select-Object -First 1
    return ($null -ne $command)
}

function Initialize-CertOpenSsl {
    $found = Find-AxonOpenSsl
    if ($null -eq $found) {
        return $false
    }
    $script:CertOpenSsl = $found
    return $true
}

function Invoke-CertOpenSsl {
    param([Parameter(Mandatory)][string[]]$Arguments)
    $null = (& $script:CertOpenSsl @Arguments)
    $script:CertCommandExit = $LASTEXITCODE
}

function Invoke-CertCommand {
    param([Parameter(Mandatory)][string[]]$CommandLine)
    $exe = Find-CertExecutable -Name $CommandLine[0]
    $rest = @()
    if ($CommandLine.Count -gt 1) {
        $rest = @($CommandLine[1..($CommandLine.Count - 1)])
    }
    & $exe @rest
    $script:CertCommandExit = $LASTEXITCODE
}

function Write-CertCaConfig {
    param([Parameter(Mandatory)][string]$Path)
    $lines = @(
        '[req]',
        'prompt = no',
        'distinguished_name = dn',
        'x509_extensions = v3_ca',
        '',
        '[dn]',
        'CN = Axon Development CA',
        'O = Axon',
        '',
        '[v3_ca]',
        'basicConstraints = critical, CA:TRUE',
        'keyUsage = critical, keyCertSign, cRLSign',
        'subjectKeyIdentifier = hash',
        'authorityKeyIdentifier = keyid:always,issuer'
    )
    [System.IO.File]::WriteAllText($Path, (($lines -join "`n") + "`n"))
}

function Write-CertServerConfig {
    param([Parameter(Mandatory)][string]$Path)
    $lines = @(
        '[req]',
        'prompt = no',
        'distinguished_name = dn',
        'req_extensions = v3_req',
        '',
        '[dn]',
        'CN = axon.local',
        'O = Axon',
        '',
        '[v3_req]',
        'basicConstraints = critical, CA:FALSE',
        'keyUsage = critical, digitalSignature, keyEncipherment',
        'extendedKeyUsage = serverAuth',
        'subjectAltName = DNS:axon.local, DNS:*.axon.local, IP:127.0.0.1, IP:::1',
        'subjectKeyIdentifier = hash'
    )
    [System.IO.File]::WriteAllText($Path, (($lines -join "`n") + "`n"))
}

function Publish-CertFile {
    param(
        [Parameter(Mandatory)][string]$Source,
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][string]$Mode
    )
    if (-not $script:CertOk) {
        return
    }
    if ($IsWindows) {
        [System.IO.File]::Copy($Source, $Destination, $true)
    }
    else {
        & install '-m' $Mode $Source $Destination
        if ($LASTEXITCODE -ne 0) {
            Write-AxonError -Message "could not install certificate file to $Destination"
            $script:CertOk = $false
        }
    }
}

function New-CertCaFiles {
    if (-not (Initialize-CertWorkDir)) {
        return
    }
    $work = $script:CertWorkDir
    $cnf = "$work/ca.cnf"
    Write-CertCaConfig -Path $cnf
    Invoke-CertOpenSsl -Arguments @(
        'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-sha256', '-days', '3650',
        '-config', $cnf,
        '-keyout', "$work/axon-dev-ca.key",
        '-out', "$work/axon-dev-ca.crt"
    )
    if ($script:CertCommandExit -ne 0) {
        Write-AxonError -Message 'OpenSSL could not create the development CA'
        $script:CertOk = $false
    }
}

function New-CertServerFiles {
    param(
        [Parameter(Mandatory)][string]$CaCrt,
        [Parameter(Mandatory)][string]$CaKey
    )
    if (-not (Initialize-CertWorkDir)) {
        return
    }
    $work = $script:CertWorkDir
    $cnf = "$work/server.cnf"
    Write-CertServerConfig -Path $cnf
    Invoke-CertOpenSsl -Arguments @(
        'req', '-new', '-newkey', 'rsa:2048', '-nodes',
        '-config', $cnf,
        '-keyout', "$work/axon.local.key",
        '-out', "$work/axon.local.csr"
    )
    if ($script:CertCommandExit -ne 0) {
        Write-AxonError -Message 'OpenSSL could not create the server certificate request'
        $script:CertOk = $false
        return
    }
    Invoke-CertOpenSsl -Arguments @(
        'x509', '-req',
        '-in', "$work/axon.local.csr",
        '-CA', $CaCrt,
        '-CAkey', $CaKey,
        '-CAcreateserial',
        '-CAserial', "$work/ca.srl",
        '-out', "$work/axon.local.crt",
        '-days', '800', '-sha256',
        '-extfile', $cnf,
        '-extensions', 'v3_req'
    )
    if ($script:CertCommandExit -ne 0) {
        Write-AxonError -Message 'OpenSSL could not sign the server certificate'
        $script:CertOk = $false
        return
    }
    '' | & $script:CertOpenSsl 'pkcs12' '-export' `
        '-inkey' "$work/axon.local.key" `
        '-in' "$work/axon.local.crt" `
        '-certfile' $CaCrt `
        '-out' "$work/axon.local.pfx" `
        '-passout' 'stdin' | Out-Null
    if ($LASTEXITCODE -ne 0) {
        Write-AxonError -Message 'OpenSSL could not create the PKCS#12 bundle'
        $script:CertOk = $false
    }
}

function Publish-CertCa {
    param([Parameter(Mandatory)][string]$CertDir)
    $work = $script:CertWorkDir
    [System.IO.Directory]::CreateDirectory($CertDir) | Out-Null
    Publish-CertFile -Source "$work/axon-dev-ca.key" -Destination "$CertDir/axon-dev-ca.key" -Mode '600'
    Publish-CertFile -Source "$work/axon-dev-ca.crt" -Destination "$CertDir/axon-dev-ca.crt" -Mode '644'
}

function Publish-CertServer {
    param([Parameter(Mandatory)][string]$CertDir)
    $work = $script:CertWorkDir
    [System.IO.Directory]::CreateDirectory($CertDir) | Out-Null
    Publish-CertFile -Source "$work/axon.local.key" -Destination "$CertDir/axon.local.key" -Mode '600'
    Publish-CertFile -Source "$work/axon.local.pfx" -Destination "$CertDir/axon.local.pfx" -Mode '600'
    Publish-CertFile -Source "$work/axon.local.crt" -Destination "$CertDir/axon.local.crt" -Mode '644'
}

function Invoke-CertGenFresh {
    param([Parameter(Mandatory)][string]$CertDir)
    if (-not (Initialize-CertOpenSsl)) {
        $script:CertOk = $false
        return
    }
    New-CertCaFiles
    if (-not $script:CertOk) {
        return
    }
    $work = $script:CertWorkDir
    New-CertServerFiles -CaCrt "$work/axon-dev-ca.crt" -CaKey "$work/axon-dev-ca.key"
    if (-not $script:CertOk) {
        return
    }
    Publish-CertCa -CertDir $CertDir
    Publish-CertServer -CertDir $CertDir
}

function Invoke-CertGen {
    param([bool]$UseForce)
    $certDir = Get-CertDirectory
    $caCrt = "$certDir/axon-dev-ca.crt"
    $caKey = "$certDir/axon-dev-ca.key"
    if ($UseForce) {
        Invoke-CertGenFresh -CertDir $certDir
        return
    }
    $haveCaCrt = [System.IO.File]::Exists($caCrt)
    $haveCaKey = [System.IO.File]::Exists($caKey)
    if ($haveCaCrt -ne $haveCaKey) {
        Write-AxonError -Message "incomplete CA in $certDir; pass -Force to regenerate"
        $script:CertOk = $false
        return
    }
    if ($haveCaCrt -and $haveCaKey) {
        $haveServer = [System.IO.File]::Exists("$certDir/axon.local.crt") -and
            [System.IO.File]::Exists("$certDir/axon.local.key") -and
            [System.IO.File]::Exists("$certDir/axon.local.pfx")
        if ($haveServer) {
            if (-not (Initialize-CertOpenSsl)) {
                $script:CertOk = $false
                return
            }
            $null = (& $script:CertOpenSsl 'x509' '-checkend' '2592000' '-noout' '-in' "$certDir/axon.local.crt" 2>$null)
            if ($LASTEXITCODE -eq 0) {
                [Console]::Out.WriteLine("certificates already exist in $certDir; pass -Force to regenerate")
                return
            }
            [Console]::Out.WriteLine('server certificate expires within 30 days; re-signing it with the existing CA')
            New-CertServerFiles -CaCrt $caCrt -CaKey $caKey
            if ($script:CertOk) {
                Publish-CertServer -CertDir $certDir
                if ($script:CertOk) {
                    [Console]::Out.WriteLine('restart the running stack to pick up the new certificate: ./compose.ps1 restart')
                }
            }
            return
        }
        if (-not (Initialize-CertOpenSsl)) {
            $script:CertOk = $false
            return
        }
        New-CertServerFiles -CaCrt $caCrt -CaKey $caKey
        if ($script:CertOk) {
            Publish-CertServer -CertDir $certDir
        }
        return
    }
    Invoke-CertGenFresh -CertDir $certDir
}

function Get-CertPrivilege {
    if (Test-Path -LiteralPath 'Env:AXON_SUDO') {
        return ([string]$env:AXON_SUDO)
    }
    if (-not (Test-CertCommandExists -Name 'id')) {
        return 'sudo'
    }
    $idExe = Find-CertExecutable -Name 'id'
    $idOut = @() | & $idExe '-u' 2>$null
    $uid = (@($idOut) -join "`n").Trim()
    if ($uid -ceq '0') {
        return ''
    }
    return 'sudo'
}

function Get-CertPrefixArray {
    $value = Get-CertPrivilege
    if ([string]::IsNullOrEmpty($value)) {
        return @()
    }
    return @($value -split '\s+' | Where-Object { -not [string]::IsNullOrEmpty($_) })
}

function Invoke-CertPrivileged {
    param(
        [AllowEmptyCollection()][string[]]$Prefix = @(),
        [Parameter(Mandatory)][string[]]$Arguments
    )
    $line = @()
    if ($Prefix.Count -gt 0) {
        $line += $Prefix
    }
    $line += $Arguments
    Invoke-CertCommand -CommandLine $line
}

function Invoke-CertPrivilegedQuiet {
    param(
        [AllowEmptyCollection()][string[]]$Prefix = @(),
        [Parameter(Mandatory)][string[]]$Arguments
    )
    $line = @()
    if ($Prefix.Count -gt 0) {
        $line += $Prefix
    }
    $line += $Arguments
    $exe = Find-CertExecutable -Name $line[0]
    $rest = @()
    if ($line.Count -gt 1) {
        $rest = @($line[1..($line.Count - 1)])
    }
    $null = (& $exe @rest 2>$null)
}

function Invoke-CertTrustWindows {
    param([Parameter(Mandatory)][string]$CaPath)
    $caNative = if ($IsWindows) { $CaPath -replace '/', '\' } else { $CaPath }
    $certutilExe = Find-CertExecutable -Name 'certutil'
    $null = (& $certutilExe '-delstore' 'Root' 'Axon Development CA' 2>$null)
    Invoke-CertCommand -CommandLine @('certutil', '-addstore', 'Root', $caNative)
    if ($script:CertCommandExit -ne 0) {
        Write-AxonError -Message 'certutil could not add the CA to the Root store; run this from an elevated (Administrator) terminal'
        $script:CertOk = $false
    }
}

function Invoke-CertTrustLinux {
    param([Parameter(Mandatory)][string]$CaPath)
    $homeDir = [Environment]::GetEnvironmentVariable('HOME')
    if ([string]::IsNullOrEmpty($homeDir)) {
        $homeDir = $HOME
    }
    $homeDir = ConvertTo-CertSlashPath $homeDir
    $prefix = @(Get-CertPrefixArray)
    $nssDir = "$homeDir/.pki/nssdb"
    $dbArg = "sql:$nssDir"
    if (Test-CertCommandExists -Name 'update-ca-certificates') {
        Invoke-CertPrivileged -Prefix $prefix -Arguments @('install', '-m', '0644', $CaPath, '/usr/local/share/ca-certificates/axon-dev-ca.crt')
        if ($script:CertCommandExit -ne 0) {
            Write-AxonError -Message 'could not install the CA certificate into /usr/local/share/ca-certificates'
            $script:CertOk = $false
            return
        }
        Invoke-CertPrivileged -Prefix $prefix -Arguments @('update-ca-certificates')
        if ($script:CertCommandExit -ne 0) {
            Write-AxonError -Message 'update-ca-certificates failed'
            $script:CertOk = $false
            return
        }
    }
    elseif (Test-CertCommandExists -Name 'trust') {
        Invoke-CertPrivileged -Prefix $prefix -Arguments @('trust', 'anchor', '--store', $CaPath)
        if ($script:CertCommandExit -ne 0) {
            Write-AxonError -Message 'trust anchor --store failed'
            $script:CertOk = $false
            return
        }
    }
    else {
        Write-AxonError -Message 'neither update-ca-certificates nor trust was found'
        $script:CertOk = $false
        return
    }
    if (Test-CertCommandExists -Name 'certutil') {
        [System.IO.Directory]::CreateDirectory($nssDir) | Out-Null
        if (-not [System.IO.File]::Exists("$nssDir/cert9.db")) {
            Invoke-CertCommand -CommandLine @('certutil', '-d', $dbArg, '-N', '--empty-password')
            if ($script:CertCommandExit -ne 0) {
                Write-AxonError -Message "certutil could not create the NSS database in $nssDir"
                $script:CertOk = $false
                return
            }
        }
        $certutilExe = Find-CertExecutable -Name 'certutil'
        $null = (& $certutilExe '-d' $dbArg '-D' '-n' 'Axon Development CA' 2>$null)
        Invoke-CertCommand -CommandLine @('certutil', '-d', $dbArg, '-A', '-t', 'C,,', '-n', 'Axon Development CA', '-i', $CaPath)
        if ($script:CertCommandExit -ne 0) {
            Write-AxonError -Message "certutil could not add the CA to the NSS database in $nssDir"
            $script:CertOk = $false
        }
    }
    else {
        [Console]::Out.WriteLine('NSS certutil not found; Chrome on Linux reads its own NSS database.')
        [Console]::Out.WriteLine('Install libnss3-tools (Debian/Ubuntu) or nss-tools (Fedora), then run:')
        [Console]::Out.WriteLine(('  certutil -d "sql:{0}" -A -t "C,," -n "Axon Development CA" -i "{1}"' -f $nssDir, $CaPath))
        [Console]::Out.WriteLine('Firefox profiles with their own NSS store are covered in docs/scripts.md.')
    }
}

function Invoke-CertTrustMacos {
    param([Parameter(Mandatory)][string]$CaPath)
    $prefix = @(Get-CertPrefixArray)
    Invoke-CertPrivilegedQuiet -Prefix $prefix -Arguments @('security', 'delete-certificate', '-c', 'Axon Development CA', '/Library/Keychains/System.keychain')
    Invoke-CertPrivileged -Prefix $prefix -Arguments @('security', 'add-trusted-cert', '-d', '-r', 'trustRoot', '-k', '/Library/Keychains/System.keychain', $CaPath)
    if ($script:CertCommandExit -ne 0) {
        Write-AxonError -Message 'security add-trusted-cert failed'
        $script:CertOk = $false
    }
}

function Show-CertHosts {
    [Console]::Out.WriteLine('Add these entries to your hosts file (cert does not modify it):')
    [Console]::Out.WriteLine('  127.0.0.1 axon.local')
    [Console]::Out.WriteLine('  ::1 axon.local')
}

function Invoke-CertTrust {
    $certDir = Get-CertDirectory
    $ca = "$certDir/axon-dev-ca.crt"
    if (-not [System.IO.File]::Exists($ca)) {
        Write-AxonError -Message "CA certificate not found: $ca; run './cert.ps1 gen' first"
        $script:CertOk = $false
        return
    }
    $os = ''
    if (-not [string]::IsNullOrEmpty($env:AXON_OS)) {
        $os = $env:AXON_OS
    }
    elseif ($IsWindows) {
        $os = 'windows'
    }
    elseif ($IsMacOS) {
        $os = 'macos'
    }
    else {
        $os = 'linux'
    }
    if ($os -ceq 'windows') {
        Invoke-CertTrustWindows -CaPath $ca
    }
    elseif ($os -ceq 'linux') {
        Invoke-CertTrustLinux -CaPath $ca
    }
    elseif ($os -ceq 'macos') {
        Invoke-CertTrustMacos -CaPath $ca
    }
    else {
        Write-AxonError -Message "unsupported platform '$os'"
        $script:CertOk = $false
        return
    }
    if ($script:CertOk) {
        Show-CertHosts
    }
}

function Resolve-CertForceFlag {
    param(
        [Parameter(Mandatory)][string]$Command,
        [AllowEmptyCollection()][string[]]$CommandArgs = @(),
        [bool]$Initial = $false
    )
    $useForce = $Initial
    foreach ($arg in $CommandArgs) {
        if ($arg -ceq '-Force') {
            $useForce = $true
        }
        elseif ($arg.StartsWith('-')) {
            Exit-CertUsage -Message "unknown option '$arg' for $Command"
        }
        else {
            Exit-CertUsage -Message "unexpected argument '$arg'"
        }
    }
    return $useForce
}

function Assert-CertTrustArgs {
    param([AllowEmptyCollection()][string[]]$CommandArgs = @())
    if ($Force) {
        Exit-CertUsage -Message "unknown option '-Force' for trust"
    }
    foreach ($arg in $CommandArgs) {
        if ($arg.StartsWith('-')) {
            Exit-CertUsage -Message "unknown option '$arg' for trust"
        }
        else {
            Exit-CertUsage -Message "unexpected argument '$arg'"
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
        Exit-CertUsage -Message "unknown command '-Force'"
    }
    Show-CertHelp
    exit 0
}
$commandArgs = @()
if ($restList.Count -gt 1) {
    $commandArgs = @($restList[1..($restList.Count - 1)])
}
if ($command -ceq 'help' -or $command -ceq '-h' -or $command -ceq '--help') {
    Show-CertHelp
    exit 0
}
$script:CertOk = $true
$exitCode = 0
try {
    switch -CaseSensitive ($command) {
        'gen' {
            $forceFlag = Resolve-CertForceFlag -Command 'gen' -CommandArgs $commandArgs -Initial ([bool]$Force)
            Invoke-CertGen -UseForce $forceFlag
            if (-not $script:CertOk) {
                $exitCode = 1
            }
        }
        'setup' {
            $forceFlag = Resolve-CertForceFlag -Command 'setup' -CommandArgs $commandArgs -Initial ([bool]$Force)
            Invoke-CertGen -UseForce $forceFlag
            if ($script:CertOk) {
                Invoke-CertTrust
            }
            if (-not $script:CertOk) {
                $exitCode = 1
            }
        }
        'trust' {
            Assert-CertTrustArgs -CommandArgs $commandArgs
            Invoke-CertTrust
            if (-not $script:CertOk) {
                $exitCode = 1
            }
        }
        default {
            Exit-CertUsage -Message "unknown command '$command'"
        }
    }
}
finally {
    Remove-CertWorkDir
}
exit $exitCode
