# Builds libnjb 2.2.7's command-line tools (njb-*.exe) for Windows x64 and copies them, with
# libusb-win32's libusb0.dll, to src-tauri\binaries. Run from a Visual Studio developer prompt
# (cl.exe, lib.exe and link.exe on PATH). Downloads are checked against known SHA-256 hashes.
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
    $sampleDir = Join-Path $srcRoot "sample"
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
    Invoke-Native lib.exe /nologo /OUT:libnjb.lib @objFiles

    # The app passes playlist names, song tags and file paths as UTF-8 (it sets LANG=en_US.UTF-8,
    # which switches libnjb to UTF-8). Without this manifest Windows hands the tools their arguments
    # in the local code page, so names outside it (e.g. "Café" on some systems, any CJK name on
    # most) would arrive garbled. Needs Windows 10 1903 or later.
    $manifest = Join-Path $srcRoot "utf8.manifest"
    @'
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1">
  <application>
    <windowsSettings>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>
'@ | Set-Content -Path $manifest -Encoding ASCII

    # The tools the app runs (see dell_dj.rs)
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
    foreach ($s in $samples) {
        $exe = "$($s.Name).exe"
        Write-Host "Building $exe..."
        Invoke-Native cl.exe /nologo @cflags "/I$sampleDir" (Join-Path $sampleDir $s.Source) (Join-Path $winDir "getopt.c") "/Fe:$exe" `
            /link /MANIFEST:EMBED "/MANIFESTINPUT:$manifest" (Join-Path $srcRoot "libnjb.lib") $libusbLib
        Copy-Item $exe (Join-Path $outputDir $exe) -Force
    }

    Copy-Item (Join-Path $libusbDir "bin\amd64\libusb0.dll") (Join-Path $outputDir "libusb0.dll") -Force
    Write-Host "libnjb tools are in $outputDir" -ForegroundColor Green
} finally {
    Pop-Location
}
