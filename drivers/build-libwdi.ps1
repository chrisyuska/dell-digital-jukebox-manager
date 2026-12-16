# Builds libwdi's wdi-simple.exe (x64) with only the libusb-win32 driver embedded, and copies it to
# drivers\wdi-simple.exe. The app and the installer use it to give the player that driver, which the
# bundled libnjb tools need. Run from a Visual Studio developer prompt (msbuild on PATH).
param(
    # libwdi commit to build: pinned so a release can't silently pick up new upstream code
    [string]$LibwdiCommit = "30df0c0e051b0132c4b9ebed8c054bc8eb3aaaec",
    [string]$Configuration = "Release",
    [string]$Platform = "x64"
)

$ErrorActionPreference = "Stop"
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir
$workDir = Join-Path $repoRoot "libwdi-build"
$srcDir = Join-Path $workDir "libwdi"

. (Join-Path $scriptDir "common.ps1")

New-Item -ItemType Directory -Force -Path $workDir | Out-Null

# 1. libwdi source at the pinned commit
if (Test-Path $srcDir) { Remove-Item -Recurse -Force $srcDir }
New-Item -ItemType Directory -Force -Path $srcDir | Out-Null
Invoke-Native git -C $srcDir init --quiet
Invoke-Native git -C $srcDir fetch --quiet --depth 1 https://github.com/pbatard/libwdi.git $LibwdiCommit
Invoke-Native git -C $srcDir checkout --quiet FETCH_HEAD

# 2. libusb-win32 1.2.7.3: the driver files wdi-simple embeds
$libusbDir = Expand-VerifiedZip `
    -Url "https://downloads.sourceforge.net/project/libusb-win32/libusb-win32-releases/1.2.7.3/libusb-win32-bin-1.2.7.3.zip" `
    -Sha256 $LibusbWin32Sha256 `
    -Destination $workDir `
    -FolderName "libusb-win32-bin-1.2.7.3"

Push-Location $srcDir
try {
    # 3. Embed only libusb-win32: no WinUSB (needs the WDK redistributable) or libusbK, no ARM64
    $libusbPath = $libusbDir.Replace('\', '/')
    $cfg = Get-Content "msvc\config.h" -Raw
    $cfg = $cfg -replace '(?m)^\s*#\s*define\s+WDK_DIR\s+.*', '// WinUSB not embedded'
    $cfg = $cfg -replace '(?m)^\s*#\s*define\s+LIBUSB0_DIR\s+.*', "#define LIBUSB0_DIR `"$libusbPath`""
    $cfg = $cfg -replace '(?m)^\s*#\s*define\s+LIBUSBK_DIR\s+.*', '// libusbK not embedded'
    $cfg = $cfg -replace '(?m)^\s*#\s*define\s+OPT_ARM\b.*', '// no ARM64'
    if ($cfg -notmatch [regex]::Escape("#define LIBUSB0_DIR `"$libusbPath`"")) {
        throw "Couldn't configure msvc\config.h: libwdi's layout has changed"
    }
    Set-Content "msvc\config.h" $cfg

    # 4. Drop the ARM64 installer and Zadig from the build
    @("libwdi\.msvc\libwdi_static.vcxproj", "libwdi\.msvc\libwdi_dll.vcxproj") | ForEach-Object {
        if (Test-Path $_) {
            $content = Get-Content $_ -Raw
            $content = $content -replace '(?s)<ProjectReference Include="installer_arm64\.vcxproj">.*?</ProjectReference>', ''
            Set-Content $_ $content
        }
    }
    $sln = Get-Content "libwdi.sln" -Raw
    $sln = $sln -replace '(?s)Project\("\{8BC9CEB8-8B4A-11D0-8D11-00A0C91BC942\}"\)\s*=\s*"installer_arm64".*?EndProject\r?\n', ''
    $sln = $sln -replace '(?s)Project\("\{8BC9CEB8-8B4A-11D0-8D11-00A0C91BC942\}"\)\s*=\s*"zadig".*?EndProject\r?\n', ''
    $sln = $sln -replace '(?m)^\s*\{6AC16F78-F266-4AE0-BD63-550A55F54C15\}.*\r?\n', ''
    $sln = $sln -replace '(?m)^\s*\{F7F7842F-2912-454E-ADF5-0B22987946E2\}.*\r?\n', ''
    Set-Content "libwdi.sln" $sln

    # 5. Build with whichever MSVC toolset is installed
    Get-ChildItem -Recurse -Filter "*.vcxproj" | ForEach-Object {
        (Get-Content $_.FullName) -replace '<PlatformToolset>v143</PlatformToolset>', '<PlatformToolset>$(DefaultPlatformToolset)</PlatformToolset>' | Set-Content $_.FullName
    }
    Write-Host "Building libwdi ($Configuration | $Platform)..."
    Invoke-Native msbuild libwdi.sln /nologo "/p:Configuration=$Configuration" "/p:Platform=$Platform" /v:minimal

    $wdiExe = Get-ChildItem -Filter "wdi-simple.exe" -Recurse | Select-Object -First 1
    if (-not $wdiExe) { throw "wdi-simple.exe wasn't built" }
    $dest = Join-Path $scriptDir "wdi-simple.exe"
    Copy-Item $wdiExe.FullName $dest -Force
    Write-Host "Built $dest" -ForegroundColor Green
} finally {
    Pop-Location
}
