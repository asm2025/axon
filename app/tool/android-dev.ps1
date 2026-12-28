# Prepare a Google APIs emulator for the development flavor: hosts entry, writable system and the
# dev CA in the user trust store.
[CmdletBinding(PositionalBinding = $false)]
param(
  [Parameter(ValueFromRemainingArguments = $true)]
  [string[]]$Rest,
  [string]$Serial = ''
)
$ErrorActionPreference = 'Stop'

function Show-Usage {
  @'
usage: app/tool/android-dev.ps1 [-Serial <emulator-serial>]

Prepares a Google APIs Android emulator (API 29 to 35) started with -writable-system for the
development flavor: adds 10.0.2.2 axongw.local to /system/etc/hosts, installs the dev CA in the
user trust store and verifies both. Refuses non-emulator serials.

Supported: Google APIs images (without Google Play) of API 29 to 35, started with
`emulator -avd <name> -writable-system`. Tested on Google APIs API 35.
'@
}

function Fail([string]$Message) {
  [Console]::Error.WriteLine("error: $Message")
  exit 1
}

foreach ($arg in @($Rest | Where-Object { $_ })) {
  if ($arg -in @('-h', '--help', 'help')) {
    Show-Usage
    exit 0
  }
  Fail "unknown argument '$arg' (try help)"
}

$repoRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$ca = Join-Path $repoRoot 'docker/shared/nginx/certs/axon-dev-ca.crt'
if (-not (Test-Path -LiteralPath $ca -PathType Leaf)) {
  Fail "missing $ca; run ./cert.sh gen"
}
if (-not (Get-Command adb -ErrorAction SilentlyContinue)) {
  Fail 'adb is not on PATH'
}

if ([string]::IsNullOrEmpty($Serial)) {
  $devices = @()
  foreach ($line in (& adb devices 2>$null | Select-Object -Skip 1)) {
    $parts = ([string]$line).Trim() -split '\s+'
    if ($parts.Count -ge 2 -and $parts[0] -like 'emulator-*' -and $parts[1] -eq 'device') {
      $devices += $parts[0]
    }
  }
  if ($devices.Count -eq 0) {
    Fail 'no running emulator; start one with emulator -avd <name> -writable-system'
  }
  if ($devices.Count -gt 1) {
    Fail 'more than one emulator is running; pass -Serial <serial>'
  }
  $Serial = $devices[0]
}

if (-not $Serial.StartsWith('emulator-')) {
  Fail "refusing serial '$Serial': only emulator-* serials are allowed (never a phone)"
}

function Invoke-Adb {
  param([string[]]$AdbArgs)
  $output = @(& adb -s $Serial @AdbArgs 2>&1 | ForEach-Object { "$_" })
  return [pscustomobject]@{
    Code = $LASTEXITCODE
    Output = ($output -join "`n")
  }
}

$root = Invoke-Adb @('root')
if ($root.Output -match 'cannot run as root') {
  Fail 'adb root refused; use a Google APIs image without Google Play'
}

function Wait-Boot {
  & adb -s $Serial wait-for-device 2>$null | Out-Null
  for ($attempt = 0; $attempt -lt 180; $attempt++) {
    $boot = (Invoke-Adb @('shell', 'getprop sys.boot_completed')).Output.Trim()
    if ($boot -eq '1') { return }
    Start-Sleep -Seconds 1
  }
  Fail 'emulator did not finish booting'
}

$remount = Invoke-Adb @('remount')
if ($remount.Output -match '(?i)reboot') {
  & adb -s $Serial reboot 2>$null | Out-Null
  Wait-Boot
  & adb -s $Serial root 2>$null | Out-Null
  $remount = Invoke-Adb @('remount')
}

$avdName = ((Invoke-Adb @('emu', 'avd', 'name')).Output -split "`n" | Select-Object -First 1).Trim()
if ([string]::IsNullOrEmpty($avdName)) { $avdName = '<name>' }
$probe = Invoke-Adb @('shell', 'touch /system/etc/.axon-write-probe 2>/dev/null && rm /system/etc/.axon-write-probe')
if ($probe.Code -ne 0) {
  Fail "system is read-only; start the emulator with: emulator -avd $avdName -writable-system"
}

$hosts = Invoke-Adb @('shell', "grep -q 'axongw.local' /system/etc/hosts")
if ($hosts.Code -ne 0) {
  $append = Invoke-Adb @('shell', "echo '10.0.2.2 axongw.local' >> /system/etc/hosts")
  if ($append.Code -ne 0) { Fail 'could not add axongw.local to /system/etc/hosts' }
}

$hash = ((& openssl x509 -subject_hash_old -noout -in $ca 2>$null | Out-String).Trim())
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrEmpty($hash)) { Fail 'cannot compute the dev CA hash' }
& adb -s $Serial push $ca '/data/local/tmp/axon-dev-ca.crt' 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) { Fail 'could not push the dev CA to the emulator' }
$target = "/data/misc/user/0/cacerts-added/$hash.0"
$install = "mkdir -p /data/misc/user/0/cacerts-added && cp /data/local/tmp/axon-dev-ca.crt $target && chown system:system $target && chmod 644 $target && (restorecon $target 2>/dev/null || true)"
$installed = Invoke-Adb @('shell', $install)
if ($installed.Code -ne 0 -or (Invoke-Adb @('shell', "test -f $target")).Code -ne 0) {
  Fail 'could not install the dev CA in the user trust store'
}
Invoke-Adb @('shell', 'rm -f /data/local/tmp/axon-dev-ca.crt') | Out-Null

$ping = ''
for ($attempt = 0; $attempt -lt 60; $attempt++) {
  $ping = (Invoke-Adb @('shell', 'ping -c 1 -W 2 axongw.local 2>/dev/null | head -1')).Output
  if ($ping -match '10\.0\.2\.2') { break }
  Start-Sleep -Seconds 1
}
if ($ping -notmatch '10\.0\.2\.2') {
  Fail 'axongw.local did not resolve to 10.0.2.2 on the emulator'
}

Write-Output "prepared $Serial`: 10.0.2.2 axongw.local, dev CA installed as $hash.0 in the user trust store"
Write-Output ("hosts line: " + (Invoke-Adb @('shell', "grep 'axongw.local' /system/etc/hosts")).Output.Trim())
Write-Output "CA file: $target"
