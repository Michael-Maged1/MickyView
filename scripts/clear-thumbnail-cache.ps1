<#
.SYNOPSIS
    Clears the Windows Explorer thumbnail cache by stopping explorer.exe, deleting thumbcache_*.db, and restarting explorer.exe.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Continue'
$CacheDir = Join-Path $env:LOCALAPPDATA "Microsoft\Windows\Explorer"

Write-Host "[MickyView] Stopping File Explorer..." -ForegroundColor Cyan
Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 1200

if (Test-Path $CacheDir) {
    $files = Get-ChildItem -Path $CacheDir -Filter "thumbcache_*.db" -Force -ErrorAction SilentlyContinue
    $deleted = 0
    foreach ($f in $files) {
        try {
            Remove-Item -Path $f.FullName -Force -ErrorAction Stop
            $deleted++
        } catch {
            Write-Host "[MickyView] Skipped locked file: $($f.Name)" -ForegroundColor Yellow
        }
    }
    Write-Host "[MickyView] Deleted $deleted thumbnail cache file(s)." -ForegroundColor Green
} else {
    Write-Host "[MickyView] Explorer cache directory not found: $CacheDir" -ForegroundColor Yellow
}

Write-Host "[MickyView] Restarting File Explorer..." -ForegroundColor Cyan
Start-Process explorer.exe
Write-Host "[MickyView] Thumbnail cache cleared!" -ForegroundColor Green
