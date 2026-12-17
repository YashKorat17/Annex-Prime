# Builds AnnexOne Desktop's Windows installer (.msi) and puts it where the Downloads page (/downloads) offers it.
#   .\scripts\Build-PrinterMsi.ps1                 build from PRINTER_APP_DIR, copy into DOWNLOAD_DIR (both in .env)
#   .\scripts\Build-PrinterMsi.ps1 -To <folder>    copy it there instead, such as the production clone's downloads folder
#   .\scripts\Build-PrinterMsi.ps1 -NoBuild        copy the .msi the last build made, without building again
#   .\scripts\Build-PrinterMsi.ps1 -Prune          also delete installers more than two versions old from that folder
# The printer app is a Tauri project: building needs Node, Rust (rustup, MSVC) and the WiX toolset, which Tauri fetches
# on its first .msi build. The API lists every .msi in the folder with its version, size and SHA-256; nothing restarts.
[CmdletBinding()]
param([string]$AppDir, [string]$To, [switch]$NoBuild, [switch]$Prune)
$ErrorActionPreference = 'Stop'

$project = Split-Path $PSScriptRoot -Parent
# The settings this script reads from .env: PRINTER_APP_DIR and DOWNLOAD_DIR.
$settings = @{}
$envFile = Join-Path $project '.env'
if (Test-Path $envFile) {
    foreach ($line in Get-Content $envFile) {
        if ($line -match '^\s*(PRINTER_APP_DIR|DOWNLOAD_DIR)\s*=\s*(.*?)\s*$') { $settings[$Matches[1]] = $Matches[2].Trim('"', "'") }
    }
}
if (-not $AppDir) { $AppDir = if ($settings.PRINTER_APP_DIR) { $settings.PRINTER_APP_DIR } else { 'F:\Project\AnnexPrime Printing' } }
if (-not $AppDir -or -not (Test-Path (Join-Path $AppDir 'src-tauri\tauri.conf.json'))) {
    throw "AnnexOne Desktop was not found at '$AppDir'. Set PRINTER_APP_DIR in .env, or pass -AppDir <folder>."
}
# DOWNLOAD_DIR is relative to the backend folder, as the API reads it.
if (-not $To) {
    $To = if ($settings.DOWNLOAD_DIR) { $settings.DOWNLOAD_DIR } else { '../downloads' }
    if (-not [IO.Path]::IsPathRooted($To)) { $To = Join-Path (Join-Path $project 'backend') $To }
}
$To = [IO.Path]::GetFullPath($To)

$conf = Get-Content (Join-Path $AppDir 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
$version = $conf.version
Write-Host "AnnexOne Desktop $version from $AppDir" -ForegroundColor Cyan

if (-not $NoBuild) {
    foreach ($tool in 'npm', 'cargo') {
        if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is not installed; it is needed to build the printer app." }
    }
    Push-Location $AppDir
    try {
        if (-not (Test-Path 'node_modules\@tauri-apps\cli')) {
            Write-Host 'Installing the printer app''s packages...'
            npm install
            if ($LASTEXITCODE -ne 0) { throw 'npm install failed.' }
        }
        Write-Host 'Building the .msi (the first build compiles every Rust crate and takes a while)...'
        npm run msi
        if ($LASTEXITCODE -ne 0) { throw 'The build failed; its output above says why.' }
    }
    finally { Pop-Location }
}

# Tauri names it "<productName>_<version>_x64_<language>.msi"; the newest of this version is the one just built.
$bundle = Join-Path $AppDir 'src-tauri\target\release\bundle\msi'
$msi = Get-ChildItem $bundle -Filter "*_${version}_*.msi" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $msi) { throw "No .msi for version $version in $bundle. Build it first (run without -NoBuild)." }

# A plain name for the address bar and the Downloads page: AnnexOne-Desktop-1.6.0-x64.msi.
$name = "AnnexOne-Desktop-$version-x64.msi"
New-Item -ItemType Directory -Force $To | Out-Null
$target = Join-Path $To $name
Copy-Item $msi.FullName $target -Force
$hash = (Get-FileHash $target -Algorithm SHA256).Hash.ToLower()
Write-Host "Copied to $target" -ForegroundColor Green
Write-Host ("  {0:N1} MB, SHA-256 {1}" -f ((Get-Item $target).Length / 1MB), $hash)

# Older versions stay listed under "Earlier versions"; -Prune deletes those more than two versions back.
if ($Prune) {
    # Also the ones from when the app was AnnexOne Printing (up to 1.5).
    $older = Get-ChildItem $To -Filter 'AnnexOne-*-x64.msi' | Where-Object { $_.Name -ne $name -and $_.BaseName -match '^AnnexOne-(Printing|Desktop)-\d+\.\d+\.\d+-x64$' } |
        Sort-Object { [version]($_.BaseName -replace '^AnnexOne-(?:Printing|Desktop)-(\d+\.\d+\.\d+)-x64$', '$1') } -Descending | Select-Object -Skip 2
    foreach ($file in $older) { Remove-Item $file.FullName; Write-Host "Removed the old $($file.Name)" }
}
Write-Host 'The Downloads page lists it now. For production, copy it into that server''s DOWNLOAD_DIR too (or run with -To).'
