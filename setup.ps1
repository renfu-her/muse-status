# muse-status one-click setup
# Checks prerequisites, builds the release binary, then runs `muse-status.exe --setup`
# (copy to install dir, HKCU autostart, launch tray app).
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File .\setup.ps1
#   powershell -ExecutionPolicy Bypass -File .\setup.ps1 -DryRun
#   powershell -ExecutionPolicy Bypass -File .\setup.ps1 -InstallDir D:\apps\muse-status -NoLaunch
[CmdletBinding()]
param(
    [string]$InstallDir,
    [switch]$DryRun,
    [switch]$NoLaunch,
    [switch]$NoAutostart
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

# 1. Prerequisite: Rust (cargo)
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo not found. Install Rust first: https://rustup.rs"
}

# 2. Prerequisite: Muse CLI (fast fail; muse-status --setup checks again)
if (-not (Get-Command muse -ErrorAction SilentlyContinue)) {
    throw "muse not found. Install Muse first (default: %LOCALAPPDATA%\Programs\muse)."
}

# 3. Build release binary
cargo build --release
if ($LASTEXITCODE -ne 0) {
    throw "cargo build --release failed (exit $LASTEXITCODE)"
}

# 4. Run installer logic in the binary
$exe = Join-Path $root 'target\release\muse-status.exe'
$setupArgs = @('--setup')
if ($DryRun) { $setupArgs += '--dry-run' }
if ($InstallDir) { $setupArgs += @('--install-dir', $InstallDir) }
if ($NoLaunch) { $setupArgs += '--no-launch' }
if ($NoAutostart) { $setupArgs += '--no-autostart' }

& $exe @setupArgs
exit $LASTEXITCODE
