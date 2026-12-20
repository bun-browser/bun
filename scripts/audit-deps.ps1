param([string]$AdvisoryDb = "")

# Dependency vulnerability audit for Bam (Rust crates + UI packages).
#
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\audit-deps.ps1
# Requires: cargo-audit (`cargo install cargo-audit --locked`) and npm.
# If `cargo audit` cannot fetch the RustSec advisory database over the network,
# clone https://github.com/RustSec/advisory-db.git locally and pass -AdvisoryDb <path>.
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
  Write-Output "===== cargo audit (Rust / Cargo.lock) ====="
  if (-not (Get-Command cargo-audit -ErrorAction SilentlyContinue)) {
    Write-Output "cargo-audit is not installed. Install it with: cargo install cargo-audit --locked"
  } else {
    $args = @()
    if ($AdvisoryDb -ne "") { $args += @('--db', $AdvisoryDb) }
    cargo audit @args
    Write-Output "cargo audit exit: $LASTEXITCODE"
  }

  Write-Output ""
  Write-Output "===== npm audit (UI / ui/package-lock.json) ====="
  Push-Location (Join-Path $root 'ui')
  try {
    & npm.cmd audit
    Write-Output "npm audit exit: $LASTEXITCODE"
  } finally {
    Pop-Location
  }
} finally {
  Pop-Location
}
