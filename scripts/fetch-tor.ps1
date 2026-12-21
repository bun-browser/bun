param([switch]$Force)

# Downloads the pinned Tor Expert Bundle (tor.exe + geoip databases) used by
# Bam's built-in Tor mode. The archive is verified against a pinned SHA-256;
# the extracted runtime lives in vendor/tor (ignored by git, refreshed by
# build-release.ps1 when missing).

$ErrorActionPreference = 'Stop'
$version = '16.0.4'
$url = "https://dist.torproject.org/torbrowser/$version/tor-expert-bundle-windows-x86_64-$version.tar.gz"
$sha256 = 'a604c095282582fb7a466a47c945715f0ea148cbe8bbfe71a070970c702dbbd9'

$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root 'vendor\tor'
$stamp = Join-Path $dest '.version'

if (-not $Force -and (Test-Path -LiteralPath $stamp) -and (Test-Path -LiteralPath (Join-Path $dest 'tor.exe'))) {
  $have = (Get-Content -Raw -LiteralPath $stamp).Trim()
  if ($have -eq "$version $sha256") {
    Write-Output "tor: vendor/tor is up to date (Tor Expert Bundle $version)"
    exit 0
  }
}

$tmp = Join-Path $env:TEMP ("bam-tor-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
  $archive = Join-Path $tmp 'tor-expert-bundle.tar.gz'
  Write-Output "tor: downloading Tor Expert Bundle $version..."
  & curl.exe -sS -L --fail --max-time 300 -o $archive $url
  if ($LASTEXITCODE -ne 0) { throw "curl failed (exit $LASTEXITCODE)" }
  $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash.ToLowerInvariant()
  if ($actual -ne $sha256) {
    throw "Tor archive SHA-256 mismatch: expected $sha256, got $actual"
  }
  $extract = Join-Path $tmp 'extract'
  New-Item -ItemType Directory -Force -Path $extract | Out-Null
  & tar.exe -xzf $archive -C $extract 'tor/tor.exe' 'data/geoip' 'data/geoip6' 'data/torrc-defaults' 'docs/tor.txt' 'docs/libevent.txt' 'docs/openssl.txt' 'docs/zlib.txt'
  if ($LASTEXITCODE -ne 0) { throw "tar extraction failed (exit $LASTEXITCODE)" }

  if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
  New-Item -ItemType Directory -Force -Path $dest | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $dest 'licenses') | Out-Null
  Copy-Item -LiteralPath (Join-Path $extract 'tor\tor.exe') -Destination (Join-Path $dest 'tor.exe')
  Copy-Item -LiteralPath (Join-Path $extract 'data\geoip') -Destination (Join-Path $dest 'geoip')
  Copy-Item -LiteralPath (Join-Path $extract 'data\geoip6') -Destination (Join-Path $dest 'geoip6')
  Copy-Item -LiteralPath (Join-Path $extract 'data\torrc-defaults') -Destination (Join-Path $dest 'torrc-defaults')
  foreach ($doc in @('tor.txt', 'libevent.txt', 'openssl.txt', 'zlib.txt')) {
    Copy-Item -LiteralPath (Join-Path $extract "docs\$doc") -Destination (Join-Path $dest "licenses\$doc")
  }
  Set-Content -LiteralPath $stamp -Value "$version $sha256" -Encoding ASCII
  Write-Output "tor: extracted to $dest (Tor Expert Bundle $version)"
} finally {
  Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
