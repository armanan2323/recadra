<#
.SYNOPSIS
    Downloads the pinned LGPL FFmpeg shared build used by Rift Studio.

.DESCRIPTION
    Rift Studio loads FFmpeg at run time from DLLs. This script places a known
    LGPL build in third_party/ffmpeg. The archive is verified against a pinned
    SHA-256 before anything is extracted, and nothing outside the repository is
    modified. No administrator rights are needed.

    The build comes from the FFmpeg-Builds project that ffmpeg.org links to.
    Month-end builds are retained upstream for about two years, which is why a
    month-end tag is pinned instead of a daily one.

.PARAMETER Force
    Re-download and replace an existing third_party/ffmpeg directory.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/fetch-ffmpeg.ps1
#>
[CmdletBinding()]
param([switch]$Force)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Tag     = 'autobuild-2026-11-30-12-45'
$Archive = 'ffmpeg-n9.1-7-gb19b76de55-win64-lgpl-shared-9.1.zip'
$Sha256  = '6a8af335105d39a89a4314b03d913e5e2d37a54301ba3c88e9d4a02b04fdced7'
$Url     = "https://github.com/BtbN/FFmpeg-Builds/releases/download/$Tag/$Archive"

$Root    = Split-Path -Parent $PSScriptRoot
$Target  = Join-Path $Root 'third_party\ffmpeg'
$Work    = Join-Path $Root 'target\ffmpeg-download'
$Stamp   = Join-Path $Target 'RIFT_PIN.txt'

if ((Test-Path -LiteralPath $Stamp) -and -not $Force) {
    if ((Get-Content -LiteralPath $Stamp -Raw).Trim() -eq $Sha256) {
        Write-Host "FFmpeg is already present and matches the pin: $Target"
        exit 0
    }
    Write-Host 'The FFmpeg in third_party does not match the pinned build. Replacing it.'
}

New-Item -ItemType Directory -Force -Path $Work | Out-Null
$ZipPath = Join-Path $Work $Archive

$needDownload = $true
if (Test-Path -LiteralPath $ZipPath) {
    $needDownload = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash -ne $Sha256
}
if ($needDownload) {
    Write-Host "Downloading $Url"
    & "$env:SystemRoot\System32\curl.exe" --fail --location --silent --show-error --retry 3 --output $ZipPath $Url
    if ($LASTEXITCODE -ne 0) { throw "Download failed (curl exit code $LASTEXITCODE)." }
}

$actual = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash
if ($actual -ne $Sha256) {
    Remove-Item -LiteralPath $ZipPath -Force
    throw "SHA-256 mismatch. Expected $Sha256 but got $actual. The archive was discarded."
}
Write-Host 'SHA-256 verified.'

$Extract = Join-Path $Work 'extract'
if (Test-Path -LiteralPath $Extract) { Remove-Item -LiteralPath $Extract -Recurse -Force }
New-Item -ItemType Directory -Path $Extract | Out-Null
& "$env:SystemRoot\System32\tar.exe" -xf $ZipPath -C $Extract
if ($LASTEXITCODE -ne 0) { throw "Extraction failed (tar exit code $LASTEXITCODE)." }

$inner = Get-ChildItem -LiteralPath $Extract -Directory | Select-Object -First 1
if (-not $inner) { throw 'The archive did not contain the expected folder.' }
if (-not (Get-ChildItem -LiteralPath (Join-Path $inner.FullName 'bin') -Filter 'avcodec-*.dll')) {
    throw 'The archive does not contain avcodec. This is not a shared build.'
}

if (Test-Path -LiteralPath $Target) { Remove-Item -LiteralPath $Target -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Target) | Out-Null
Move-Item -LiteralPath $inner.FullName -Destination $Target
Set-Content -LiteralPath $Stamp -Value $Sha256 -Encoding ascii
Remove-Item -LiteralPath $Extract -Recurse -Force

Write-Host "FFmpeg installed in $Target"
