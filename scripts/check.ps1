<#
.SYNOPSIS
    Checks the whole project: format, lints, types, tests and the finished program.

.DESCRIPTION
    Checks that do not depend on each other run at the same time. The output of every
    check is kept in target/check, and the end of it is shown for those that fail.

    Nothing outside of target, test-output, ui/dist and ui/src/bindings is changed. The
    finished program is tested on a Windows desktop of its own, so its windows neither
    appear on the screen nor take the keyboard away.

.PARAMETER Fast
    Leaves out the tests of the finished program, which take about two minutes.

.PARAMETER Hardware
    Adds the tests that need a screen, a camera, a microphone, speakers and graphics cards
    of Intel and NVIDIA. They fail on computers without these devices. One of them plays
    short, very quiet tones, and another one the sound for a saved replay.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/check.ps1
#>
[CmdletBinding()]
param([switch]$Fast, [switch]$Hardware)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Logs = Join-Path $Root 'target\check'
$Started = Get-Date
$script:Failed = @()

function New-Check([string]$Name, [string]$Program, [string[]]$Arguments, [string]$Folder = $Root) {
    [pscustomobject]@{ Name = $Name; Program = $Program; Arguments = $Arguments; Folder = $Folder }
}

function Get-Log([string]$Name) {
    Join-Path $Logs (($Name -replace '[^\w-]+', '-') + '.log')
}

