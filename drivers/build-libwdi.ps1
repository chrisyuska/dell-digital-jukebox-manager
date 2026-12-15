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

    # 2. Remove installer_arm64 dependency from libwdi project files
    @("libwdi\.msvc\libwdi_static.vcxproj", "libwdi\.msvc\libwdi_dll.vcxproj") | ForEach-Object {
        if (Test-Path $_) {
            $content = Get-Content $_ -Raw
            $content = $content -replace '(?s)<ProjectReference Include="installer_arm64\.vcxproj">.*?</ProjectReference>', ''
            Set-Content $_ $content
        }
    }

    # 3. Remove installer_arm64 and zadig from libwdi.sln
    if (Test-Path "libwdi.sln") {
        $sln = Get-Content "libwdi.sln" -Raw
        $sln = $sln -replace '(?s)Project\("\{8BC9CEB8-8B4A-11D0-8D11-00A0C91BC942\}"\)\s*=\s*"installer_arm64".*?EndProject\r?\n', ''
        $sln = $sln -replace '(?s)Project\("\{8BC9CEB8-8B4A-11D0-8D11-00A0C91BC942\}"\)\s*=\s*"zadig".*?EndProject\r?\n', ''
        $sln = $sln -replace '(?m)^\s*\{6AC16F78-F266-4AE0-BD63-550A55F54C15\}.*\r?\n', ''
        $sln = $sln -replace '(?m)^\s*\{F7F7842F-2912-454E-ADF5-0B22987946E2\}.*\r?\n', ''
        Set-Content "libwdi.sln" $sln
    }

    # 4. Retarget toolset to $(DefaultPlatformToolset) so it compiles cleanly on any MSVC version
    Get-ChildItem -Recurse -Filter "*.vcxproj" | ForEach-Object {
        (Get-Content $_.FullName) -replace '<PlatformToolset>v143</PlatformToolset>', '<PlatformToolset>$(DefaultPlatformToolset)</PlatformToolset>' | Set-Content $_.FullName
    }

    # 5. Build solution directly without /t switch (libwdi.sln maps Win32-only embedder/installer_x86 to Win32 and others to x64)
    Write-Host "Compiling libwdi.sln ($Configuration | $Platform)..."
    msbuild libwdi.sln /p:Configuration=$Configuration /p:Platform=$Platform /v:minimal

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
