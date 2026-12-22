# Checks the combined installer on this PC (PERFORMANCE_PLAN.md W1):
#   1. A published installer (-OldInstaller) installs and its app writes its settings.
#   2. The new installer (-NewInstaller) installs over it: the installed program becomes the
#      build for this PC's processor (-Expect x64, arm64 or x86), there is still one uninstall
#      entry, and the saved data folder is untouched. The new program then starts with that data.
#   3. After uninstalling, a clean install of the new installer picks the same build.
#
# It installs into, and uninstalls from, the signed-in user's profile, so run it on a throwaway
# machine such as a CI runner. Exits non-zero on the first failed check.

param(
    [Parameter(Mandatory)][string]$OldInstaller,
    [Parameter(Mandatory)][string]$NewInstaller,
    [Parameter(Mandatory)][ValidateSet('x64', 'arm64', 'x86')][string]$Expect,
    [string]$ExpectOld = 'x86'
)

$ErrorActionPreference = 'Stop'
$appDir = Join-Path $env:LOCALAPPDATA 'Programs\SeeMyMac'
$exe = Join-Path $appDir 'see_my_mac.exe'
$dataDir = Join-Path $env:APPDATA 'SeeMyMac'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{D1F1A5A8-5F16-4F62-A8FA-5EBACDC8A140}_is1'
$machines = @{ 0x014c = 'x86'; 0x8664 = 'x64'; 0xAA64 = 'arm64' }

function Get-Machine([string]$path) {
    $bytes = [IO.File]::ReadAllBytes($path)
    $pe = [BitConverter]::ToInt32($bytes, 0x3C)
    $machine = [BitConverter]::ToUInt16($bytes, $pe + 4)
    if ($machines.ContainsKey([int]$machine)) { $machines[[int]$machine] } else { '0x{0:X4}' -f $machine }
}

function Assert-That([bool]$ok, [string]$what) {
    if (-not $ok) { throw "FAILED: $what" }
    Write-Host "ok: $what"
}

function Install([string]$installer) {
    $log = Join-Path ([IO.Path]::GetTempPath()) "seemymac-setup-$([guid]::NewGuid()).log"
    $p = Start-Process -FilePath $installer -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$log`"") -Wait -PassThru
    if ($p.ExitCode -ne 0) { Get-Content $log -Tail 30 | Write-Host; throw "$installer exited with $($p.ExitCode)." }
}

function Start-Briefly([int]$seconds) {
    $p = Start-Process -FilePath $exe -PassThru
    Start-Sleep -Seconds $seconds
    $alive = -not $p.HasExited
    if ($alive) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
    $alive
}

function Get-DataHashes {
    if (-not (Test-Path $dataDir)) { return @{} }
    $h = @{}
    Get-ChildItem $dataDir -Recurse -File | ForEach-Object { $h[$_.FullName.Substring($dataDir.Length)] = (Get-FileHash $_.FullName).Hash }
    $h
}

function Compare-Hashes($a, $b) {
    ($a.Count -eq $b.Count) -and -not ($a.Keys | Where-Object { $b[$_] -ne $a[$_] })
}

Assert-That (-not (Test-Path $exe)) "no copy of SeeMyMac is installed before the check ($exe)"

# 1. The published installer.
Install $OldInstaller
Assert-That (Test-Path $exe) 'the published installer installed see_my_mac.exe'
$old = Get-Machine $exe
Write-Host "published build installed: $old"
Assert-That ($old -eq $ExpectOld) "the published installer installed the $ExpectOld build"
Assert-That (Start-Briefly 8) 'the published build starts and keeps running'
New-Item -ItemType Directory -Force $dataDir | Out-Null
Set-Content -Path (Join-Path $dataDir 'w1-upgrade-sentinel.txt') -Value "written by the $old build" -Encoding utf8
$before = Get-DataHashes
Write-Host "saved data files: $(($before.Keys | Sort-Object) -join ', ')"

# 2. Upgrade in place.
Install $NewInstaller
$new = Get-Machine $exe
Write-Host "after upgrade: $new"
Assert-That ($new -eq $Expect) "the upgrade replaced the $old build with the $Expect build"
Write-Host "install folder: $((Get-ChildItem $appDir).Name -join ', ')"
Assert-That (@(Get-ChildItem $appDir -Filter 'unins*.exe').Count -eq 1) 'one uninstaller in the install folder'
Assert-That (Test-Path $uninstallKey) 'the uninstall entry is still registered'
$version = (Get-ItemProperty $uninstallKey).DisplayVersion
Write-Host "registered version: $version"
Assert-That (Compare-Hashes $before (Get-DataHashes)) 'the upgrade left every saved data file unchanged'
Assert-That (Start-Briefly 8) "the $Expect build starts with the earlier build's saved data and keeps running"
$after = Get-DataHashes
Assert-That ($after['\w1-upgrade-sentinel.txt'] -eq $before['\w1-upgrade-sentinel.txt']) 'the sentinel file survived'
if ($before.ContainsKey('\connections.json')) {
    Assert-That ($after['\connections.json'] -eq $before['\connections.json']) 'saved connections are unchanged after the new build ran'
}
if (Test-Path (Join-Path $dataDir 'settings.json')) {
    $null = Get-Content (Join-Path $dataDir 'settings.json') -Raw | ConvertFrom-Json
    Write-Host 'ok: settings.json still parses after the new build ran'
}

# 3. Uninstall, then a clean install.
$uninstaller = (Get-ChildItem $appDir -Filter 'unins*.exe' | Select-Object -First 1).FullName
$p = Start-Process -FilePath $uninstaller -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') -Wait -PassThru
Assert-That ($p.ExitCode -eq 0) 'the uninstaller succeeded'
for ($i = 0; $i -lt 50 -and (Test-Path $exe); $i++) { Start-Sleep -Milliseconds 200 }
Assert-That (-not (Test-Path $exe)) 'uninstalling removed see_my_mac.exe'
Assert-That (-not (Test-Path $uninstallKey)) 'uninstalling removed the uninstall entry'
# The uninstaller hands over to a temporary copy of itself (_iu*.tmp), which removes the folder last.
for ($i = 0; $i -lt 120 -and (Get-Process -Name '_iu*' -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
for ($i = 0; $i -lt 120 -and (Test-Path $appDir); $i++) { Start-Sleep -Milliseconds 250 }
if (Test-Path $appDir) { Write-Host "left behind: $((Get-ChildItem $appDir).Name -join ', ')" }
Assert-That (-not (Test-Path $appDir)) 'uninstalling removed the install folder'
Install $NewInstaller
Assert-That ((Get-Machine $exe) -eq $Expect) "a clean install picked the $Expect build"
Assert-That (Start-Briefly 8) "the clean $Expect install starts and keeps running"
Write-Host 'All installer checks passed.'
