<#
.SYNOPSIS
    Builds the installer and the portable package.

.DESCRIPTION
    The results are in target/package, together with their checksums:

      Rift-Studio-<version>-setup.exe      Installs for the current user, without
                                           administrator rights.
      Rift-Studio-<version>-portable.zip   Runs from any folder and keeps its data there.

    The names have no blanks, because GitHub replaces them.

    Both contain the same program, the FFmpeg libraries from scripts/fetch-ffmpeg.ps1 and
    the licenses of all components. The files are not signed, so Windows warns when they
    are started on another computer. See "Signing" in docs/RELEASE.md.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/package.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Out = Join-Path $Root 'target\package'
$Files = Join-Path $Out 'files'
$FFmpeg = Join-Path $Root 'third_party\ffmpeg'
Set-Location $Root

function Invoke-Step([string]$Problem, [scriptblock]$Step) {
    & $Step
    if ($LASTEXITCODE -ne 0) { throw $Problem }
}

if (-not (Test-Path "$FFmpeg\bin")) { throw 'Run scripts\fetch-ffmpeg.ps1 first.' }
if (-not (Test-Path 'node_modules')) { throw 'Run "npm ci" first.' }
$Version = (Get-Content 'src-tauri\tauri.conf.json' -Raw | ConvertFrom-Json).version

if (Test-Path $Out) { Remove-Item $Out -Recurse -Force }
New-Item -ItemType Directory -Force "$Files\ffmpeg" | Out-Null
# The other libraries of FFmpeg are not used.
foreach ($name in 'avcodec', 'avformat', 'avutil', 'swresample', 'swscale') {
    $dll = @(Get-ChildItem "$FFmpeg\bin" -Filter "$name-*.dll")
    if ($dll.Count -ne 1) { throw "There must be exactly one $name library in $FFmpeg\bin." }
    Copy-Item $dll[0].FullName "$Files\ffmpeg"
}
Invoke-Step 'The licenses could not be collected.' { node scripts\collect-licenses.mjs "$Files\licenses" }

if (-not $env:CARGO_BUILD_JOBS) {
    # The compiler needs up to 4 GB for one of the larger crates.
    $memory = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 4GB
    $env:CARGO_BUILD_JOBS = [Math]::Max(1, [Math]::Min([Environment]::ProcessorCount, [Math]::Round($memory)))
}
# Messages about errors contain the paths of source files. These replace the names of folders
# on this computer.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$separator = [string][char]0x1f
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$Root=rift-studio") -join $separator
try {
    Invoke-Step 'The program could not be built.' {
        node node_modules\@tauri-apps\cli\tauri.js build --config src-tauri\tauri.package.json
    }
} finally {
    Remove-Item Env:\CARGO_ENCODED_RUSTFLAGS
}

$program = Join-Path $Root 'target\release\rift-studio.exe'
$text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($program))
foreach ($private in $env:USERPROFILE, $Root) {
    foreach ($spelling in $private, $private.Replace('\', '/'), $private.Replace('\', '\\')) {
        if ($text.IndexOf($spelling, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            throw "The program contains the name of a folder on this computer: $spelling"
        }
    }
}
if ($text.IndexOf('VCRUNTIME140', [StringComparison]::OrdinalIgnoreCase) -ge 0) {
    throw 'The program needs the Visual C++ runtime, which not every computer has.'
}

$setup = Join-Path $Out "Rift-Studio-$Version-setup.exe"
Copy-Item "target\release\bundle\nsis\Rift Studio_${Version}_x64-setup.exe" $setup

$portable = Join-Path $Out 'portable\Rift Studio'
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item $program, "$Files\ffmpeg", "$Files\licenses" $portable -Recurse
Set-Content "$portable\portable.txt" -Encoding ascii -Value @'
As long as this file exists, Rift Studio keeps settings, scenes, plugins and logs in the
folder "portable-data" next to the program. Without it, they are stored in the folders of
the Windows user.

Stream keys are always stored by Windows for the current user. Enter them again on another
computer.
'@
$zip = Join-Path $Out "Rift-Studio-$Version-portable.zip"
Invoke-Step 'The portable package could not be created.' {
    & "$env:SystemRoot\System32\tar.exe" -a -c -f $zip -C (Split-Path -Parent $portable) 'Rift Studio'
}

$sums = Get-FileHash $setup, $zip -Algorithm SHA256 | ForEach-Object { '{0}  {1}' -f $_.Hash.ToLower(), (Split-Path -Leaf $_.Path) }
# The usual tools for checksums do not accept the line ends of Windows.
[IO.File]::WriteAllText((Join-Path $Out 'SHA256SUMS.txt'), ($sums -join "`n") + "`n")
# Only the packages stay. A program that is started here would lose its data with the next build.
Remove-Item $Files, (Split-Path -Parent $portable) -Recurse -Force
Get-Item $setup, $zip | ForEach-Object { '{0,7:0.0} MB  {1}' -f ($_.Length / 1MB), $_.Name }
