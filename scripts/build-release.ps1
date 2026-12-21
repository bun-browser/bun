param([switch]$DebugBundle, [switch]$SkipUi)

# Builds a distributable Bam bundle in target/bundle.
#
# * UI: minified production build without source maps (unless -SkipUi).
# * Rust: release build with --remap-path-prefix so absolute user/Cargo/rustup
#   paths never end up in bam.dll; xtask removes PDB/debug.log/build metadata
#   after bundling.
# * Debug bundle (-DebugBundle): no remap, debug profile, for local development.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
  # Preserve PATH additions from the current session (CI toolchains) while
  # picking up freshly installed machine/user entries.
  $env:Path = $env:Path + ';' + [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')

  & (Join-Path $PSScriptRoot 'fetch-tor.ps1')
  if ($LASTEXITCODE -ne 0) { throw "Tor runtime fetch failed (exit $LASTEXITCODE)" }

  if (-not $SkipUi) {
    Push-Location (Join-Path $root 'ui')
    try {
      & npm.cmd run build
      if ($LASTEXITCODE -ne 0) { throw "UI build failed (exit $LASTEXITCODE)" }
    } finally {
      Pop-Location
    }
  }

  if (-not $DebugBundle) {
    $rootPath = (Get-Location).Path
    $rootFwd = $rootPath -replace '\\', '/'
    $cargoHome = Join-Path $env:USERPROFILE '.cargo'
    $cargoHomeFwd = $cargoHome -replace '\\', '/'
    $rustup = Join-Path $env:USERPROFILE '.rustup'
    $rustupFwd = $rustup -replace '\\', '/'
    $env:RUSTFLAGS = @(
      "--remap-path-prefix=$rootPath=bam",
      "--remap-path-prefix=$rootFwd=bam",
      "--remap-path-prefix=$cargoHome=cargo",
      "--remap-path-prefix=$cargoHomeFwd=cargo",
      "--remap-path-prefix=$rustup=toolchain",
      "--remap-path-prefix=$rustupFwd=toolchain"
    ) -join ' '
  } else {
    Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
  }

  $bundleArgs = @('run', '-p', 'bam-xtask', '--', 'bundle')
  if (-not $DebugBundle) { $bundleArgs += '--release' }
  & cargo @bundleArgs
  if ($LASTEXITCODE -ne 0) { throw "bundle failed (exit $LASTEXITCODE)" }
} finally {
  Pop-Location
}
