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
    $currentDir = (Get-Location).Path

    # 1. Download and extract WDK redistributable for WinUSB coinstaller files (WdfCoInstaller / WinUSBCoInstaller)
    $wdkMsi = Join-Path $currentDir "wdk-redist.msi"
    $wdkOut = Join-Path $currentDir "wdk"
    if (-not (Test-Path (Join-Path $wdkOut "redist"))) {
        Write-Host "Downloading WDK redistributable..."
        if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
            & curl.exe -L "https://go.microsoft.com/fwlink/p/?LinkID=253170" -o $wdkMsi
        } else {
            Invoke-WebRequest -Uri "https://go.microsoft.com/fwlink/p/?LinkID=253170" -OutFile $wdkMsi
        }

        Write-Host "Extracting WDK redistributable via msiexec..."
        $msiProc = Start-Process -FilePath "msiexec.exe" -ArgumentList "/a", "`"$wdkMsi`"", "/qn", "TARGETDIR=`"$wdkOut`"" -Wait -NoNewWindow -PassThru
        if ($msiProc.ExitCode -ne 0) {
            throw "msiexec extraction failed with exit code $($msiProc.ExitCode)"
        }
    }

    # 2. Locate extracted coinstallers and organize into standard redist hierarchy
    $wdfFiles = Get-ChildItem -Path $wdkOut -Filter "WdfCoInstaller01011.dll" -Recurse
    if (-not $wdfFiles) {
        throw "WdfCoInstaller01011.dll was not found after extracting wdk-redist.msi"
    }
    $wdf64 = $wdfFiles | Where-Object { $_.FullName -like "*x64*" -or $_.FullName -like "*amd64*" -or $_.Length -gt 1700000 } | Select-Object -First 1
    $wdf86 = $wdfFiles | Where-Object { $_.FullName -ne $wdf64.FullName } | Select-Object -First 1

    $winusbFiles = Get-ChildItem -Path $wdkOut -Filter "winusbcoinstaller2.dll" -Recurse
    $winusb64 = $winusbFiles | Where-Object { $_.FullName -like "*x64*" -or $_.FullName -like "*amd64*" -or $_.Length -gt 900000 } | Select-Object -First 1
    $winusb86 = $winusbFiles | Where-Object { $_.FullName -ne $winusb64.FullName } | Select-Object -First 1

    $redistDir = Get-ChildItem -Path $wdkOut -Directory -Filter "redist" -Recurse | Select-Object -First 1
    if (-not $redistDir) {
        $redistDir = New-Item -ItemType Directory -Force -Path (Join-Path $wdkOut "redist")
    }
    $wdkPath = $redistDir.Parent.FullName.Replace('\', '/')
    Write-Host "Configuring WDK coinstallers in $wdkPath/redist..."

    function Copy-SafeItem($source, $destination) {
        if ($source -and (Test-Path $source)) {
            $destDir = Split-Path -Parent $destination
            if (-not (Test-Path $destDir)) { New-Item -ItemType Directory -Force -Path $destDir | Out-Null }
            $srcPath = (Get-Item $source).FullName
            if (Test-Path $destination) {
                $dstPath = (Get-Item $destination).FullName
                if ($srcPath -eq $dstPath) { return }
            }
            Copy-Item -Path $source -Destination $destination -Force
        }
    }

    foreach ($sub in @("wdf\x64", "wdf\amd64", "winusb\x64", "winusb\amd64")) {
        $dir = Join-Path $redistDir.FullName $sub
        if ($wdf64) { Copy-SafeItem $wdf64.FullName (Join-Path $dir "WdfCoInstaller01011.dll") }
        if ($winusb64) { Copy-SafeItem $winusb64.FullName (Join-Path $dir "winusbcoinstaller2.dll") }
    }
    foreach ($sub in @("wdf\x86", "winusb\x86")) {
        $dir = Join-Path $redistDir.FullName $sub
        if ($wdf86) { Copy-SafeItem $wdf86.FullName (Join-Path $dir "WdfCoInstaller01011.dll") }
        if ($winusb86) { Copy-SafeItem $winusb86.FullName (Join-Path $dir "winusbcoinstaller2.dll") }
    }

    # 3. Configure msvc\config.h (point WDK_DIR to extracted files; disable unused drivers and ARM64)
    if (Test-Path "msvc\config.h") {
        $cfg = Get-Content "msvc\config.h" -Raw
        $cfg = $cfg -replace '(?m)^\s*#\s*define\s+WDK_DIR\s+.*', "#define WDK_DIR `"$wdkPath`""
        $cfg = $cfg -replace '(?m)^\s*#\s*define\s+LIBUSB0_DIR\s+.*', '//#define LIBUSB0_DIR'
        $cfg = $cfg -replace '(?m)^\s*#\s*define\s+LIBUSBK_DIR\s+.*', '//#define LIBUSBK_DIR'
        $cfg = $cfg -replace '(?m)^\s*#\s*define\s+OPT_ARM\b', '//#define OPT_ARM'
        Set-Content "msvc\config.h" $cfg
    }

    # 4. Remove installer_arm64 dependency from libwdi project files
    @("libwdi\.msvc\libwdi_static.vcxproj", "libwdi\.msvc\libwdi_dll.vcxproj") | ForEach-Object {
        if (Test-Path $_) {
            $content = Get-Content $_ -Raw
            $content = $content -replace '(?s)<ProjectReference Include="installer_arm64\.vcxproj">.*?</ProjectReference>', ''
            Set-Content $_ $content
        }
    }

    # 5. Remove installer_arm64 and zadig from libwdi.sln
    if (Test-Path "libwdi.sln") {
        $sln = Get-Content "libwdi.sln" -Raw
        $sln = $sln -replace '(?s)Project\("\{8BC9CEB8-8B4A-11D0-8D11-00A0C91BC942\}"\)\s*=\s*"installer_arm64".*?EndProject\r?\n', ''
        $sln = $sln -replace '(?s)Project\("\{8BC9CEB8-8B4A-11D0-8D11-00A0C91BC942\}"\)\s*=\s*"zadig".*?EndProject\r?\n', ''
        $sln = $sln -replace '(?m)^\s*\{6AC16F78-F266-4AE0-BD63-550A55F54C15\}.*\r?\n', ''
        $sln = $sln -replace '(?m)^\s*\{F7F7842F-2912-454E-ADF5-0B22987946E2\}.*\r?\n', ''
        Set-Content "libwdi.sln" $sln
    }

    # 6. Retarget toolset to $(DefaultPlatformToolset) so it compiles cleanly on any MSVC version
    Get-ChildItem -Recurse -Filter "*.vcxproj" | ForEach-Object {
        (Get-Content $_.FullName) -replace '<PlatformToolset>v143</PlatformToolset>', '<PlatformToolset>$(DefaultPlatformToolset)</PlatformToolset>' | Set-Content $_.FullName
    }

    # 7. Build solution directly without /t switch (libwdi.sln maps Win32-only embedder/installer_x86 to Win32 and others to x64)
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
