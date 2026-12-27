<#
.SYNOPSIS
    Tests the installer and the portable package from scripts/package.ps1.

.DESCRIPTION
    Installs into a temporary folder without questions and without shortcuts, runs all tests of
    the program with the installed copy, uninstalls it and checks that nothing is left. The
    folder is outside of the project, so the program cannot find FFmpeg there by accident.

    Stops if Recadra is installed for this user, because the test would replace that copy.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/check-package.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Packages = Join-Path $Root 'target\package'
$Temp = Join-Path $env:TEMP "recadra-package-$PID"
$Entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Recadra'
# What the installer remembers: its language and the folder.
$Memory = 'HKCU:\Software\Recadra\Recadra'
Set-Location $Root

function Start-Silent([string]$Program, [string]$Arguments) {
    $process = Start-Process $Program -ArgumentList $Arguments -PassThru -WindowStyle Hidden
    if (-not $process.WaitForExit(180000)) { throw "$Program did not end within three minutes." }
    if ($process.ExitCode -ne 0) { throw "$Program ended with code $($process.ExitCode)." }
}

# Path and checksum of every file in a folder.
function Get-Listing([string]$Folder, [string[]]$Except) {
    Get-ChildItem $Folder -Recurse -File |
        ForEach-Object { '{0} {1}' -f $_.FullName.Substring($Folder.Length), (Get-FileHash $_.FullName).Hash } |
        Where-Object { $_.Split(' ')[0] -notin $Except } |
        Sort-Object
}

# The program without the mark that says in which kind of package Tauri has put it.
function Get-Program([string]$Path) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($Path))
    $text -replace '__TAURI_BUNDLE_TYPE_VAR_...', ''
}

if (Test-Path $Entry) { throw 'Recadra is installed. Uninstall it before this test.' }
if (-not (Test-Path "$Packages\SHA256SUMS.txt")) { throw 'Run scripts\package.ps1 first.' }

foreach ($line in Get-Content "$Packages\SHA256SUMS.txt") {
    $hash, $name = $line -split '  ', 2
    if ((Get-FileHash "$Packages\$name").Hash -ne $hash) { throw "The checksum of $name is wrong." }
}
$setup = @(Get-ChildItem $Packages -Filter '*setup.exe')[0].FullName
$zip = @(Get-ChildItem $Packages -Filter '*portable.zip')[0].FullName

New-Item -ItemType Directory $Temp | Out-Null
$installed = Join-Path $Temp 'installed'
try {
    & "$env:SystemRoot\System32\tar.exe" -x -f $zip -C $Temp
    if ($LASTEXITCODE -ne 0) { throw 'The portable package cannot be unpacked.' }

    'Installing'
    Start-Silent $setup "/S /NS /D=$installed"
    if (-not (Test-Path $Entry)) { throw 'The program is missing in the list of installed programs.' }
    # Without it, the uninstaller first asks for a language in a window of its own.
    if (-not (Get-ItemProperty $Memory).'Installer Language') { throw 'The installer did not store its language.' }

    $portable = Join-Path $Temp 'Recadra'
    $a = Get-Listing $portable '\portable.txt', '\recadra.exe'
    $b = Get-Listing $installed '\uninstall.exe', '\recadra.exe'
    $difference = Compare-Object $a $b
    if ($difference) { throw "The packages have different content:`n$($difference | Out-String)" }
    $a, $b = $portable, $installed | ForEach-Object { Get-Program "$_\recadra.exe" }
    if (-not [string]::Equals($a, $b, [StringComparison]::Ordinal)) {
        throw 'The packages contain different programs.'
    }

    'Testing the installed program'
    $env:RECADRA_E2E_PROGRAM = "$installed\recadra.exe"
    & npm.cmd run --silent e2e
    if ($LASTEXITCODE -ne 0) { throw 'The installed program did not pass its tests.' }
} finally {
    Remove-Item Env:\RECADRA_E2E_PROGRAM -ErrorAction SilentlyContinue
    if (Test-Path "$installed\uninstall.exe") {
        'Uninstalling'
        Start-Silent "$installed\uninstall.exe" '/S'
        # The uninstaller continues with a copy of itself, which can delete the original. The
        # entry goes last.
        for ($i = 0; $i -lt 60 -and ((Test-Path $installed) -or (Test-Path $Entry)); $i++) {
            Start-Sleep -Milliseconds 500
        }
    }
    $left = (Test-Path $installed), (Test-Path $Entry) -contains $true
    # Otherwise the next installation would suggest this folder.
    if ((Get-ItemProperty $Memory -ErrorAction SilentlyContinue).'(default)' -eq $installed) {
        Remove-Item $Memory -Recurse
    }
    Remove-Item $Temp -Recurse -Force
}
if ($left) { throw 'The uninstaller left files or its entry in the list of programs behind.' }
'The packages work.'