# Starts a program whose whole output goes to a file.
function Start-Check($Check) {
    $words = @($Check.Program) + $Check.Arguments | ForEach-Object { if ($_ -match '[\s*]') { "`"$_`"" } else { $_ } }
    $info = New-Object System.Diagnostics.ProcessStartInfo
    $info.FileName = $env:ComSpec
    $info.Arguments = '/d /s /c "{0} > "{1}" 2>&1"' -f ($words -join ' '), (Get-Log $Check.Name)
    $info.WorkingDirectory = $Check.Folder
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    [pscustomobject]@{ Check = $Check; Process = [System.Diagnostics.Process]::Start($info); Time = Get-Date }
}

function Show-Result([string]$Result, [double]$Seconds, [string]$Name) {
    Write-Host ('  {0,-7}{1,6:0} s  {2}' -f $Result, $Seconds, $Name)
}

# Runs checks, at most as many as allowed at the same time. Returns whether all have passed.
function Invoke-Checks($Checks, [int]$AtOnce = 8) {
    $waiting = New-Object System.Collections.Queue
    $Checks | ForEach-Object { $waiting.Enqueue($_) }
    $running = @()
    $good = $true
    while ($waiting.Count -or $running) {
        while ($waiting.Count -and $running.Count -lt $AtOnce) { $running += Start-Check $waiting.Dequeue() }
        Start-Sleep -Milliseconds 100
        foreach ($job in @($running | Where-Object { $_.Process.HasExited })) {
            $running = @($running | Where-Object { $_ -ne $job })
            $name = $job.Check.Name
            $seconds = ((Get-Date) - $job.Time).TotalSeconds
            if ($job.Process.ExitCode -eq 0) { Show-Result 'ok' $seconds $name; continue }
            $good = $false
            $script:Failed += $name
            Show-Result 'FAILED' $seconds $name
            $log = Get-Log $name
            Get-Content $log -Encoding UTF8 | Where-Object { $_ -notmatch '^\{"reason"|\.\.\. ok$' } |
                Select-Object -Last 40 | ForEach-Object { Write-Host "      $_" }
            Write-Host "      All of it: $log"
        }
    }
    $good
}

function Stop-Here([string]$Message) {
    Write-Host $Message -ForegroundColor Red
    exit 1
}

# ---------------------------------------------------------------------------------------

Set-Location $Root
$Node = (Get-Command node -ErrorAction SilentlyContinue).Source
if (-not $Node) { Stop-Here 'Node.js 22.18 or newer is needed.' }
if ([version]((& $Node --version).TrimStart('v')) -lt [version]'22.18') { Stop-Here 'Node.js 22.18 or newer is needed.' }
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { Stop-Here 'Rust is needed, see https://rustup.rs.' }
if (-not (Test-Path 'node_modules')) { Stop-Here 'Run "npm ci" first.' }
if (-not (Test-Path 'third_party\ffmpeg\bin')) { Stop-Here 'Run scripts\fetch-ffmpeg.ps1 first.' }
New-Item -ItemType Directory -Force $Logs | Out-Null
Get-ChildItem $Logs -Filter *.log | Remove-Item

if (-not $env:CARGO_BUILD_JOBS) {
    # The compiler needs up to 4 GB for one of the larger crates.
    $memory = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 4GB
    $env:CARGO_BUILD_JOBS = [Math]::Max(1, [Math]::Min([Environment]::ProcessorCount, [Math]::Round($memory)))
}
# The same as in .cargo/config.toml, because the test programs are started without cargo.
$env:TS_RS_EXPORT_DIR = Join-Path $Root 'ui\src\bindings'
$env:TS_RS_LARGE_INT = 'number'
# Only errors of the AV1 encoder.
$env:SVT_LOG = '1'

function Get-Bindings { (Get-ChildItem 'ui\src\bindings' -Filter *.ts | Get-FileHash | ForEach-Object { "$($_.Path) $($_.Hash)" }) -join "`n" }
$bindings = Get-Bindings

Write-Host 'Format, lints and types'
$modules = Join-Path $Root 'node_modules'
$plugin = Join-Path $Root 'examples\plugins\tremolo'
$first = @(
    New-Check 'rustfmt' 'cargo' @('fmt', '--all', '--check')
    New-Check 'clippy' 'cargo' @('clippy', '--workspace', '--all-targets', '--features', 'tauri/custom-protocol', '--', '-D', 'warnings')
    New-Check 'typescript' $Node @("$modules\typescript\bin\tsc", '--noEmit', '-p', 'ui/tsconfig.json')
    New-Check 'eslint' $Node @("$modules\eslint\bin\eslint.js", 'ui', 'tests/e2e', '--max-warnings', '0')
    New-Check 'interface tests' $Node @("$modules\vitest\vitest.mjs", 'run')
    New-Check 'interface build' $Node @("$modules\vite\bin\vite.js", 'build')
)
if ((& rustup target list --installed 2>$null) -contains 'wasm32-unknown-unknown') {
    $first += New-Check 'example plugin' 'cargo' @('clippy', '--release', '--target', 'wasm32-unknown-unknown', '--target-dir', 'target', '--', '-D', 'warnings') $plugin
} else {
    Write-Host '  left out         example plugin, because "rustup target add wasm32-unknown-unknown" was not run'
}
$ready = Invoke-Checks $first

Write-Host 'Build'
$builds = @(
    New-Check 'build tests' 'cargo' @('test', '--workspace', '--no-run', '--message-format=json-render-diagnostics')
    New-Check 'build program' 'cargo' @('build', '-p', 'recadra', '--features', 'tauri/custom-protocol')
)
# One after the other, because both write to the same folder.
$built = (Invoke-Checks $builds 1) -and ($ready -or -not ($script:Failed -contains 'interface build'))

if ($built) {
    Write-Host 'Tests'
    $programs = Get-Content (Get-Log 'build tests') -Encoding UTF8 | Where-Object { $_ -match '"executable":"' } |
        ConvertFrom-Json | Where-Object { $_.profile.test }
    $tests = foreach ($p in $programs) {
        $folder = Split-Path -Parent $p.manifest_path
        $crate = Split-Path -Leaf $folder
        $name = if ($p.target.kind -contains 'test') { "$crate $($p.target.name)" } else { "$crate units" }
        if ($p.target.kind -contains 'bin') { $name = "$crate program" }
        New-Check $name $p.executable @() $folder
    }
    # The first two measure times, and the third starts many browsers. They would disturb each other.
    $alone = 'recadra-engine engine', 'recadra-streaming streaming', 'recadra-capture browser'
    [void](Invoke-Checks ($tests | Where-Object Name -notin $alone) ([Math]::Max(2, [Environment]::ProcessorCount)))
    [void](Invoke-Checks ($tests | Where-Object Name -in $alone) 1)

    if ((Get-Bindings) -ne $bindings) {
        $script:Failed += 'types for the interface'
        Write-Host '  FAILED           The files in ui/src/bindings were not up to date. They are now, so run this again.'
    }
    if ($Hardware) {
        Write-Host 'Tests with the devices of this computer'
        $devices = foreach ($t in $tests) {
            if (& $t.Program --ignored --list 2>$null | Select-String ': test$' -Quiet) {
                # Apart from the encoders, they share devices and measure times.
                $options = if ($t.Name -like 'recadra-encoding*') { @('--ignored') } else { @('--ignored', '--test-threads=1') }
                New-Check "$($t.Name) with devices" $t.Program $options $t.Folder
            }
        }
        [void](Invoke-Checks $devices 1)
    }
    if (-not $Fast) {
        Write-Host 'Tests of the finished program'
        $files = Get-ChildItem 'tests\e2e' -Filter *.test.ts | ForEach-Object { "tests/e2e/$($_.Name)" }
        [void](Invoke-Checks @(New-Check 'program tests' $Node (@('--test', '--test-concurrency=3', '--test-reporter=spec') + $files)))
    }
}

$minutes = ((Get-Date) - $Started).ToString('m\:ss')
if ($script:Failed) { Stop-Here "Failed after $minutes min: $($script:Failed -join ', ')" }
Write-Host "Everything passed in $minutes min." -ForegroundColor Green
