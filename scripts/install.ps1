<#
.SYNOPSIS
    Installs and registers MickyView Shell handlers (Thumbnails, Preview Pane, InfoTip) for .psd, .psb, .pdf, and .ai.
.PARAMETER MachineWide
    Register under HKLM\Software\Classes instead of per-user HKCU\Software\Classes (requires Administrator).
.PARAMETER SkipCacheClear
    Skip clearing the Windows Explorer thumbnail cache after installation.
#>
[CmdletBinding()]
param(
    [switch]$MachineWide,
    [switch]$SkipCacheClear
)

$ErrorActionPreference = 'Stop'

# Shared constants (must match crates/core/src/constants.rs)
$AppName        = "MickyView"
$ThumbClsid     = "{D9FB20E3-7632-4FAF-A3E8-E945CAD9E929}"
$PreviewClsid   = "{4A8C7E21-5B93-4D62-9F14-8C3A1E7B2D50}"
$InfoTipClsid   = "{7E1B4C92-3A68-4E15-B2D9-6F4A8C1E3B74}"
$ThumbIid       = "{e357fccd-a995-4576-b01f-234630154e96}"
$PreviewIid     = "{8895b1c6-b41f-4c1c-a562-0d564250836f}"
$InfoTipIid     = "{00021500-0000-0000-C000-000000000046}"
$PrevHostAppId  = "{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}"
$Extensions     = @(".psd", ".psb", ".pdf", ".ai")
$InstallDir     = Join-Path $env:LOCALAPPDATA $AppName
$BackupDir      = Join-Path $env:APPDATA $AppName
$BackupFile     = Join-Path $BackupDir "backup.json"

if ($MachineWide) {
    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator
    )
    if (-not $isAdmin) {
        Write-Host "[MickyView] Machine-wide install requires Administrator privileges. Requesting elevation..." -ForegroundColor Yellow
        $argList = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -MachineWide"
        if ($SkipCacheClear) { $argList += " -SkipCacheClear" }
        Start-Process powershell.exe -Verb RunAs -ArgumentList $argList -Wait
        exit $LASTEXITCODE
    }
    $RegBase = "HKLM:\Software"
    $RegRoot = "HKLM:\Software\Classes"
    Write-Host "[MickyView] Mode: Machine-wide (HKLM)" -ForegroundColor Cyan
} else {
    $RegBase = "HKCU:\Software"
    $RegRoot = "HKCU:\Software\Classes"
    Write-Host "[MickyView] Mode: Per-user (HKCU, no admin needed)" -ForegroundColor Cyan
}

# Locate source DLLs
$ScriptDir = Split-Path -Parent $PSCommandPath
$CandidateDirs = @(
    $ScriptDir,
    (Split-Path -Parent $ScriptDir),
    (Join-Path (Split-Path -Parent $ScriptDir) "installer"),
    (Join-Path (Split-Path -Parent $ScriptDir) "target\release")
)

$SourceDll = $null
foreach ($dir in $CandidateDirs) {
    $p = Join-Path $dir "MickyView.dll"
    if (Test-Path $p) { $SourceDll = $p; break }
}
if (-not $SourceDll) {
    throw "Could not find MickyView.dll in $ScriptDir or parent/dist/target\release directories."
}

$SourcePdfium = $null
foreach ($dir in ($CandidateDirs + @(Join-Path (Split-Path -Parent $ScriptDir) "assets"))) {
    $p = Join-Path $dir "pdfium.dll"
    if (Test-Path $p) { $SourcePdfium = $p; break }
}
if (-not $SourcePdfium) {
    throw "Could not find pdfium.dll next to MickyView.dll or in assets/."
}

# 1. Copy files to %LOCALAPPDATA%\MickyView
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$DestDll    = Join-Path $InstallDir "MickyView.dll"
$DestPdfium = Join-Path $InstallDir "pdfium.dll"

Copy-Item -Force -Path $SourceDll    -Destination $DestDll
Copy-Item -Force -Path $SourcePdfium -Destination $DestPdfium
Write-Host "[MickyView] Copied MickyView.dll and pdfium.dll to $InstallDir" -ForegroundColor Green

