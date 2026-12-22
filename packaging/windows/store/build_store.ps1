# Packs the ARM64, x64 and x86 store builds into one Microsoft Store bundle:
#   target\installers\SeeMyMac-<version>.msixbundle
# tools\build-installers.ps1 -Store builds the binaries and then runs this. The bundle is left
# unsigned, because the Store signs it.
#
# The identity must match Partner Center > SeeMyMac > Product identity. These environment
# variables override the defaults below:
#   MSIX_IDENTITY_NAME, MSIX_PUBLISHER, MSIX_PUBLISHER_DISPLAY_NAME
#
# -Local signs with a throwaway certificate, to install the bundle on this PC for testing.

param(
    [Parameter(Mandatory)][string]$BinaryArm64,
    [Parameter(Mandatory)][string]$BinaryX64,
    [Parameter(Mandatory)][string]$BinaryX86,
    [Parameter(Mandatory)][string]$Version,
    [switch]$Local
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
$out = Join-Path $root 'target\installers'
$work = Join-Path $root 'target\msix'

# The Store refuses a package version that starts with 0 and keeps the fourth number for itself.
if ($Version -notmatch '^[1-9]\d*\.\d+\.\d+$') { throw "The Store needs a version of 1.0.0 or later, not $Version." }
$packageVersion = "$Version.0"

$identity = if ($env:MSIX_IDENTITY_NAME) { $env:MSIX_IDENTITY_NAME } else { 'ProjectNotesPro.SeeMyMac' }
$publisher = if ($env:MSIX_PUBLISHER) { $env:MSIX_PUBLISHER } else { 'CN=33262805-4644-4CFE-9F20-931ECA1E1ACF' }
$publisherName = if ($env:MSIX_PUBLISHER_DISPLAY_NAME) { $env:MSIX_PUBLISHER_DISPLAY_NAME } else { 'Project Notes Pro' }

function Find-SdkTool([string]$name) {
    $hit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\$name" -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
    if (-not $hit) { throw "$name not found. Install the Windows SDK." }
    $hit.FullName
}
$makeappx = Find-SdkTool 'makeappx.exe'

if (Test-Path $work) { Remove-Item $work -Recurse -Force }
$packages = Join-Path $work 'packages'
New-Item -ItemType Directory -Force $packages, $out | Out-Null

# --- Logos, from the 1024 px icon
Add-Type -AssemblyName System.Drawing
$assets = Join-Path $work 'Assets'
New-Item -ItemType Directory -Force $assets | Out-Null
$icon = [System.Drawing.Image]::FromFile((Join-Path $root 'assets\icons\seemac-1024.png'))
foreach ($logo in @(
        @('StoreLogo', 50, 50), @('Square44x44Logo', 44, 44), @('Square71x71Logo', 71, 71),
        @('Square150x150Logo', 150, 150), @('Wide310x150Logo', 310, 150), @('Square310x310Logo', 310, 310))) {
    $name, $w, $h = $logo
    $bitmap = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'
    $g.Clear([System.Drawing.Color]::Transparent)
    $side = [Math]::Min($w, $h)
    $g.DrawImage($icon, [int](($w - $side) / 2), [int](($h - $side) / 2), $side, $side)
    $g.Dispose()
    $bitmap.Save((Join-Path $assets "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
}
$icon.Dispose()

# --- One package per architecture, then the bundle
$template = Get-Content (Join-Path $PSScriptRoot 'AppxManifest.xml.in') -Raw
foreach ($build in @(@('arm64', $BinaryArm64), @('x64', $BinaryX64), @('x86', $BinaryX86))) {
    $arch, $binary = $build
    $layout = Join-Path $work $arch
    New-Item -ItemType Directory -Force $layout | Out-Null
    Copy-Item $binary (Join-Path $layout 'see_my_mac.exe')
    Copy-Item (Join-Path $root 'LICENSE') $layout
    Copy-Item $assets $layout -Recurse
    $manifest = $template.Replace('@IDENTITY_NAME@', [Security.SecurityElement]::Escape($identity)).
        Replace('@PUBLISHER@', [Security.SecurityElement]::Escape($publisher)).
        Replace('@PUBLISHER_DISPLAY_NAME@', [Security.SecurityElement]::Escape($publisherName)).
        Replace('@VERSION@', $packageVersion).Replace('@ARCH@', $arch)
    [IO.File]::WriteAllText((Join-Path $layout 'AppxManifest.xml'), $manifest, (New-Object Text.UTF8Encoding $false))
    & $makeappx pack /o /d $layout /p (Join-Path $packages "SeeMyMac-$arch.msix")
    if ($LASTEXITCODE -ne 0) { throw "makeappx pack failed for $arch." }
}
$suffix = if ($Local) { '-local-test' } else { '' }
$bundle = Join-Path $out "SeeMyMac-$Version$suffix.msixbundle"
& $makeappx bundle /o /bv $packageVersion /d $packages /p $bundle
if ($LASTEXITCODE -ne 0) { throw 'makeappx bundle failed.' }

if ($Local) {
    $cert = New-SelfSignedCertificate -Type Custom -Subject $publisher -KeyUsage DigitalSignature `
        -FriendlyName 'SeeMyMac local test' -CertStoreLocation 'Cert:\CurrentUser\My' `
        -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
    $cer = Join-Path $out 'SeeMyMacLocalTest.cer'
    Export-Certificate -Cert $cert -FilePath $cer | Out-Null
    & (Find-SdkTool 'signtool.exe') sign /fd SHA256 /sha1 $cert.Thumbprint $bundle
    if ($LASTEXITCODE -ne 0) { throw 'signtool failed.' }
    Write-Host "Trust the certificate once, as administrator:"
    Write-Host "  Import-Certificate -FilePath '$cer' -CertStoreLocation Cert:\LocalMachine\TrustedPeople"
    Write-Host "Then: Add-AppxPackage '$bundle'"
}
Write-Host "Built $bundle ($identity $packageVersion)"
