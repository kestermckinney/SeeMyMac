# Builds the Windows installer on a GitHub-hosted Windows runner (windows-2022).
# The image has Visual Studio and Chocolatey but not everything tools\build-installers.ps1 needs,
# so this installs the rest first, then runs that same script. Output:
#   target\installers\SeeMyMac-<version>-setup.exe
# With -Store it builds the Microsoft Store package instead:
#   target\installers\SeeMyMac-<version>.msixbundle

param([switch]$Store)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent

function Invoke-Checked([string]$what, [scriptblock]$block) {
    & $block
    if ($LASTEXITCODE -ne 0) { throw "$what failed (exit $LASTEXITCODE)." }
}

# The tag must name the version being built.
$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "([0-9.]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") { throw "Tag $env:GITHUB_REF_NAME does not match Cargo.toml version $version." }

# Inno Setup, NASM (aws-lc-sys on x86) and LLVM/Clang.
$tools = @('nasm', 'llvm')
if (-not $Store) { $tools += 'innosetup' }
Invoke-Checked 'Chocolatey' { choco install -y --no-progress @tools }

# The C++ tools for the ARM64, x64 and x86 targets.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'Visual Studio with the C++ tools was not found on this runner.' }
$arm64 = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.ARM64 -property installationPath
if (-not $arm64) {
    Write-Host "Adding the ARM64 C++ tools to $vs"
    $installer = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\setup.exe'
    $p = Start-Process -FilePath $installer -Wait -PassThru -ArgumentList @('modify', '--installPath', "`"$vs`"", '--add', 'Microsoft.VisualStudio.Component.VC.Tools.ARM64', '--quiet', '--norestart', '--nocache')
    if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3010) { throw "Visual Studio installer failed (exit $($p.ExitCode))." }
}

# Rust, where build-installers.ps1 expects it.
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path $cargo)) {
    $init = Join-Path $env:TEMP 'rustup-init.exe'
    Invoke-WebRequest -UseBasicParsing -Uri 'https://win.rustup.rs/x86_64' -OutFile $init
    Invoke-Checked 'rustup-init' { & $init -y --profile minimal --default-toolchain stable }
}
$env:Path = "$(Join-Path $env:USERPROFILE '.cargo\bin');$env:Path"
# gpui needs a recent stable Rust (1.100 or newer); the runner's own may be older.
Invoke-Checked 'rustup update' { & rustup update stable --no-self-update }
Invoke-Checked 'rustup default' { & rustup default stable }

& (Join-Path $root 'tools\build-installers.ps1') -Store:$Store
$file = if ($Store) { "SeeMyMac-$version.msixbundle" } else { "SeeMyMac-$version-setup.exe" }
$exe = Join-Path $root "target\installers\$file"
if (-not (Test-Path $exe)) { throw "Missing $exe." }
Get-Item $exe | Format-List Name, Length