# 2. Load existing backup.json if present
$BackupData = @{
    handlers         = @{}
    preview_handlers = @{}
    infotip_handlers = @{}
}
if (Test-Path $BackupFile) {
    try {
        $parsed = Get-Content -Raw -Path $BackupFile | ConvertFrom-Json
        foreach ($section in @("handlers", "preview_handlers", "infotip_handlers")) {
            if ($parsed.$section) {
                $parsed.$section.PSObject.Properties | ForEach-Object {
                    $BackupData[$section][$_.Name] = $_.Value
                }
            }
        }
    } catch {
        Write-Host "[MickyView] Warning: could not read existing backup.json, starting fresh." -ForegroundColor Yellow
    }
}

# 3. Register CLSIDs (Thumbnail + Preview Pane + InfoTip) with process isolation
function Register-ComClass($Clsid, $Desc, $ExtraProps) {
    $ClsidKey  = Join-Path $RegRoot "CLSID\$Clsid"
    $InprocKey = Join-Path $ClsidKey "InprocServer32"
    New-Item -Path $ClsidKey  -Force | Out-Null
    New-Item -Path $InprocKey -Force | Out-Null
    Set-ItemProperty -Path $ClsidKey  -Name "(Default)"      -Value $Desc
    Set-ItemProperty -Path $InprocKey -Name "(Default)"      -Value $DestDll
    Set-ItemProperty -Path $InprocKey -Name "ThreadingModel" -Value "Apartment"
    if ($ExtraProps) {
        foreach ($k in $ExtraProps.Keys) {
            $v = $ExtraProps[$k]
            if ($v -is [int]) {
                New-ItemProperty -Path $ClsidKey -Name $k -Value $v -PropertyType DWord -Force | Out-Null
            } else {
                Set-ItemProperty -Path $ClsidKey -Name $k -Value $v
            }
        }
    }
}

Register-ComClass $ThumbClsid $AppName @{ "DisableProcessIsolation" = 0 }
Register-ComClass $PreviewClsid "MickyView Preview Handler" @{
    "DisplayName"                  = "MickyView Preview"
    "AppID"                        = $PrevHostAppId
    "DisableLowILProcessIsolation" = 0
}
Register-ComClass $InfoTipClsid "MickyView InfoTip Handler" $null

$PrevListKey = Join-Path $RegBase "Microsoft\Windows\CurrentVersion\PreviewHandlers"
New-Item -Path $PrevListKey -Force | Out-Null
Set-ItemProperty -Path $PrevListKey -Name $PreviewClsid -Value "MickyView Preview Handler"
Write-Host "[MickyView] Registered Thumbnail, Preview Pane, and InfoTip CLSIDs" -ForegroundColor Green

# 4. Back up existing handlers and register extensions
function Set-ShellExSlot($Ext, $Iid, $Clsid, $SectionName) {
    $ExtKey = Join-Path $RegRoot "$Ext\ShellEx\$Iid"
    $Existing = $null
    if (Test-Path $ExtKey) {
        $Existing = (Get-ItemProperty -Path $ExtKey -ErrorAction SilentlyContinue).'(Default)'
    }
    if ($Existing -ne $Clsid -and -not $BackupData[$SectionName].ContainsKey($Ext)) {
        $BackupData[$SectionName][$Ext] = $Existing
    }
    New-Item -Path $ExtKey -Force | Out-Null
    Set-ItemProperty -Path $ExtKey -Name "(Default)" -Value $Clsid
}

foreach ($ext in $Extensions) {
    Set-ShellExSlot $ext $ThumbIid   $ThumbClsid   "handlers"
    Set-ShellExSlot $ext $PreviewIid $PreviewClsid "preview_handlers"
    Set-ShellExSlot $ext $InfoTipIid $InfoTipClsid "infotip_handlers"
    Write-Host "[MickyView] Registered handlers for $ext" -ForegroundColor Green
}

New-Item -ItemType Directory -Force -Path $BackupDir | Out-Null
$BackupData | ConvertTo-Json -Depth 5 | Set-Content -Path $BackupFile -Encoding UTF8
Write-Host "[MickyView] Saved previous handler backup to $BackupFile" -ForegroundColor DarkGray

# 5. Notify Windows Shell
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class MickyShellNotify {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
"@ -ErrorAction SilentlyContinue
[MickyShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)

# 6. Clear thumbnail cache unless skipped
if (-not $SkipCacheClear) {
    $ClearScript = Join-Path $ScriptDir "clear-thumbnail-cache.ps1"
    if (Test-Path $ClearScript) {
        & $ClearScript
    }
}

Write-Host "[MickyView] Installation complete!" -ForegroundColor Green
