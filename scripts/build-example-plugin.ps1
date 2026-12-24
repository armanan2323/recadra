<#
.SYNOPSIS
  Builds the example plugin and puts its module next to plugin.json.
.DESCRIPTION
  Needs the WebAssembly target of Rust: rustup target add wasm32-unknown-unknown
#>
$ErrorActionPreference = 'Stop'
$plugin = Join-Path $PSScriptRoot '..\examples\plugins\tremolo' | Resolve-Path
Push-Location $plugin
try {
    cargo build --release --target wasm32-unknown-unknown --target-dir target
    if ($LASTEXITCODE -ne 0) { throw 'The plugin could not be built.' }
    Copy-Item 'target\wasm32-unknown-unknown\release\tremolo.wasm' 'tremolo.wasm' -Force
    Get-Item 'tremolo.wasm' | Select-Object Name, Length
} finally {
    Pop-Location
}
