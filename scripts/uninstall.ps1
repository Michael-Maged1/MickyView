<#
.SYNOPSIS
    Unregisters MickyView (Thumbnails, Preview Pane, InfoTip), restores backed-up handlers, and optionally removes files.
.PARAMETER MachineWide
    Unregister from HKLM\Software\Classes instead of HKCU\Software\Classes (requires Administrator).
.PARAMETER RemoveFiles
    Also delete %LOCALAPPDATA%\MickyView (MickyView.dll and pdfium.dll).
#>
[CmdletBinding()]
param(
    [switch]$MachineWide,
    [switch]$RemoveFiles
)

$ErrorActionPreference = 'Stop'

# Shared constants (must match crates/core/src/constants.rs)
$AppName      = "MickyView"
$ThumbClsid   = "{D9FB20E3-7632-4FAF-A3E8-E945CAD9E929}"
$PreviewClsid = "{4A8C7E21-5B93-4D62-9F14-8C3A1E7B2D50}"
$InfoTipClsid = "{7E1B4C92-3A68-4E15-B2D9-6F4A8C1E3B74}"
$ThumbIid     = "{e357fccd-a995-4576-b01f-234630154e96}"
$PreviewIid   = "{8895b1c6-b41f-4c1c-a562-0d564250836f}"
$InfoTipIid   = "{00021500-0000-0000-C000-000000000046}"
$Extensions   = @(".psd", ".psb", ".pdf", ".ai")
$InstallDir   = Join-Path $env:LOCALAPPDATA $AppName
$BackupDir    = Join-Path $env:APPDATA $AppName
$BackupFile   = Join-Path $BackupDir "backup.json"

if ($MachineWide) {
    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator
    )
    if (-not $isAdmin) {
        Write-Host "[MickyView] Machine-wide uninstall requires Administrator privileges. Requesting elevation..." -ForegroundColor Yellow
        $argList = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -MachineWide"
        if ($RemoveFiles) { $argList += " -RemoveFiles" }
        Start-Process powershell.exe -Verb RunAs -ArgumentList $argList -Wait
        exit $LASTEXITCODE
    }
    $RegBase = "HKLM:\Software"
    $RegRoot = "HKLM:\Software\Classes"
    Write-Host "[MickyView] Mode: Machine-wide (HKLM)" -ForegroundColor Cyan
} else {
    $RegBase = "HKCU:\Software"
    $RegRoot = "HKCU:\Software\Classes"
    Write-Host "[MickyView] Mode: Per-user (HKCU)" -ForegroundColor Cyan
}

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
        Write-Host "[MickyView] Warning: could not parse backup.json." -ForegroundColor Yellow
    }
}

function Restore-ShellExSlot($Ext, $Iid, $Clsid, $SectionName) {
    $ExtKey = Join-Path $RegRoot "$Ext\ShellEx\$Iid"
    if (Test-Path $ExtKey) {
        $Current = (Get-ItemProperty -Path $ExtKey -ErrorAction SilentlyContinue).'(Default)'
        if ($Current -eq $Clsid) {
            if ($BackupData[$SectionName].ContainsKey($Ext) -and -not [string]::IsNullOrEmpty($BackupData[$SectionName][$Ext])) {
                $Prev = $BackupData[$SectionName][$Ext]
                Set-ItemProperty -Path $ExtKey -Name "(Default)" -Value $Prev
                Write-Host "[MickyView] Restored $Ext ($SectionName) -> $Prev" -ForegroundColor Green
            } else {
                Remove-Item -Path $ExtKey -Recurse -Force -ErrorAction SilentlyContinue
                Write-Host "[MickyView] Removed $Ext ($SectionName)" -ForegroundColor Green
            }
        }
    }
}

foreach ($ext in $Extensions) {
    Restore-ShellExSlot $ext $ThumbIid   $ThumbClsid   "handlers"
    Restore-ShellExSlot $ext $PreviewIid $PreviewClsid "preview_handlers"
    Restore-ShellExSlot $ext $InfoTipIid $InfoTipClsid "infotip_handlers"
}

$PrevListKey = Join-Path $RegBase "Microsoft\Windows\CurrentVersion\PreviewHandlers"
if (Test-Path $PrevListKey) {
    Remove-ItemProperty -Path $PrevListKey -Name $PreviewClsid -ErrorAction SilentlyContinue
}

foreach ($clsid in @($ThumbClsid, $PreviewClsid, $InfoTipClsid)) {
    $ClsidKey = Join-Path $RegRoot "CLSID\$clsid"
    if (Test-Path $ClsidKey) {
        Remove-Item -Path $ClsidKey -Recurse -Force
    }
}
Write-Host "[MickyView] Removed CLSID registrations" -ForegroundColor Green

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class MickyShellNotifyUninstall {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
"@ -ErrorAction SilentlyContinue
[MickyShellNotifyUninstall]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)

if ($RemoveFiles) {
    if (Test-Path $InstallDir) {
        try {
            Remove-Item -Path $InstallDir -Recurse -Force
            Write-Host "[MickyView] Deleted $InstallDir" -ForegroundColor Green
        } catch {
            Write-Host "[MickyView] Could not delete $InstallDir (Explorer may still hold a handle). Run clear-thumbnail-cache.ps1 or sign out and delete it." -ForegroundColor Yellow
        }
    }
}

Write-Host "[MickyView] Uninstall complete!" -ForegroundColor Green
