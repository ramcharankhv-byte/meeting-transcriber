# Builds the installer. Run tools\setup.ps1 first. Needs Rust and Node.js (for the Tauri tool).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path (Split-Path $PSScriptRoot) 'app')

# Without this, the program would contain the builder's Windows user name in file paths.
$env:CARGO_ENCODED_RUSTFLAGS = @(
    "--remap-path-prefix=$env:USERPROFILE=~"
    '-Clink-arg=/PDBALTPATH:%_PDB%'
) -join [char]0x1f

# A separate folder, so this works while the app is open and keeps everyday builds quick.
$env:CARGO_TARGET_DIR = Join-Path (Split-Path $PSScriptRoot) 'target\installer'

npx --yes '@tauri-apps/cli@2.13.1' build
if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
Get-ChildItem ..\target\installer\release\bundle\nsis\*.exe | Get-FileHash | Format-List Path, Hash
