# Builds a developer-edition bundle: the UI is built with `BUN_DEV_BUILD=1`,
# so implementation/tech details (engine, frameworks, pre-release label) are
# shown. The normal `build-release.ps1` keeps them stripped out.
$ErrorActionPreference = 'Stop'
$env:BUN_DEV_BUILD = '1'
try {
  & (Join-Path $PSScriptRoot 'build-release.ps1')
  if ($LASTEXITCODE -ne 0) { throw "build failed (exit $LASTEXITCODE)" }
} finally {
  Remove-Item Env:BUN_DEV_BUILD -ErrorAction SilentlyContinue
}
