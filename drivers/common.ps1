# Helpers shared by the Windows build scripts (dot-source this file)

# libusb-win32 1.2.7.3 binary package, used by both build-libnjb.ps1 and build-libwdi.ps1
$LibusbWin32Sha256 = "c62450696dd06dc8b4914e06cfc74a327415173ef81c0c922dc69de807460fb4"

# Run a program and stop the build if it fails ($ErrorActionPreference doesn't cover exit codes).
# Deliberately a plain function: $args passes "-xzf" or "--fail" through instead of binding them.
function Invoke-Native {
    $program = $args[0]
    $rest = @($args | Select-Object -Skip 1)
    & $program @rest
    if ($LASTEXITCODE -ne 0) {
        throw "$program failed with exit code $LASTEXITCODE"
    }
}

# Download a file (unless a copy with the right hash is already there) and check its SHA-256
function Save-VerifiedDownload {
    param([string]$Url, [string]$Sha256, [string]$OutFile)
    $ok = (Test-Path $OutFile) -and ((Get-FileHash -Algorithm SHA256 $OutFile).Hash -eq $Sha256.ToUpperInvariant())
    if (-not $ok) {
        Write-Host "Downloading $Url"
        Invoke-Native curl.exe --fail --silent --show-error --location --retry 3 --output $OutFile $Url
        $actual = (Get-FileHash -Algorithm SHA256 $OutFile).Hash
        if ($actual -ne $Sha256.ToUpperInvariant()) {
            Remove-Item -Force $OutFile
            throw "SHA-256 mismatch for $Url`n  expected $Sha256`n  got      $actual"
        }
    }
}

# Download and unpack a zip whose top folder is $FolderName; returns that folder's path
function Expand-VerifiedZip {
    param([string]$Url, [string]$Sha256, [string]$Destination, [string]$FolderName)
    $zip = Join-Path $Destination "$FolderName.zip"
    Save-VerifiedDownload -Url $Url -Sha256 $Sha256 -OutFile $zip
    $dir = Join-Path $Destination $FolderName
    if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
    Expand-Archive -Path $zip -DestinationPath $Destination -Force
    if (-not (Test-Path $dir)) { throw "$zip didn't contain $FolderName" }
    return $dir
}
