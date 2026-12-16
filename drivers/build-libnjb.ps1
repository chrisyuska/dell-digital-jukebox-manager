# Builds libnjb 2.2.7 as libnjb.dll for Windows x64 and copies it, with libusb-win32's
# libusb0.dll, to src-tauri\binaries, where the app loads it from. Run from a Visual Studio
# developer prompt (cl.exe and link.exe on PATH). Downloads are checked against known SHA-256 hashes.
param(
    [string]$Platform = "x64"
)

$ErrorActionPreference = "Stop"
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir
$workDir = Join-Path $repoRoot "libnjb-build"
$outputDir = Join-Path $repoRoot "src-tauri\binaries"

. (Join-Path $scriptDir "common.ps1")

New-Item -ItemType Directory -Force -Path $workDir, $outputDir | Out-Null

# 1. libusb-win32 1.2.7.3 (headers, import library and libusb0.dll)
$libusbDir = Expand-VerifiedZip `
    -Url "https://downloads.sourceforge.net/project/libusb-win32/libusb-win32-releases/1.2.7.3/libusb-win32-bin-1.2.7.3.zip" `
    -Sha256 $LibusbWin32Sha256 `
    -Destination $workDir `
    -FolderName "libusb-win32-bin-1.2.7.3"

# 2. libnjb 2.2.7 source
$njbTar = Join-Path $workDir "libnjb-2.2.7.tar.gz"
Save-VerifiedDownload `
    -Url "https://downloads.sourceforge.net/project/libnjb/libnjb/2.2.7/libnjb-2.2.7.tar.gz" `
    -Sha256 "ccbcfc870bdc10ad7a144f81a340b61bad74a6f00f77cf08db5866332668d2b6" `
    -OutFile $njbTar
$srcRoot = Join-Path $workDir "libnjb-2.2.7"
if (Test-Path $srcRoot) { Remove-Item -Recurse -Force $srcRoot }
Invoke-Native tar -xzf $njbTar -C $workDir

Push-Location $srcRoot
try {
    $srcDir = Join-Path $srcRoot "src"
    $winDir = Join-Path $srcRoot "windows"
    $includeLibusb = Join-Path $libusbDir "include"
    $libusbLib = Join-Path $libusbDir "lib\msvc_x64\libusb.lib"

    # Old MSVC lacked snprintf; current ones declare it, so the header's #define breaks the build
    Get-ChildItem -Path $srcRoot -Recurse -Include "*.h" | ForEach-Object {
        $raw = [System.IO.File]::ReadAllText($_.FullName)
        if ($raw -match '#define\s+snprintf\s+_snprintf') {
            $patched = [System.Text.RegularExpressions.Regex]::Replace(
                $raw,
                '#define\s+snprintf\s+_snprintf',
                "#if defined(_MSC_VER) && (_MSC_VER < 1900)`r`n#define snprintf _snprintf`r`n#endif"
            )
            [System.IO.File]::WriteAllText($_.FullName, $patched)
        }
    }

    # libnjb includes <usb.h>; libusb-win32 names it lusb0_usb.h
    Copy-Item (Join-Path $includeLibusb "lusb0_usb.h") (Join-Path $includeLibusb "usb.h") -Force

    $cflags = @("/O2", "/MD", "/W3", "/DWIN32", "/DNDEBUG", "/D_CRT_SECURE_NO_WARNINGS", "/I$winDir", "/I$srcDir", "/I$includeLibusb")
    $libSources = @(
        "base.c", "byteorder.c", "datafile.c", "eax.c", "ioutil.c",
        "njb_error.c", "njbtime.c", "playlist.c", "procedure.c",
        "protocol.c", "protocol3.c", "songid.c", "unicode.c", "usb_io.c"
    ) | ForEach-Object { Join-Path $srcDir $_ }

    Write-Host "Compiling libnjb..."
    Invoke-Native cl.exe /nologo /c @cflags @libSources
    $objFiles = Get-ChildItem -Filter "*.obj" | ForEach-Object { $_.FullName }

    # Export libnjb's public API: libnjb.sym is the list its own build exports
    $exports = Get-Content (Join-Path $srcDir "libnjb.sym") | ForEach-Object { $_.Trim() } | Where-Object { $_ }
    $def = Join-Path $srcRoot "libnjb.def"
    (@("LIBRARY libnjb", "EXPORTS") + ($exports | ForEach-Object { "    $_" })) | Set-Content -Path $def -Encoding ASCII

    # /MD: the DLL shares the app's C runtime, so the app can free() strings libnjb allocates
    Write-Host "Linking libnjb.dll..."
    Invoke-Native link.exe /nologo /DLL /OUT:libnjb.dll "/DEF:$def" @objFiles $libusbLib
    Copy-Item "libnjb.dll" (Join-Path $outputDir "libnjb.dll") -Force

    # Earlier versions of the app ran libnjb's sample programs instead
    Get-ChildItem -Path $outputDir -Filter "njb-*.exe" -ErrorAction SilentlyContinue | Remove-Item -Force

    Copy-Item (Join-Path $libusbDir "bin\amd64\libusb0.dll") (Join-Path $outputDir "libusb0.dll") -Force
    Write-Host "libnjb.dll and libusb0.dll are in $outputDir" -ForegroundColor Green
} finally {
    Pop-Location
}
