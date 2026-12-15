# PowerShell script to clone and build libwdi (wdi-simple.exe) locally for Windows
param(
    [string]$Configuration = "Release",
    [string]$Platform = "x64"
)

$ErrorActionPreference = "Stop"
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir
$buildDir = Join-Path $repoRoot "libwdi-build"
$driversDir = Join-Path $repoRoot "drivers"

Write-Host "Building libwdi (wdi-simple.exe)..." -ForegroundColor Cyan

if (-not (Test-Path $buildDir)) {
    Write-Host "Cloning libwdi from GitHub..."
    git clone --depth 1 https://github.com/pbatard/libwdi.git $buildDir
} else {
    Write-Host "Using existing libwdi checkout in $buildDir"
}

Push-Location $buildDir
try {
    Write-Host "Compiling libwdi.sln via msbuild ($Configuration | $Platform)..."
    msbuild libwdi.sln /p:Configuration=$Configuration /p:Platform=$Platform

    $wdiExe = Get-ChildItem -Filter "wdi-simple.exe" -Recurse | Select-Object -First 1
    if ($wdiExe) {
        $dest = Join-Path $driversDir "wdi-simple.exe"
        Copy-Item $wdiExe.FullName $dest -Force
        Write-Host "Successfully built and copied wdi-simple.exe to $dest" -ForegroundColor Green
    } else {
        throw "wdi-simple.exe was not found after build."
    }
} finally {
    Pop-Location
}
