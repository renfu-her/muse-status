# muse-status release packaging
# Builds the release binary and bundles it with a versioned setup exe:
#   dist\muse-status-v<version>\
#     muse-status.exe                 (tray app)
#     muse-status-setup-v<version>.exe (same binary; running it installs)
#     setup.ps1, README.md
# Version is read from Cargo.toml (starts at 0.1.0).
param([string]$OutDir)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

$m = Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $m) { throw "version not found in Cargo.toml" }
$version = $m.Matches[0].Groups[1].Value

cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed (exit $LASTEXITCODE)" }

$dist = if ($OutDir) { $OutDir } else { Join-Path $root "dist\muse-status-v$version" }
New-Item -ItemType Directory -Force $dist | Out-Null
Copy-Item 'target\release\muse-status.exe' (Join-Path $dist 'muse-status.exe') -Force
Copy-Item 'target\release\muse-status.exe' (Join-Path $dist "muse-status-setup-v$version.exe") -Force
Copy-Item 'setup.ps1' $dist -Force
Copy-Item 'README.md' $dist -Force

Write-Output "packaged v$version -> $dist"
Get-ChildItem $dist | ForEach-Object { Write-Output "  $($_.Name)" }
