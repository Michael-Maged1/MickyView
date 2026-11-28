<#
.SYNOPSIS
    Builds a clean versioned MickyViewSetup-v<version>.exe into /installer and removes any old versions.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$OutDir = Join-Path $Root "installer"

# Read workspace version from Cargo.toml
$CargoToml = Get-Content -Raw (Join-Path $Root "Cargo.toml")
if ($CargoToml -match 'version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Could not parse version from Cargo.toml"
}

Write-Host "[MickyView] Building release v$Version..." -ForegroundColor Cyan

Push-Location $Root

# 1. Build core, DLL, test harness
cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# 2. Build MickyView Manager (includes built-in dark RTL Uninstaller mode)
cargo build --release --manifest-path (Join-Path $Root "app\manager\src-tauri\Cargo.toml")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# 3. Sync icons & font for Installer UI and build MickyViewSetup
$InstDir = Join-Path $Root "crates\installer"
New-Item -ItemType Directory -Force -Path (Join-Path $InstDir "icons") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $InstDir "ui\fonts") | Out-Null
Copy-Item -Force (Join-Path $Root "assets\icons\32x32.png") (Join-Path $InstDir "icons\32x32.png")
Copy-Item -Force (Join-Path $Root "assets\icons\128x128.png") (Join-Path $InstDir "icons\128x128.png")
Copy-Item -Force (Join-Path $Root "assets\mickyview.ico") (Join-Path $InstDir "icons\icon.ico")
Copy-Item -Force (Join-Path $Root "assets\fonts\Cairo-Variable.ttf") (Join-Path $InstDir "ui\fonts\Cairo-Variable.ttf")

cargo build --release --manifest-path (Join-Path $InstDir "Cargo.toml")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# 4. Clean contents of /installer so ONLY the latest versioned installer exe exists
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Get-ChildItem -Path $OutDir -Force -ErrorAction SilentlyContinue | ForEach-Object {
    Remove-Item -Recurse -Force $_.FullName -ErrorAction SilentlyContinue
}

$InstallerName = "MickyViewSetup-v$Version.exe"
Copy-Item -Force (Join-Path $InstDir "target\release\MickyViewSetup.exe") (Join-Path $OutDir $InstallerName)
Pop-Location

Write-Host "[MickyView] Release v$Version ready: $OutDir\$InstallerName" -ForegroundColor Green
Get-ChildItem $OutDir | Select-Object FullName, Length | Format-Table -AutoSize
