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
    # 1. Disable ARM64 support in config.h
    if (Test-Path "msvc\config.h") {
        (Get-Content msvc\config.h) -replace '#define OPT_ARM', '//#define OPT_ARM' | Set-Content msvc\config.h
    }

    # 2. Remove installer_arm64 dependency from libwdi_static.vcxproj
    if (Test-Path "libwdi\.msvc\libwdi_static.vcxproj") {
        $content = Get-Content "libwdi\.msvc\libwdi_static.vcxproj" -Raw
        $content = $content -replace '(?s)<ProjectReference Include="installer_arm64\.vcxproj">.*?</ProjectReference>', ''
        Set-Content "libwdi\.msvc\libwdi_static.vcxproj" $content
    }

    # 3. Retarget toolset to $(DefaultPlatformToolset) so it compiles cleanly on any MSVC version
    Get-ChildItem -Recurse -Filter "*.vcxproj" | ForEach-Object {
        (Get-Content $_.FullName) -replace '<PlatformToolset>v143</PlatformToolset>', '<PlatformToolset>$(DefaultPlatformToolset)</PlatformToolset>' | Set-Content $_.FullName
    }

    Write-Host "Compiling wdi-simple.vcxproj via msbuild ($Configuration | $Platform)..."
    msbuild examples\.msvc\wdi-simple.vcxproj /p:Configuration=$Configuration /p:Platform=$Platform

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
