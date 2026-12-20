param([switch]$SkipUi)

# Builds the release bundle and compiles the Inno Setup installer.
# Requires Inno Setup 6 (https://jrsoftware.org/isinfo.php) — the script finds
# ISCC.exe from the default install locations or PATH.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
  $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')

  & (Join-Path $PSScriptRoot 'build-release.ps1') @(if ($SkipUi) { '-SkipUi' })
  if ($LASTEXITCODE -ne 0) { throw "release build failed (exit $LASTEXITCODE)" }

  $iscc = $null
  foreach ($dir in @(
      "${env:ProgramFiles(x86)}\Inno Setup 6",
      "$env:ProgramFiles\Inno Setup 6",
      "${env:LOCALAPPDATA}\Programs\Inno Setup 6"
    )) {
    $candidate = Join-Path $dir 'ISCC.exe'
    if (Test-Path -LiteralPath $candidate) { $iscc = $candidate; break }
  }
  if (-not $iscc) {
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { $iscc = $cmd.Source }
  }
  if (-not $iscc) {
    throw "Inno Setup compiler (ISCC.exe) not found. Install Inno Setup 6 from https://jrsoftware.org/isinfo.php"
  }

  Push-Location (Join-Path $PSScriptRoot 'installer')
  try {
    & $iscc 'bam.iss'
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed (exit $LASTEXITCODE)" }
  } finally {
    Pop-Location
  }
} finally {
  Pop-Location
}
