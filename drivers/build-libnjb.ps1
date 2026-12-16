# PowerShell script to download, compile and bundle libnjb (njb-*.exe) on Windows x64
param(
    [string]$Configuration = "Release",
    [string]$Platform = "x64"
)

$ErrorActionPreference = "Stop"
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir
$buildDir = Join-Path $repoRoot "libnjb-build"
$outputDir = Join-Path $repoRoot "src-tauri\binaries"
if (-not (Test-Path $outputDir)) {
    New-Item -ItemType Directory -Path $outputDir -Force | Out-Null
}

Write-Host "=======================================================" -ForegroundColor Cyan
Write-Host "   Compiling libnjb CLI Utilities for Windows (x64)    " -ForegroundColor Cyan
Write-Host "=======================================================" -ForegroundColor Cyan

# 1. Download libusb-win32 binary package (contains x64 libusb.lib, libusb0.dll, and lusb0_usb.h)
$libusbZip = Join-Path $repoRoot "libusb-win32-bin.zip"
$libusbDir = Join-Path $repoRoot "libusb-win32-bin"
if (-not (Test-Path (Join-Path $libusbDir "include\lusb0_usb.h"))) {
    Write-Host "Downloading libusb-win32 binary package..." -ForegroundColor Yellow
    $libusbUrl = "https://downloads.sourceforge.net/project/libusb-win32/libusb-win32-releases/1.2.7.3/libusb-win32-bin-1.2.7.3.zip"
    & curl.exe -sL $libusbUrl -o $libusbZip
    Expand-Archive -Path $libusbZip -DestinationPath $repoRoot -Force
    $extracted = Get-ChildItem -Path $repoRoot -Directory -Filter "libusb-win32-bin-*" | Select-Object -First 1
    if ($extracted) {
        Rename-Item -Path $extracted.FullName -NewName "libusb-win32-bin"
    }
}

# 2. Download and extract libnjb source archive
$njbTar = Join-Path $repoRoot "libnjb-2.2.7.tar.gz"
if (-not (Test-Path (Join-Path $buildDir "src\protocol.c"))) {
    Write-Host "Downloading libnjb-2.2.7 source tarball..." -ForegroundColor Yellow
    $njbUrl = "https://downloads.sourceforge.net/project/libnjb/libnjb/2.2.7/libnjb-2.2.7.tar.gz"
    & curl.exe -sL $njbUrl -o $njbTar
    tar -xzf $njbTar -C $repoRoot
    $extractedNjb = Join-Path $repoRoot "libnjb-2.2.7"
    if (Test-Path $buildDir) { Remove-Item -Recurse -Force $buildDir }
    Move-Item -Path $extractedNjb -Destination $buildDir
}

# 3. Compile libnjb static library with MSVC cl.exe
Push-Location $buildDir
try {
    $srcDir = Join-Path $buildDir "src"
    $includeLibusb = Join-Path $libusbDir "include"
    $libusb64 = Join-Path $libusbDir "lib\msvc_x64"

    # 2.5 Patch legacy MSVC #define snprintf in all headers (Modern MSVC UCRT declares snprintf as standard C function)
    Get-ChildItem -Path $buildDir -Recurse -Include "*.h" | ForEach-Object {
        $hf = $_.FullName
        $raw = [System.IO.File]::ReadAllText($hf)
        if ($raw -match '#define\s+snprintf') {
            Write-Host "Patching snprintf in $hf..." -ForegroundColor Cyan
            $patched = [System.Text.RegularExpressions.Regex]::Replace(
                $raw,
                '#define\s+snprintf\s+_snprintf',
                "#if defined(_MSC_VER) && (_MSC_VER < 1900)`r`n#define snprintf _snprintf`r`n#endif"
            )
            [System.IO.File]::WriteAllText($hf, $patched)
        }
    }

    # Make lusb0_usb.h accessible as usb.h
    Copy-Item (Join-Path $includeLibusb "lusb0_usb.h") (Join-Path $includeLibusb "usb.h") -Force

    $cSources = @(
        "base.c", "byteorder.c", "datafile.c", "eax.c", "ioutil.c",
        "njb_error.c", "njbtime.c", "playlist.c", "procedure.c",
        "protocol.c", "protocol3.c", "songid.c", "unicode.c", "usb_io.c"
    ) | ForEach-Object { Join-Path $srcDir $_ }

    Write-Host "Compiling libnjb object files..." -ForegroundColor Yellow
    & cl.exe /c /O2 /MD /W3 /DWIN32 /DNDEBUG /D_CRT_SECURE_NO_WARNINGS /I"$buildDir\windows" /I"$srcDir" /I"$includeLibusb" $cSources

    Write-Host "Creating static library libnjb.lib..." -ForegroundColor Yellow
    $objFiles = Get-ChildItem -Filter "*.obj" | ForEach-Object { $_.FullName }
    & lib.exe /OUT:libnjb.lib $objFiles

    # 4. Compile sample CLI programs (handshake, getowner, getusage, tracks, pl, sendtr, deltr, gettr)
    $sampleDir = Join-Path $buildDir "sample"
    $samples = @(
        @{ Name = "njb-handshake"; Source = "handshake.c" },
        @{ Name = "njb-getowner";  Source = "getowner.c" },
        @{ Name = "njb-setowner";  Source = "setowner.c" },
        @{ Name = "njb-getusage";  Source = "getusage.c" },
        @{ Name = "njb-tracks";    Source = "tracks.c" },
        @{ Name = "njb-playlists"; Source = "playlists.c" },
        @{ Name = "njb-pl";        Source = "pl.c" },
        @{ Name = "njb-sendtr";    Source = "sendtr.c" },
        @{ Name = "njb-deltr";     Source = "deltr.c" },
        @{ Name = "njb-gettr";     Source = "gettr.c" }
    )

    $libusbLibPath = Join-Path $libusb64 "libusb.lib"
    $libnjbLibPath = Join-Path $buildDir "libnjb.lib"

    foreach ($s in $samples) {
        $exeName = "$($s.Name).exe"
        $srcPath = Join-Path $sampleDir $s.Source
        Write-Host "Compiling $exeName..." -ForegroundColor Green
        & cl.exe /O2 /MD /DWIN32 /DNDEBUG /D_CRT_SECURE_NO_WARNINGS /I"$buildDir\windows" /I"$srcDir" /I"$includeLibusb" /I"$sampleDir" $srcPath "$buildDir\windows\getopt.c" /Fe:"$exeName" /link $libnjbLibPath $libusbLibPath /LIBPATH:"$libusb64"

        Copy-Item $exeName (Join-Path $outputDir $exeName) -Force
    }

    # Also copy 64-bit libusb0.dll alongside the executables so they can run immediately
    Copy-Item (Join-Path $libusbDir "bin\amd64\libusb0.dll") (Join-Path $outputDir "libusb0.dll") -Force
    Write-Host "Successfully built and copied libnjb utilities to $outputDir" -ForegroundColor Cyan
} finally {
    Pop-Location
}
