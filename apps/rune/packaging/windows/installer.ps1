# Build the Mdow installer for Windows x64.
#
# The exe carries its own renderer, fonts and C runtime, and finds Direct3D 12 at run time, so
# there is nothing else to bundle.
#
# Needs: cargo with the MSVC build tools, and Inno Setup 6.
# Output: <repo>\dist\windows\Mdow-<version>-Windows-x64-Setup.exe
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$app = (Resolve-Path "$PSScriptRoot\..\..").Path
$root = (Resolve-Path "$app\..\..").Path
# The release version lives in the root package.json, as it does for the Mac and Linux builds.
$version = (Get-Content "$root\package.json" -Raw | ConvertFrom-Json).version
$target = 'x86_64-pc-windows-msvc'

Write-Host "Building Mdow $version"
# Without this the exe needs the Visual C++ Redistributable, which many PCs don't have.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
Push-Location $app
try { cargo build --release --locked --target $target } finally { Pop-Location }

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$app\target" }
$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $iscc) { $iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
& $iscc /Qp "/DAppVersion=$version" "/DExe=$targetDir\$target\release\mdow.exe" `
  "/DOutputDir=$root\dist\windows" "$PSScriptRoot\mdow.iss"
Get-Item "$root\dist\windows\Mdow-$version-Windows-x64-Setup.exe"
